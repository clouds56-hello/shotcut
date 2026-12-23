#import <AVFoundation/AVFoundation.h>
#import <CoreVideo/CoreVideo.h>
#import <VideoToolbox/VideoToolbox.h>
#import <mach/mach.h>

// The current process only. One read supplies comparable point-in-time
// values even when the memory compressor is active.
int rv_memory(uint64_t *resident, uint64_t *footprint, uint64_t *compressed) {
  task_vm_info_data_t info = {0};
  mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
  kern_return_t result = task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count);
  if (result != KERN_SUCCESS || count < TASK_VM_INFO_REV1_COUNT) return 0;
  *resident = info.resident_size;
  *footprint = info.phys_footprint;
  *compressed = info.compressed;
  return 1;
}

static NSDictionary *pixel_attributes(OSType format) {
  return @{
    (id)kCVPixelBufferPixelFormatTypeKey: @(format),
    (id)kCVPixelBufferIOSurfacePropertiesKey: @{},
    (id)kCVPixelBufferMetalCompatibilityKey: @YES
  };
}

CVPixelBufferRef rv_buffer_create(uint32_t width, uint32_t height, uint32_t format) {
  @autoreleasepool {
    CVPixelBufferRef buffer = NULL;
    CVReturn status = CVPixelBufferCreate(NULL, width, height, format,
      (__bridge CFDictionaryRef)pixel_attributes(format), &buffer);
    return status == kCVReturnSuccess ? buffer : NULL;
  }
}

// Core Video recycles a surface only after every consumer lets it go.
// Each monitor pane has its own size and at most two pooled pictures.
CVPixelBufferPoolRef rv_preview_pool(uint32_t width, uint32_t height) {
  @autoreleasepool {
    NSMutableDictionary *attributes =
      [pixel_attributes(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange) mutableCopy];
    attributes[(id)kCVPixelBufferWidthKey] = @(width);
    attributes[(id)kCVPixelBufferHeightKey] = @(height);
    CVPixelBufferPoolRef pool = NULL;
    CVReturn status = CVPixelBufferPoolCreate(NULL, NULL,
      (__bridge CFDictionaryRef)attributes, &pool);
    return status == kCVReturnSuccess ? pool : NULL;
  }
}

CVPixelBufferRef rv_preview_buffer(CVPixelBufferPoolRef pool) {
  @autoreleasepool {
    NSDictionary *limit = @{(id)kCVPixelBufferPoolAllocationThresholdKey: @2};
    CVPixelBufferRef buffer = NULL;
    CVReturn status = CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(NULL,
      pool, (__bridge CFDictionaryRef)limit, &buffer);
    return status == kCVReturnSuccess ? buffer : NULL;
  }
}

typedef struct {
  int64_t ticks;
  int32_t scale;
} RVTime;

typedef struct {
  RVTime duration;
  uint32_t width;
  uint32_t height;
  uint32_t audio;
  uint32_t video;
  double transform[4];
  uint32_t matrix;
  uint32_t pixel_format;
  uint32_t proxy_eligible;
} RVInfo;

static void fail(char *message, NSString *reason) {
  snprintf(message, 512, "%s", (reason ?: @"Media operation failed").UTF8String);
}

static NSURL *file_url(const char *path) {
  return [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
}

static RVTime exact_time(CMTime t) {
  if (!CMTIME_IS_NUMERIC(t) || t.epoch != 0 || t.timescale <= 0) return (RVTime){0,0};
  return (RVTime){t.value,t.timescale};
}

@interface RVSource : NSObject
@property(nonatomic, strong) AVURLAsset *asset;
@property(nonatomic, strong) AVAssetTrack *track;
@property(nonatomic, strong) AVAssetReader *reader;
@property(nonatomic, strong) AVAssetReaderTrackOutput *output;
@end

@implementation RVSource
- (void)dealloc { [_reader cancelReading]; }
@end

// Restrict the two-plane path to opaque SDR 4:2:0 recordings. Keep
// unusual tracks and ambiguous color descriptions on the system decoder.
static BOOL rv_is_420_8(CMFormatDescriptionRef description, FourCharCode codec) {
  NSDictionary *atoms = (__bridge NSDictionary *)CMFormatDescriptionGetExtension(
    description, kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms);
  if (![atoms isKindOfClass:[NSDictionary class]]) return NO;
  if (codec == kCMVideoCodecType_H264) {
    NSData *config = atoms[@"avcC"];
    if (![config isKindOfClass:[NSData class]] || config.length < 7) return NO;
    const uint8_t *avc = config.bytes;
    // Baseline, Main and High profiles use 8-bit 4:2:0.
    return avc[0] == 1 && (avc[1] == 66 || avc[1] == 77 || avc[1] == 100);
  }
  if (codec == kCMVideoCodecType_HEVC) {
    NSData *config = atoms[@"hvcC"];
    if (![config isKindOfClass:[NSData class]] || config.length < 23) return NO;
    const uint8_t *hevc = config.bytes;
    // HEVCDecoderConfigurationRecord signals chroma format and both
    // bit depths, including for Main 10 streams carrying 8-bit pictures.
    return hevc[0] == 1 && (hevc[16] & 3) == 1 &&
      (hevc[17] & 7) == 0 && (hevc[18] & 7) == 0;
  }
  return NO;
}

static void rv_planar_options(AVAssetTrack *track, RVInfo *info) {
  NSArray *descriptions = track.formatDescriptions;
  if (descriptions.count != 1 || [track hasMediaCharacteristic:AVMediaCharacteristicContainsAlphaChannel]) return;
  CMFormatDescriptionRef format = (__bridge CMFormatDescriptionRef)descriptions.firstObject;
  if (!rv_is_420_8(format, CMFormatDescriptionGetMediaSubType(format))) return;
  CMVideoDimensions dims = CMVideoFormatDescriptionGetDimensions(format);
  if (dims.width <= 0 || dims.height <= 0 || (dims.width & 1) || (dims.height & 1)) return;
  NSDictionary *tags = (__bridge NSDictionary *)CMFormatDescriptionGetExtensions(format);
  id fieldCount = tags[(__bridge NSString *)kCMFormatDescriptionExtension_FieldCount];
  if (fieldCount && ![fieldCount isEqual:@1]) return;
  id transfer = tags[(__bridge NSString *)kCVImageBufferTransferFunctionKey];
  if (transfer && ![transfer isEqual:(__bridge NSString *)kCVImageBufferTransferFunction_ITU_R_709_2]
      && ![transfer isEqual:(__bridge NSString *)kCVImageBufferTransferFunction_sRGB]) return;
  id primaries = tags[(__bridge NSString *)kCVImageBufferColorPrimariesKey];
  if (primaries && ![primaries isEqual:(__bridge NSString *)kCVImageBufferColorPrimaries_ITU_R_709_2]
      && ![primaries isEqual:(__bridge NSString *)kCVImageBufferColorPrimaries_SMPTE_C]
      && ![primaries isEqual:(__bridge NSString *)kCVImageBufferColorPrimaries_EBU_3213]) return;
  id chroma = tags[(__bridge NSString *)kCVImageBufferChromaLocationTopFieldKey];
  if (chroma && ![chroma isEqual:(__bridge NSString *)kCVImageBufferChromaLocation_Left]
      && ![chroma isEqual:(__bridge NSString *)kCVImageBufferChromaLocation_Center]) return;
  id matrix = tags[(__bridge NSString *)kCVImageBufferYCbCrMatrixKey];
  // Untagged SDR can be decoded through the system RGB path.
  // A different explicit matrix needs separate color validation.
  if (!matrix) {
    info->proxy_eligible = 1;
    return;
  }
  if ([matrix isEqual:(__bridge NSString *)kCVImageBufferYCbCrMatrix_ITU_R_709_2]) {
    info->matrix = 709;
  } else if ([matrix isEqual:(__bridge NSString *)kCVImageBufferYCbCrMatrix_ITU_R_601_4]) {
    info->matrix = 601;
  } else {
    return;
  }
  info->proxy_eligible = 1;
  info->pixel_format = [tags[(__bridge NSString *)kCMFormatDescriptionExtension_FullRangeVideo] isEqual:@YES]
    ? kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
    : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
}

// AVFoundation cannot infer this container from the OSV suffix. Supplying
// the MIME type retains the original URL and both video tracks, including
// the front lens which can be disabled for ordinary movie playback.
static AVURLAsset *rv_movie(NSURL *url, BOOL overrideType, char *message) {
  NSMutableDictionary *options = [@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES } mutableCopy];
  if (overrideType) {
    if (@available(macOS 14.0, *)) {
      options[AVURLAssetOverrideMIMETypeKey] = @"video/mp4";
    } else {
      fail(message, @"OSV reading requires macOS 14 or newer");
      return nil;
    }
  }
  return [AVURLAsset URLAssetWithURL:url options:options];
}

static BOOL rv_lens(AVAssetTrack *track) {
  if (track.formatDescriptions.count != 1 ||
      !CGAffineTransformIsIdentity(track.preferredTransform) ||
      CMTimeCompare(track.timeRange.start, kCMTimeZero) != 0) return NO;
  CMFormatDescriptionRef format = (__bridge CMFormatDescriptionRef)track.formatDescriptions.firstObject;
  CGSize size = track.naturalSize;
  return CMFormatDescriptionGetMediaSubType(format) == kCMVideoCodecType_HEVC &&
    size.width > 0 && size.width == size.height;
}

// All asset and reader calls run on a media worker. Track metadata is
// fetched once and retained with the source for later seeks.
void *rv_source_open(const char *path, uint32_t panorama, RVInfo *info, void **front, char *message) {
  @autoreleasepool {
    @try {
      RVSource *source = [RVSource new];
      source.asset = rv_movie(file_url(path), panorama != 0, message);
      if (!source.asset) return NULL;
      RVSource *other = nil;
      NSUInteger videos = 0;
      for (AVAssetTrack *track in source.asset.tracks) {
        if ([track.mediaType isEqualToString:AVMediaTypeAudio]) info->audio = 1;
        if (![track.mediaType isEqualToString:AVMediaTypeVideo]) continue;
        videos++;
        if (videos == 1) source.track = track;
        if (panorama && videos == 2) {
          other = [RVSource new];
          other.asset = source.asset;
          other.track = track;
        }
      }
      if (panorama && (videos != 2 || !rv_lens(source.track) || !rv_lens(other.track) ||
          !CGSizeEqualToSize(source.track.naturalSize, other.track.naturalSize) ||
          CMTimeCompare(source.track.timeRange.duration, other.track.timeRange.duration) != 0)) {
        fail(message, @"Expected two simultaneous square HEVC tracks in the OSV recording");
        return NULL;
      }
      if (!source.track && !info->audio) {
        fail(message, @"No supported video or audio tracks");
        return NULL;
      }
      if (source.track) {
        info->video = 1;
        @try {
          if (!panorama) rv_planar_options(source.track, info);
        } @catch (NSException *exception) {
          // Optional color metadata must never prevent an ordinary RGB read.
          info->matrix = 0;
          info->pixel_format = 0;
          info->proxy_eligible = 0;
        }
        CGAffineTransform t = source.track.preferredTransform;
        CGSize size = source.track.naturalSize;
        CGRect bounds = CGRectApplyAffineTransform((CGRect){CGPointZero, size},t);
        info->width = (uint32_t)llround(fabs(bounds.size.width));
        info->height = (uint32_t)llround(fabs(bounds.size.height));
        info->transform[0] = t.a;
        info->transform[1] = t.b;
        info->transform[2] = t.c;
        info->transform[3] = t.d;
      }
      info->duration = exact_time(panorama ? source.track.timeRange.duration : source.asset.duration);
      if (other) *front = (__bridge_retained void *)other;
      return (__bridge_retained void *)source;
    } @catch (NSException *exception) {
      fail(message, exception.reason);
      return NULL;
    }
  }
}

// Share only the immutable recording and track. Each independent time
// owns its reader and output, including cancellation and lookahead.
void *rv_source_cursor(void *handle) {
  @autoreleasepool {
    @try {
      RVSource *source = (__bridge RVSource *)handle;
      if (!source.track) return NULL;
      RVSource *cursor = [RVSource new];
      cursor.asset = source.asset;
      cursor.track = source.track;
      return (__bridge_retained void *)cursor;
    } @catch (NSException *exception) {
      return NULL;
    }
  }
}

void rv_release(void *object) {
  @autoreleasepool { (void)CFBridgingRelease(object); }
}

// A cursor uses source PTS. The reader consumes track time. An edit
// list can offset these by the entire reorder delay of the first GOP.
static AVSampleCursor *rv_cursor(RVSource *source, CMTime requested, CMTimeMapping *range) {
  if (!source.asset.providesPreciseDurationAndTiming || !source.track.canProvideSampleCursors) {
    return nil;
  }
  for (AVAssetTrackSegment *segment in source.track.segments) {
    CMTimeMapping m = segment.timeMapping;
    if (segment.empty || !CMTimeRangeContainsTime(m.target, requested)) continue;
    CMTime time = CMTimeMapTimeFromRangeToRange(requested, m.target, m.source);
    if (!CMTIME_IS_NUMERIC(time)) return nil;
    *range = m;
    return [source.track makeSampleCursorWithPresentationTimeStamp:time];
  }
  return nil;
}

static CMTime rv_track_time(AVSampleCursor *cursor, CMTimeMapping range) {
  CMTime pts = cursor.presentationTimeStamp;
  if (!CMTIME_IS_NUMERIC(pts) || pts.epoch != 0) return kCMTimeInvalid;
  if (CMTimeCompare(pts, range.source.start) <= 0) return range.target.start;
  if (!CMTimeRangeContainsTime(range.source, pts)) return kCMTimeInvalid;
  return CMTimeMapTimeFromRangeToRange(pts, range.source, range.target);
}

// Starting at the exact preceding presentation sample avoids converting
// the decoder's internal preroll into unused pixel buffers.
static CMTime rv_video_start(RVSource *source, CMTime requested) {
  if (CMTimeCompare(requested, kCMTimeZero) == 0) return kCMTimeZero;
  CMTimeMapping range;
  AVSampleCursor *cursor = rv_cursor(source, requested, &range);
  if (cursor) {
    CMTime start = rv_track_time(cursor, range);
    if (CMTIME_IS_NUMERIC(start) && CMTimeCompare(start, requested) <= 0) return start;
  }
  return CMTimeMaximum(kCMTimeZero, CMTimeSubtract(requested, CMTimeMake(1, 5)));
}

// Source inspection uses neighboring timestamps in presentation order.
// Cursor traversal reads timing metadata and leaves the decoder untouched.
int rv_neighbors(void *handle, RVTime at, RVTime *prior, RVTime *next, RVTime *step) {
  @autoreleasepool {
    @try {
      RVSource *source = (__bridge RVSource *)handle;
      CMTime now = CMTimeMake(at.ticks, at.scale);
      CMTimeMapping range;
      AVSampleCursor *cursor = rv_cursor(source, now, &range);
      if (!cursor || source.track.segments.count != 1) return 0;
      CMTime actual = rv_track_time(cursor, range);
      if (!CMTIME_IS_NUMERIC(actual) || CMTimeCompare(actual, now) != 0) return 0;
      *step = exact_time(source.track.minFrameDuration);
      if ([cursor stepInPresentationOrderByCount:-1] == -1) {
        *prior = exact_time(rv_track_time(cursor, range));
        if ([cursor stepInPresentationOrderByCount:1] != 1) return 0;
      }
      if ([cursor stepInPresentationOrderByCount:1] == 1) {
        *next = exact_time(rv_track_time(cursor, range));
      }
      return 1;
    } @catch (NSException *exception) {
      return 0;
    }
  }
}

int rv_seek(void *handle, RVTime seek, uint32_t pixel_format, char *message) {
  @autoreleasepool {
    @try {
      RVSource *source = (__bridge RVSource *)handle;
      [source.reader cancelReading];
      source.output = nil;
      NSError *error = nil;
      source.reader = [[AVAssetReader alloc] initWithAsset:source.asset error:&error];
      if (!source.reader) { fail(message,error.localizedDescription); return 0; }
      source.output = [[AVAssetReaderTrackOutput alloc] initWithTrack:source.track
        outputSettings:pixel_attributes(pixel_format)];
      source.output.alwaysCopiesSampleData = NO;
      if (![source.reader canAddOutput:source.output]) {
        fail(message, @"Cannot decode the selected video track");
        return 0;
      }
      [source.reader addOutput:source.output];
      CMTime start = rv_video_start(source, CMTimeMake(seek.ticks,seek.scale));
      source.reader.timeRange = CMTimeRangeFromTimeToTime(start,source.asset.duration);
      if (![source.reader startReading]) {
        fail(message, source.reader.error.localizedDescription);
        return 0;
      }
      return 1;
    } @catch (NSException *exception) {
      fail(message, exception.reason);
      return 0;
    }
  }
}

int rv_next(void *handle, RVTime *pts, CVPixelBufferRef *buffer, char *message) {
  @autoreleasepool {
    @try {
      RVSource *source = (__bridge RVSource *)handle;
      CMSampleBufferRef sample = [source.output copyNextSampleBuffer];
      if (!sample) {
        if (source.reader.status == AVAssetReaderStatusCompleted) return 0;
        fail(message, source.reader.error.localizedDescription);
        return -1;
      }
      *pts = exact_time(CMSampleBufferGetPresentationTimeStamp(sample));
      CVPixelBufferRef pixels = CMSampleBufferGetImageBuffer(sample);
      if (pixels) *buffer = CVPixelBufferRetain(pixels);
      CFRelease(sample);
      if (!pixels) { fail(message, @"Missing decoded video buffer"); return -1; }
      return 1;
    } @catch (NSException *exception) {
      fail(message, exception.reason);
      return -1;
    }
  }
}

@interface RVWriter : NSObject
@property(nonatomic, strong) AVAssetWriter *writer;
@property(nonatomic, strong) AVAssetWriterInput *video;
@property(nonatomic, strong) AVAssetWriterInput *audio;
@property(nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor *adaptor;
@property(nonatomic) BOOL videoEnded;
@property(nonatomic) BOOL audioEnded;
@end

@implementation RVWriter
- (void)dealloc {
  if (_writer.status == AVAssetWriterStatusWriting) [_writer cancelWriting];
}
@end

void *rv_writer_open(const char *path, uint32_t width, uint32_t height, RVTime step,
                     int32_t movieScale, int32_t videoScale, int sound, int hardware, int intra, char *message) {
  @autoreleasepool {
    @try {
      RVWriter *w = [RVWriter new];
      NSError *error = nil;
      w.writer = [[AVAssetWriter alloc] initWithURL:file_url(path) fileType:AVFileTypeMPEG4 error:&error];
      if (!w.writer) { fail(message,error.localizedDescription); return NULL; }
      w.writer.movieTimeScale = movieScale;
      double rate = (double)step.scale / step.ticks;
      NSMutableDictionary *compression = [@{
        AVVideoAverageBitRateKey: @(llround(fmax(500000, width * (double)height * rate * (intra ? 0.95 : 0.19)))),
        AVVideoExpectedSourceFrameRateKey: @(rate),
        AVVideoAllowFrameReorderingKey: @NO
      } mutableCopy];
      if (intra) compression[AVVideoMaxKeyFrameIntervalKey] = @1;
      NSDictionary *settings = @{
        AVVideoCodecKey: AVVideoCodecTypeH264,
        AVVideoWidthKey: @(width), AVVideoHeightKey: @(height),
        // Select an explicit matrix even for small proxies. Otherwise an
        // untagged H.264 stream may be decoded with a resolution-based guess.
        AVVideoColorPropertiesKey: @{
          AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
          AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
          AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2
        },
        AVVideoEncoderSpecificationKey: @{
          (id)kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: @YES,
          (id)kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: @(hardware != 0)
        },
        AVVideoCompressionPropertiesKey: compression
      };
      w.video = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:settings];
      w.video.mediaTimeScale = videoScale;
      if (![w.writer canAddInput:w.video]) { fail(message,@"Invalid H.264 output settings"); return NULL; }
      [w.writer addInput:w.video];
      w.adaptor = [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:w.video
        sourcePixelBufferAttributes:nil];
      if (sound) {
        w.audio = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:@{
          AVFormatIDKey: @(kAudioFormatMPEG4AAC), AVNumberOfChannelsKey: @2, AVSampleRateKey: @48000,
          AVEncoderBitRateKey: @192000
        }];
        if (![w.writer canAddInput:w.audio]) { fail(message,@"Invalid AAC settings"); return NULL; }
        [w.writer addInput:w.audio];
      }
      if (![w.writer startWriting]) { fail(message,w.writer.error.localizedDescription); return NULL; }
      [w.writer startSessionAtSourceTime:kCMTimeZero];
      return (__bridge_retained void *)w;
    } @catch (NSException *exception) {
      fail(message,exception.reason);
      return NULL;
    }
  }
}

// The muxer can apply backpressure to either stream until the other one
// advances. Never wait exclusively for the stream with the earlier timestamp.
int rv_writer_next(void *handle, int video, int audio, int preferAudio, char *message) {
  @autoreleasepool {
    @try {
      RVWriter *w = (__bridge RVWriter *)handle;
      if (!video && !w.videoEnded) { [w.video markAsFinished]; w.videoEnded = YES; }
      if (!audio && !w.audioEnded) { [w.audio markAsFinished]; w.audioEnded = YES; }
      double deadline = NSProcessInfo.processInfo.systemUptime + 10.;
      while (w.writer.status == AVAssetWriterStatusWriting) {
        BOOL sound = audio && w.audio.readyForMoreMediaData;
        if (sound && preferAudio) return 2;
        if (video && w.video.readyForMoreMediaData) return 1;
        if (sound) return 2;
        if (NSProcessInfo.processInfo.systemUptime > deadline) break;
        [NSThread sleepForTimeInterval:0.001];
      }
      fail(message,w.writer.error.localizedDescription ?: @"No active encoder input is accepting data");
      return 0;
    } @catch (NSException *exception) {
      fail(message,exception.reason);
      return 0;
    }
  }
}

int rv_write_frame(void *handle, CVPixelBufferRef buffer, RVTime at, char *message) {
  @autoreleasepool {
    @try {
      RVWriter *w = (__bridge RVWriter *)handle;
      if (![w.adaptor appendPixelBuffer:buffer withPresentationTime:CMTimeMake(at.ticks,at.scale)]) {
        fail(message,w.writer.error.localizedDescription);
        return 0;
      }
      return 1;
    } @catch (NSException *exception) {
      fail(message,exception.reason);
      return 0;
    }
  }
}

static CMSampleBufferRef pcm_samples(const float *pcm, uint32_t count, int64_t start) {
  AudioStreamBasicDescription fmt = {
    .mSampleRate = 48000, .mFormatID = kAudioFormatLinearPCM,
    .mFormatFlags = kAudioFormatFlagsNativeFloatPacked,
    .mBytesPerPacket = 8, .mFramesPerPacket = 1,
    .mBytesPerFrame = 8, .mChannelsPerFrame = 2, .mBitsPerChannel = 32
  };
  CMAudioFormatDescriptionRef format = NULL;
  CMBlockBufferRef block = NULL;
  CMSampleBufferRef sample = NULL;
  size_t bytes = (size_t)count * 8;
  size_t size = 8;
  CMSampleTimingInfo timing = { CMTimeMake(1,48000), CMTimeMake(start,48000), kCMTimeInvalid };
  if (!CMAudioFormatDescriptionCreate(NULL,&fmt,0,NULL,0,NULL,NULL,&format)
      && !CMBlockBufferCreateWithMemoryBlock(NULL,NULL,bytes,NULL,NULL,0,bytes,kCMBlockBufferAssureMemoryNowFlag,&block)
      && !CMBlockBufferReplaceDataBytes(pcm,block,0,bytes)) {
    CMSampleBufferCreateReady(NULL,block,format,count,1,&timing,1,&size,&sample);
  }
  if (block) CFRelease(block);
  if (format) CFRelease(format);
  return sample;
}

int rv_write_audio(void *handle, const float *pcm, uint32_t count, int64_t start, char *message) {
  @autoreleasepool {
    @try {
      RVWriter *w = (__bridge RVWriter *)handle;
      CMSampleBufferRef sample = pcm_samples(pcm,count,start);
      if (!sample) { fail(message,@"Cannot prepare the audio sample buffer"); return 0; }
      BOOL ok = [w.audio appendSampleBuffer:sample];
      CFRelease(sample);
      if (!ok) fail(message,w.writer.error.localizedDescription);
      return ok;
    } @catch (NSException *exception) {
      fail(message,exception.reason);
      return 0;
    }
  }
}

int rv_writer_finish(void *handle, RVTime end, char *message) {
  @autoreleasepool {
    @try {
      RVWriter *w = (__bridge RVWriter *)handle;
      [w.writer endSessionAtSourceTime:CMTimeMake(end.ticks,end.scale)];
      if (!w.videoEnded) [w.video markAsFinished];
      if (!w.audioEnded) [w.audio markAsFinished];
      dispatch_semaphore_t done = dispatch_semaphore_create(0);
      [w.writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
      if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC))) {
        fail(message,@"Timed out while finalizing the movie");
        return 0;
      }
      if (w.writer.status == AVAssetWriterStatusCompleted) return 1;
      fail(message,w.writer.error.localizedDescription);
      return 0;
    } @catch (NSException *exception) {
      fail(message,exception.reason);
      return 0;
    }
  }
}

// Decode only the requested interval. PTS determines placement, preserving
// initial silence, edit list gaps and partial samples at each boundary.
int rv_read_audio(void *handle, int64_t start, uint32_t frames, float *dest, char *message) {
  @autoreleasepool {
    @try {
      RVSource *source = (__bridge RVSource *)handle;
      AVAssetTrack *audio = nil;
      for (AVAssetTrack *track in source.asset.tracks) {
        if ([track.mediaType isEqualToString:AVMediaTypeAudio]) { audio = track; break; }
      }
      if (!audio) { fail(message,@"Missing audio track"); return 0; }
      NSError *error = nil;
      AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:source.asset error:&error];
      if (!reader) { fail(message,error.localizedDescription); return 0; }
      AVAssetReaderTrackOutput *output = [[AVAssetReaderTrackOutput alloc] initWithTrack:audio outputSettings:@{
        AVFormatIDKey:@(kAudioFormatLinearPCM), AVSampleRateKey:@48000, AVNumberOfChannelsKey:@2,
        AVLinearPCMBitDepthKey:@32, AVLinearPCMIsFloatKey:@YES, AVLinearPCMIsBigEndianKey:@NO,
        AVLinearPCMIsNonInterleaved:@NO
      }];
      output.alwaysCopiesSampleData = NO;
      [reader addOutput:output];
      reader.timeRange = CMTimeRangeMake(CMTimeMake(start,48000),CMTimeMake(frames,48000));
      if (![reader startReading]) { fail(message,reader.error.localizedDescription); return 0; }
      for (;;) {
        CMSampleBufferRef sample = [output copyNextSampleBuffer];
        if (!sample) break;
        CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sample);
        const AudioStreamBasicDescription *fmt = CMAudioFormatDescriptionGetStreamBasicDescription(
          CMSampleBufferGetFormatDescription(sample));
        CMTime pts = CMTimeConvertScale(CMSampleBufferGetPresentationTimeStamp(sample),48000,kCMTimeRoundingMethod_Default);
        if (!fmt || !block || fmt->mBytesPerFrame != 8 || fmt->mSampleRate != 48000 ||
            !(fmt->mFormatFlags & kAudioFormatFlagIsFloat) || !CMTIME_IS_NUMERIC(pts)) {
          CFRelease(sample); fail(message,@"Unsupported PCM sample layout"); return 0;
        }
        int64_t count = CMSampleBufferGetNumSamples(sample);
        int64_t begin = MAX(start,pts.value);
        int64_t end = MIN(start+frames,pts.value+count);
        OSStatus status = noErr;
        if (begin < end) status = CMBlockBufferCopyDataBytes(block,(size_t)(begin-pts.value)*8,
          (size_t)(end-begin)*8,dest+2*(begin-start));
        CFRelease(sample);
        if (status) { fail(message,@"Could not read PCM samples"); return 0; }
      }
      if (reader.status == AVAssetReaderStatusCompleted) return 1;
      fail(message,reader.error.localizedDescription);
      return 0;
    } @catch (NSException *exception) {
      fail(message,exception.reason);
      return 0;
    }
  }
}

// The preview device consumes the same stereo samples as delivery. Manual
// mode connects only to an in-memory sink and never opens a hardware output.
@interface RVSound : NSObject
@property(nonatomic, strong) AVAudioEngine *engine;
@property(nonatomic, strong) AVAudioPlayerNode *player;
@property(nonatomic, strong) AVAudioFormat *format;
@property(nonatomic, strong) AVAudioPCMBuffer *sink;
@property(nonatomic) AVAudioFramePosition manualOrigin;
@end

@implementation RVSound
- (void)dealloc {
  [_player stop];
  [_engine stop];
}
@end

void *rv_sound_open(int manual, char *message) {
  @autoreleasepool {
    @try {
      RVSound *sound = [RVSound new];
      sound.engine = [AVAudioEngine new];
      sound.player = [AVAudioPlayerNode new];
      sound.format = [[AVAudioFormat alloc] initStandardFormatWithSampleRate:48000 channels:2];
      NSError *error = nil;
      if (manual) {
        if (![sound.engine enableManualRenderingMode:AVAudioEngineManualRenderingModeOffline
          format:sound.format maximumFrameCount:4096 error:&error]) {
          fail(message,error.localizedDescription);
          return NULL;
        }
        sound.sink = [[AVAudioPCMBuffer alloc] initWithPCMFormat:sound.format frameCapacity:4096];
      }
      [sound.engine attachNode:sound.player];
      [sound.engine connect:sound.player to:sound.engine.mainMixerNode format:sound.format];
      [sound.engine prepare];
      if (![sound.engine startAndReturnError:&error]) {
        fail(message,error.localizedDescription);
        return NULL;
      }
      return (__bridge_retained void *)sound;
    } @catch (NSException *exception) { fail(message,exception.reason); return NULL; }
  }
}

int rv_sound_schedule(void *handle, const float *input, uint32_t frames, char *message) {
  @autoreleasepool {
    @try {
      RVSound *sound = (__bridge RVSound *)handle;
      AVAudioPCMBuffer *buffer = [[AVAudioPCMBuffer alloc] initWithPCMFormat:sound.format frameCapacity:frames];
      if (!buffer.floatChannelData) { fail(message,@"Missing preview audio storage"); return 0; }
      buffer.frameLength = frames;
      float *left = buffer.floatChannelData[0], *right = buffer.floatChannelData[1];
      for (uint32_t i = 0; i < frames; i++) {
        left[i] = input[2*i];
        right[i] = input[2*i+1];
      }
      [sound.player scheduleBuffer:buffer completionHandler:nil];
      return 1;
    } @catch (NSException *exception) { fail(message,exception.reason); return 0; }
  }
}

// Reuse the current device when a late reader exhausts its scheduled PCM.
// Stopping the node resets its sample time. A manual engine's render time
// keeps advancing, so expose the same relative clock for both sinks.
int rv_sound_reset(void *handle, char *message) {
  @autoreleasepool {
    @try {
      RVSound *sound = (__bridge RVSound *)handle;
      [sound.player stop];
      if (sound.sink) sound.manualOrigin = sound.engine.manualRenderingSampleTime;
      return 1;
    } @catch (NSException *exception) { fail(message,exception.reason); return 0; }
  }
}

int64_t rv_sound_position(void *handle, int start, char *message) {
  @autoreleasepool {
    @try {
      RVSound *sound = (__bridge RVSound *)handle;
      if (start) [sound.player play];
      if (!sound.engine.running) { fail(message,@"Audio playback stopped"); return -1; }
      if (sound.sink) return sound.engine.manualRenderingSampleTime - sound.manualOrigin;
      AVAudioTime *output = sound.player.lastRenderTime;
      AVAudioTime *at = output ? [sound.player playerTimeForNodeTime:output] : nil;
      return at.isSampleTimeValid ? MAX(at.sampleTime,0) : 0;
    } @catch (NSException *exception) { fail(message,exception.reason); return -1; }
  }
}

int rv_sound_read(void *handle, uint32_t frames, float *dest, char *message) {
  @autoreleasepool {
    @try {
      RVSound *sound = (__bridge RVSound *)handle;
      if (!sound.sink || frames > sound.sink.frameCapacity) {
        fail(message,@"Invalid manual audio request");
        return 0;
      }
      NSError *error = nil;
      AVAudioEngineManualRenderingStatus status = [sound.engine renderOffline:frames toBuffer:sound.sink error:&error];
      if (status != AVAudioEngineManualRenderingStatusSuccess || sound.sink.frameLength != frames ||
        !sound.sink.floatChannelData) {
        fail(message,error.localizedDescription ?: @"Manual rendering failed");
        return 0;
      }
      for (uint32_t i = 0; i < frames; i++) {
        dest[2*i] = sound.sink.floatChannelData[0][i];
        dest[2*i+1] = sound.sink.floatChannelData[1][i];
      }
      return 1;
    } @catch (NSException *exception) { fail(message,exception.reason); return 0; }
  }
}
