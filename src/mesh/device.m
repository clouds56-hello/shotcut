// One private instance per active mesh review. All calls run on its worker.
#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>
#import <Metal/Metal.h>
#import <MetalPerformanceShaders/MetalPerformanceShaders.h>
#import "../metal/coverage.h"

typedef struct {
  uint32_t texture, first, count, mode;
  float opacity, wire, gain[3];
} MeshDraw;

typedef NS_ENUM(uint32_t, MeshBlend) {
  MeshNormal, MeshScreen, MeshPart, MeshOverlap, MeshBlendCount
};

@interface MeshRenderer : NSObject {
@public
  id<MTLDevice> device;
  id<MTLCommandQueue> queue;
  id<MTLRenderPipelineState> blend[MeshBlendCount];
  id<MTLTexture> canvas, coverage, blurred;
  NSMutableArray<id<MTLTexture>> *atlas;
  NSUInteger prepared;
}
@end
@implementation MeshRenderer
@end

_Static_assert(sizeof(MeshDraw) == 36, "Keep MeshDraw and Rust Packet in sync.");

static id<MTLTexture> surface(MeshRenderer *r, uint32_t width, uint32_t height,
                              MTLTextureUsage usage, BOOL mipmapped) {
  MTLTextureDescriptor *spec = [MTLTextureDescriptor
    texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:width height:height mipmapped:mipmapped];
  spec.storageMode = r->device.hasUnifiedMemory ? MTLStorageModeShared : MTLStorageModeManaged;
  spec.usage = usage;
  return [r->device newTextureWithDescriptor:spec];
}

void *mesh_create(const uint8_t *source, size_t length, uint32_t w, uint32_t h) {
  @autoreleasepool {
    @try {
      MeshRenderer *r = [MeshRenderer new];
      r->device = MTLCreateSystemDefaultDevice();
      r->queue = [r->device newCommandQueue];
      r->atlas = [NSMutableArray array];
      NSString *code = [[NSString alloc] initWithBytes:source length:length encoding:NSUTF8StringEncoding];
      id<MTLLibrary> library = [r->device newLibraryWithSource:code options:nil error:nil];
      if (!library || !r->queue) return NULL;
      r->canvas = surface(r,w,h,MTLTextureUsageRenderTarget|MTLTextureUsageShaderRead,NO);
      r->blurred = surface(r,w,h,MTLTextureUsageShaderRead|MTLTextureUsageShaderWrite,NO);
      if (!r->canvas || !r->blurred) return NULL;
      r->coverage = coverageTarget(r->device, r->canvas);
      if (!r->coverage) return NULL;
      for (uint32_t i=0; i<MeshBlendCount; ++i) {
        MTLRenderPipelineDescriptor *spec = [MTLRenderPipelineDescriptor new];
        spec.rasterSampleCount = r->coverage.sampleCount;
        spec.vertexFunction = [library newFunctionWithName:@"mesh_vertex"];
        spec.fragmentFunction = [library newFunctionWithName:i >= MeshPart ? @"mesh_matte" : @"mesh_fragment"];
        MTLRenderPipelineColorAttachmentDescriptor *color = spec.colorAttachments[0];
        color.pixelFormat = MTLPixelFormatBGRA8Unorm;
        color.blendingEnabled = YES;
        color.sourceRGBBlendFactor = color.sourceAlphaBlendFactor = MTLBlendFactorOne;
        color.destinationRGBBlendFactor = i == MeshScreen ? MTLBlendFactorOneMinusSourceColor : MTLBlendFactorOneMinusSourceAlpha;
        color.destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        if (i == MeshOverlap) {
          color.writeMask = MTLColorWriteMaskRed;
          color.sourceRGBBlendFactor = MTLBlendFactorZero;
        }
        r->blend[i] = [r->device newRenderPipelineStateWithDescriptor:spec error:nil];
        if (!r->blend[i]) return NULL;
      }
      return (__bridge_retained void *)r;
    } @catch(NSException *ex) { return NULL; }
  }
}

void mesh_release(void *object) {
  @autoreleasepool { MeshRenderer *r = (__bridge_transfer MeshRenderer *)object; (void)r; }
}

size_t mesh_texture_bytes(void *object) {
  @autoreleasepool {
    MeshRenderer *r = (__bridge MeshRenderer *)object;
    size_t size = r->canvas.allocatedSize + r->blurred.allocatedSize + r->coverage.allocatedSize;
    for (id<MTLTexture> texture in r->atlas) size += texture.allocatedSize;
    return size;
  }
}

// The background loader can decode upcoming artwork without touching a
// renderer. The bitmap remains owned by the caller throughout this call.
int mesh_decode(const uint8_t *png, size_t length, uint32_t w, uint32_t h,
                uint8_t *pixels, size_t capacity) {
  @autoreleasepool {
    @try {
      if (!w || !h || w > 8192 || h > 8192 || !pixels || capacity != 4u*w*h) return 0;
      NSData *data = [NSData dataWithBytesNoCopy:(void *)png length:length freeWhenDone:NO];
      CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
      if (!source) return 0;
      CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
      CFRelease(source);
      if (!image) return 0;
      BOOL valid = CGImageGetWidth(image)==w && CGImageGetHeight(image)==h;
      CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
      CGContextRef ctx = valid ? CGBitmapContextCreate(pixels,w,h,8,4*w,space,
        kCGImageAlphaPremultipliedFirst|kCGBitmapByteOrder32Little) : NULL;
      CGColorSpaceRelease(space);
      if (ctx) CGContextDrawImage(ctx, CGRectMake(0,0,w,h), image);
      CGImageRelease(image);
      if (!ctx) return 0;
      CGContextRelease(ctx);
      return 1;
    } @catch(NSException *ex) { return 0; }
  }
}

int mesh_upload(void *object, const uint8_t *pixels, size_t length, uint32_t w, uint32_t h) {
  @autoreleasepool {
    @try {
      if (!w || !h || w > 8192 || h > 8192 || !pixels || length != 4u*w*h) return 0;
      MeshRenderer *r = (__bridge MeshRenderer *)object;
      id<MTLTexture> texture = surface(r,w,h,MTLTextureUsageShaderRead,YES);
      if (!texture) return 0;
      [texture replaceRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0
        withBytes:pixels bytesPerRow:w*4];
      [r->atlas addObject:texture];
      return 1;
    } @catch(NSException *ex) { return 0; }
  }
}

int mesh_draw(void *object, const float *vertices, size_t count, const MeshDraw *draws,
              size_t layers, float sigma, const uint32_t *sample, uint8_t *pixels, size_t capacity) {
  @autoreleasepool {
    @try {
      MeshRenderer *r = (__bridge MeshRenderer *)object;
      id<MTLCommandBuffer> commands = [r->queue commandBuffer];
      // The atlas is immutable. Prepare all new sprites together, once,
      // using the premultiplied pixels that will be composited on screen.
      if (r->prepared < r->atlas.count) {
        id<MTLBlitCommandEncoder> blit = [commands blitCommandEncoder];
        if (!blit) return 0;
        for (NSUInteger i=r->prepared; i<r->atlas.count; ++i) {
          id<MTLTexture> art = r->atlas[i];
          if (art.mipmapLevelCount > 1) [blit generateMipmapsForTexture:art];
        }
        [blit endEncoding];
      }
      id<MTLTexture> output = r->canvas;
      if (sample) {
        if (sample[0] >= r->canvas.width || sample[1] >= r->canvas.height ||
            !layers || layers > 96 || capacity != layers*4 || sigma != 0) return 0;
        output = surface(r, layers, 1, MTLTextureUsageRenderTarget, NO);
        if (!output) return 0;
      }
      id<MTLTexture> coverage = sample ? coverageTarget(r->device, output) : r->coverage;
      if (!coverage) return 0;
      MTLRenderPassDescriptor *pass = colorPass(output, coverage, 0);
      id<MTLRenderCommandEncoder> encoder = [commands renderCommandEncoderWithDescriptor:pass];
      if (!encoder) return 0;
      if (count) {
        id<MTLBuffer> data = [r->device newBufferWithBytes:vertices length:count*16 options:MTLResourceStorageModeShared];
        if (!data) return 0;
        [encoder setVertexBuffer:data offset:0 atIndex:0];
      }
      for (size_t i=0; i<layers; ++i) {
        MeshDraw d = draws[i];
        if (d.texture>=r->atlas.count || d.first+(size_t)d.count>count || d.mode>=MeshBlendCount) return 0;
        if (sample) {
          // Shift each layer by whole pixels so the selected texel lands in
          // its own column. Preserve the original viewport scale, triangle
          // coverage, texture derivatives and mip selection.
          MTLViewport viewport = {(double)i - sample[0], -(double)sample[1],
            (double)r->canvas.width, (double)r->canvas.height, 0, 1};
          MTLScissorRect rect = {i, 0, 1, 1};
          [encoder setViewport:viewport];
          [encoder setScissorRect:rect];
        }
        [encoder setRenderPipelineState:r->blend[d.mode]];
        [encoder setFragmentTexture:r->atlas[d.texture] atIndex:0];
        float params[] = { d.opacity, d.wire, d.gain[0], d.gain[1], d.gain[2] };
        [encoder setFragmentBytes:params length:sizeof(params) atIndex:0];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:d.first vertexCount:d.count];
      }
      [encoder endEncoding];
      if (sigma > 0.25f) {
        MPSImageGaussianBlur *blur = [[MPSImageGaussianBlur alloc] initWithDevice:r->device sigma:sigma];
        blur.edgeMode = MPSImageEdgeModeClamp;
        [blur encodeToCommandBuffer:commands sourceTexture:r->canvas destinationTexture:r->blurred];
        output = r->blurred;
      }
      if (!r->device.hasUnifiedMemory) {
        id<MTLBlitCommandEncoder> blit = [commands blitCommandEncoder];
        [blit synchronizeResource:output];
        [blit endEncoding];
      }
      [commands commit];
      [commands waitUntilCompleted];
      size_t w = output.width, h = output.height;
      if (commands.status != MTLCommandBufferStatusCompleted || capacity != w*h*4) return 0;
      r->prepared = r->atlas.count;
      [output getBytes:pixels bytesPerRow:4*w fromRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0];
      return 1;
    } @catch(NSException *ex) { return 0; }
  }
}

// Flatten a premultiplied readback for display only. Measure the visible
// artwork before adding the monitor background, excluding faint blur tails.
void mesh_monitor(uint8_t *pixels, uint32_t w, uint32_t h, uint32_t backdrop, uint32_t *bounds) {
  uint32_t l = w, t = h, r = 0, b = 0;
  const uint32_t tile = MAX(8, MIN(w, h) / 32);
  const uint8_t dark[] = {14, 10, 8};
  for (uint32_t y = 0; y < h; ++y) {
    uint8_t *p = pixels + (size_t)y*w*4;
    const uint32_t row = y / tile;
    for (uint32_t x = 0; x < w; ++x, p += 4) {
      uint8_t a = p[3];
      if (a >= 8) {
        l = MIN(x, l);
        t = MIN(y, t);
        r = MAX(x + 1, r);
        b = y + 1;
      }
      if (backdrop == 3) {
        p[0] = p[1] = p[2] = a;
      } else if (a < 255) {
        uint8_t neutral = backdrop == 2 ? (((row ^ (x / tile)) & 1) ? 174 : 126) : 215;
        for (int i = 0; i < 3; ++i) {
          int shade = backdrop == 0 ? dark[i] : neutral;
          int value = p[i] + (shade * (255 - a) + 127) / 255;
          p[i] = MIN(255, value);
        }
      }
      p[3] = 255;
    }
  }
  bounds[0] = r ? l : 0;
  bounds[1] = b ? t : 0;
  bounds[2] = r;
  bounds[3] = b;
}

// Tint a flattened monitor frame only. The oblique bands distinguish
// overlap from exposed artwork even when both colors look alike.
void mesh_highlight(uint8_t *picture, const uint8_t *matte, uint32_t w, uint32_t h, uint64_t *areas) {
  uint64_t total = 0, exposed = 0;
  for (size_t i = 0; i < (size_t)w*h; ++i) {
    total += matte[i*4 + 3];
    exposed += matte[i*4 + 2];
  }
  areas[0] = total;
  areas[1] = MIN(total, exposed);
  if (!total || !picture) return;
  const unsigned period = MAX(6, MIN(w, h) / 64);
  const int teal[] = {206, 236, 46}, gold[] = {81, 181, 255};
  for (uint32_t y = 0; y < h; ++y) {
    for (uint32_t x = 0; x < w; ++x, picture += 4, matte += 4) {
      int a = matte[3];
      if (!a) {
        for (int c = 0; c < 3; ++c) picture[c] = picture[c] * 5 / 8;
        continue;
      }
      // Give faint ink enough contrast to locate it. Measurements above
      // use the original coverage, including antialiasing and opacity.
      int open = MIN(a, matte[2]);
      int strength = 72 + a / 2;
      int ink = (strength * open) / a;
      int stripe = ((x+y) % period) < period / 3 ? 210 : 60;
      int shade = (stripe * (a-open)) / a;
      for (int c = 0; c < 3; ++c) {
        int value = (255-ink-shade)*picture[c] + ink*teal[c] + shade*gold[c];
        picture[c] = (value + 127) / 255;
      }
    }
  }
}

// Read a short constant-rate, upright reference once. All seeks then use the
// same integer clock as the geometry. Never index by a rounded millisecond.
int mesh_reference(const char *filename, uint32_t fps, uint32_t frames, uint32_t w,
                   uint32_t h, uint8_t *dest, size_t capacity) {
  @autoreleasepool {
    @try {
      if (capacity != (size_t)frames*w*h*4) return 0;
      NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:filename]];
      AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
      AVAssetTrack *track = [asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
      if (!track) return 0;
      if (!CGAffineTransformIsIdentity(track.preferredTransform)) return -1;
      AVAssetReader *reader = [AVAssetReader assetReaderWithAsset:asset error:nil];
      // A leading empty edit can make AVAssetReader synthesize a black
      // sample at zero. Index the real samples from the first media edit.
      // Internal gaps are never valid in a frame-for-frame comparison.
      BOOL started = NO;
      for (AVAssetTrackSegment *segment in track.segments) {
        CMTimeRange range = segment.timeMapping.target;
        if (segment.isEmpty) {
          if (started && CMTimeCompare(range.duration, kCMTimeZero) > 0) return -2;
          continue;
        }
        if (!started && CMTIME_IS_NUMERIC(range.start) && CMTimeCompare(range.start, kCMTimeZero) > 0) {
          reader.timeRange = CMTimeRangeMake(range.start, kCMTimePositiveInfinity);
        }
        started = YES;
      }
      NSDictionary *opts = @{(id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA)};
      AVAssetReaderTrackOutput *output = [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:track outputSettings:opts];
      output.alwaysCopiesSampleData = NO;
      if (![reader canAddOutput:output]) return 0;
      [reader addOutput:output];
      if (![reader startReading]) return 0;
      CMTime first = kCMTimeInvalid;
      size_t n=0;
      for (;;) {
        @autoreleasepool {
          CMSampleBufferRef sample = [output copyNextSampleBuffer];
          if (!sample) break;
          CVPixelBufferRef pixel = CMSampleBufferGetImageBuffer(sample);
          CMTime ts = CMSampleBufferGetPresentationTimeStamp(sample);
          if (!n) first=ts;
          double elapsed=CMTimeGetSeconds(CMTimeSubtract(ts,first))*fps;
          int result = 1;
          if (!pixel || CVPixelBufferGetPixelFormatType(pixel)!=kCVPixelFormatType_32BGRA) result = 0;
          else if (n>=frames) result = -3;
          else if (CVPixelBufferGetWidth(pixel)!=w || CVPixelBufferGetHeight(pixel)!=h) result = -4;
          else if (!isfinite(elapsed) || fabs(elapsed-n)>.15) result = -2;
          else if (CVPixelBufferLockBaseAddress(pixel,kCVPixelBufferLock_ReadOnly)!=kCVReturnSuccess) result = 0;
          if (result!=1) {
            CFRelease(sample);
            return result;
          }
          const uint8_t *ptr = CVPixelBufferGetBaseAddress(pixel);
          size_t stride = CVPixelBufferGetBytesPerRow(pixel);
          if (ptr && stride>=4*w) {
            for (size_t y=0;y<h;y++) memcpy(dest+(n*h+y)*w*4,ptr+y*stride,w*4);
          }
          CVPixelBufferUnlockBaseAddress(pixel,kCVPixelBufferLock_ReadOnly);
          CFRelease(sample);
          if (!ptr || stride<4*w) return 0;
          n++;
        }
      }
      if (reader.status!=AVAssetReaderStatusCompleted) return 0;
      return n==frames ? 1 : -3;
    } @catch(NSException *ex) { return 0; }
  }
}
