#include "codec.h"
#include <windows.h>
#include <array>

namespace review {
namespace {
struct Info {
  Time duration;
  uint32_t width, height, audio, video;
  double transform[4];
  uint32_t matrix, pixel_format, proxy_eligible;
};

struct Planes {
  uint32_t width, height, format;
  const uint8_t *data;
  size_t bytes;
};

struct Sample final : Handle {
  uint32_t width, height, format;
  AVBufferRef *buffer = nullptr;
  size_t bytes = 0;
  ~Sample() { av_buffer_unref(&buffer); }
};

// The only permitted input is the already resolved Windows file. Supplying
// AVIO directly enables long UNC names, forbids nested playlist opens and
// lets an editor reconnect a source while an older reader is winding down.
struct Input {
  HANDLE file = INVALID_HANDLE_VALUE;
  AVIOContext *io = nullptr;
  AVFormatContext *format = nullptr;
  ~Input() {
    avformat_close_input(&format);
    if (io) {
      av_freep(&io->buffer);
      avio_context_free(&io);
    }
    if (file != INVALID_HANDLE_VALUE) CloseHandle(file);
  }
  static int read(void *opaque, uint8_t *data, int size) {
    DWORD n = 0;
    if (!ReadFile(static_cast<Input *>(opaque)->file, data, size, &n, nullptr))
      return AVERROR(EIO);
    return n ? static_cast<int>(n) : AVERROR_EOF;
  }
  static int64_t seek(void *opaque, int64_t offset, int flags) {
    HANDLE file = static_cast<Input *>(opaque)->file;
    LARGE_INTEGER pos{}, out{};
    pos.QuadPart = offset;
    if (flags & AVSEEK_SIZE) return GetFileSizeEx(file, &out) ? out.QuadPart : AVERROR(EIO);
    int origin = flags & ~AVSEEK_FORCE;
    if (origin < SEEK_SET || origin > SEEK_END) return AVERROR(EINVAL);
    return SetFilePointerEx(file, pos, &out, origin) ? out.QuadPart : AVERROR(EIO);
  }
  void open(const char *path) {
    quiet_codecs();
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, nullptr, 0);
    require(n > 0, "Invalid Unicode media path");
    std::vector<wchar_t> wide(n);
    require(MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, wide.data(), n) != 0,
            "Invalid Unicode media path");
    file = CreateFileW(wide.data(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                       nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    require(file != INVALID_HANDLE_VALUE && GetFileType(file) == FILE_TYPE_DISK, "Cannot read media file");
    constexpr int size = 256 * 1024;
    auto *data = static_cast<uint8_t *>(av_malloc(size));
    require(data, "Cannot allocate media input");
    io = avio_alloc_context(data, size, 0, this, read, nullptr, seek);
    if (!io) av_free(data);
    require(io, "Cannot open media stream");
    format = avformat_alloc_context();
    require(format, "Cannot allocate demuxer");
    format->pb = io;
    format->flags |= AVFMT_FLAG_CUSTOM_IO;
    format->io_open = [](AVFormatContext *, AVIOContext **, const char *, int, AVDictionary **) {
      return AVERROR(EACCES);
    };
    check(avformat_open_input(&format, nullptr, nullptr, nullptr), "Cannot identify recording");
    check(avformat_find_stream_info(format, nullptr), "Cannot read recording tracks");
  }
};

struct Decoder {
  Input input;
  Codec codec;
  Packet packet;
  Frame frame;
  AVStream *stream = nullptr;
  bool draining = false;
  int64_t start = 0;

  void select(AVStream *track) {
    require(track, "Missing recording track");
    if (stream == track) return;
    avcodec_free_context(&codec.value);
    const AVCodec *decoder = avcodec_find_decoder(track->codecpar->codec_id);
    require(decoder, "No decoder for this track");
    codec.value = avcodec_alloc_context3(decoder);
    require(codec.value, "Cannot allocate decoder");
    check(avcodec_parameters_to_context(codec.value, track->codecpar), "Invalid track parameters");
    codec.value->pkt_timebase = track->time_base;
    codec.value->thread_count = track->codecpar->codec_type == AVMEDIA_TYPE_VIDEO ? 3 : 1;
    check(avcodec_open2(codec.value, decoder, nullptr), "Cannot start decoder");
    stream = track;
    start = input.format->start_time == AV_NOPTS_VALUE ? 0 :
      av_rescale_q(input.format->start_time, {1, AV_TIME_BASE}, track->time_base);
  }

  void seek(int64_t tick) {
    check(av_seek_frame(input.format, stream->index, start + tick, AVSEEK_FLAG_BACKWARD),
          "Cannot seek recording");
    avcodec_flush_buffers(codec.value);
    av_frame_unref(frame.value);
    draining = false;
  }

  bool next() {
    for (;;) {
      int status = avcodec_receive_frame(codec.value, frame.value);
      if (status == 0) {
        require(frame.value->best_effort_timestamp != AV_NOPTS_VALUE, "Missing sample timestamp");
        return true;
      }
      if (status == AVERROR_EOF) return false;
      if (status != AVERROR(EAGAIN) || draining) check(status, "Cannot decode recording");
      do {
        av_packet_unref(packet.value);
        status = av_read_frame(input.format, packet.value);
      } while (status >= 0 && packet.value->stream_index != stream->index);
      if (status == AVERROR_EOF) {
        draining = true;
        check(avcodec_send_packet(codec.value, nullptr), "Cannot drain recording");
      } else {
        check(status, "Cannot read recording");
        status = avcodec_send_packet(codec.value, packet.value);
        av_packet_unref(packet.value);
        check(status, "Invalid recording packet");
      }
    }
  }

  int64_t pts() const { return frame.value->best_effort_timestamp - start; }
};

struct Source final : Handle {
  std::string path;
  Decoder decoder;
  std::unique_ptr<Decoder> soundtrack;
  AVStream *video = nullptr, *audio = nullptr;
  Scaler scaler;
  AVBufferPool *pool = nullptr;
  size_t capacity = 0;
  ~Source() { av_buffer_pool_uninit(&pool); }
  unsigned eye = 0;
  uint32_t pixel_format = 0;
  int64_t requested = 0;
  bool pending = false, ended = false;
  struct Point { int64_t at = -1, previous = -1, next = -1; };
  // Retain timestamps for the observer's rolling window and lookahead.
  std::array<Point, 64> times{};

  void open(const char *name, unsigned which) {
    path = name;
    eye = which;
    decoder.input.open(name);
    AVFormatContext *fmt = decoder.input.format;
    unsigned index = 0;
    for (unsigned i = 0; i < fmt->nb_streams; ++i) {
      auto *s = fmt->streams[i];
      if (s->codecpar->codec_type == AVMEDIA_TYPE_VIDEO &&
          !(s->disposition & AV_DISPOSITION_ATTACHED_PIC) && index++ == which) video = s;
      if (s->codecpar->codec_type == AVMEDIA_TYPE_AUDIO && !audio) audio = s;
    }
    require(video || audio, "No supported video or audio tracks");
    if (which) require(index == 2 && video, "Expected two OSV video tracks");
  }

  void describe(Info &info, bool panorama) const {
    info.audio = audio != nullptr;
    info.video = video != nullptr;
    AVFormatContext *fmt = decoder.input.format;
    AVStream *track = video ? video : audio;
    if (track->duration > 0 && (panorama || !video || !audio || fmt->duration == AV_NOPTS_VALUE ||
        std::abs(av_rescale_q(track->duration, track->time_base, {1, AV_TIME_BASE}) - fmt->duration) <= 22)) {
      info.duration = time_of(track->duration, track->time_base);
    } else {
      require(fmt->duration > 0, "Cannot determine recording duration");
      info.duration = {fmt->duration, AV_TIME_BASE};
    }
    if (!video) return;
    auto *p = video->codecpar;
    require(p->width > 0 && p->height > 0 && p->width <= 16384 && p->height <= 16384,
            "Unsupported video dimensions");
    info.width = p->width;
    info.height = p->height;
    info.transform[0] = info.transform[3] = 1;
    auto *side = av_packet_side_data_get(p->coded_side_data, p->nb_coded_side_data,
                                         AV_PKT_DATA_DISPLAYMATRIX);
    if (side && side->size >= 9 * sizeof(int32_t)) {
      int32_t m[9];
      std::memcpy(m, side->data, sizeof m);
      const int indices[4] = {0, 1, 3, 4};
      for (int i = 0; i < 4; ++i) info.transform[i] = m[indices[i]] / 65536.0;
      if (std::abs(info.transform[1]) > 0.5) std::swap(info.width, info.height);
    }
    if (panorama) {
      require(p->codec_id == AV_CODEC_ID_HEVC && info.width == info.height &&
              video->start_time == 0 && info.transform[0] == 1 && info.transform[3] == 1,
              "Expected a square HEVC lens starting at zero");
      return;
    }
    if ((p->codec_id != AV_CODEC_ID_H264 && p->codec_id != AV_CODEC_ID_HEVC) ||
        (p->format != AV_PIX_FMT_YUV420P && p->format != AV_PIX_FMT_YUVJ420P) ||
        (p->width & 1) || (p->height & 1) ||
        (p->field_order != AV_FIELD_UNKNOWN && p->field_order != AV_FIELD_PROGRESSIVE) ||
        (p->color_trc != AVCOL_TRC_UNSPECIFIED && p->color_trc != AVCOL_TRC_BT709 &&
         p->color_trc != AVCOL_TRC_IEC61966_2_1) ||
        (p->color_primaries != AVCOL_PRI_UNSPECIFIED && p->color_primaries != AVCOL_PRI_BT709 &&
         p->color_primaries != AVCOL_PRI_SMPTE170M && p->color_primaries != AVCOL_PRI_BT470BG) ||
        (p->chroma_location != AVCHROMA_LOC_UNSPECIFIED && p->chroma_location != AVCHROMA_LOC_LEFT &&
         p->chroma_location != AVCHROMA_LOC_CENTER)) return;
    switch (p->color_space) {
      case AVCOL_SPC_BT709: info.matrix = 709; break;
      case AVCOL_SPC_BT470BG:
      case AVCOL_SPC_SMPTE170M: info.matrix = 601; break;
      case AVCOL_SPC_UNSPECIFIED: info.proxy_eligible = 1; return;
      default: return;
    }
    info.pixel_format = p->color_range == AVCOL_RANGE_JPEG ? 1 : 2;
    info.proxy_eligible = 1;
  }

  void seek(Time at, uint32_t format) {
    decoder.select(video);
    requested = units(at, video->time_base);
    // Include a preceding sample for the step-back control on a cut.
    decoder.seek(std::max<int64_t>(0, requested - 1));
    pixel_format = format;
    pending = ended = false;
    times = {};
  }

  bool advance() {
    if (pending) return true;
    if (ended) return false;
    while (decoder.next()) {
      if (decoder.pts() < 0) continue;
      pending = true;
      return true;
    }
    ended = true;
    return false;
  }

  void convert(AVFrame *f, Sample &sample) {
    int width = f->width, height = f->height;
    require(width > 0 && height > 0 && width == video->codecpar->width &&
            height == video->codecpar->height, "Recording changed dimensions");
    sample.width = width;
    sample.height = height;
    sample.format = pixel_format;
    auto src = static_cast<AVPixelFormat>(f->format);
    require(!pixel_format || ((src == AV_PIX_FMT_YUV420P || src == AV_PIX_FMT_YUVJ420P)
            && !(width & 1) && !(height & 1)), "Expected a planar video sample");
    const size_t count = static_cast<size_t>(width) * height;
    // Only the current sample and its lookahead can be held. Reuse their
    // aligned buffers without clearing an entire 4K picture before filling it.
    sample.bytes = pixel_format ? count * 3 / 2 : count * 4;
    if (!pool || capacity != sample.bytes) {
      av_buffer_pool_uninit(&pool);
      capacity = sample.bytes;
      pool = av_buffer_pool_init(capacity + AV_INPUT_BUFFER_PADDING_SIZE, nullptr);
      require(pool, "Cannot prepare recording buffers");
    }
    sample.buffer = av_buffer_pool_get(pool);
    require(sample.buffer, "Cannot allocate recording buffer");
    if (pixel_format) {
      // Preserve the original code values, including full-range luma.
      auto *y = sample.buffer->data;
      for (int j = 0; j < height; ++j)
        std::memcpy(y + j * width, f->data[0] + j * f->linesize[0], width);
      auto *uv = y + count;
      for (int j = 0; j < height / 2; ++j) {
        auto *u = f->data[1] + j * f->linesize[1];
        auto *v = f->data[2] + j * f->linesize[2];
        for (int i = 0; i < width / 2; ++i) {
          *uv++ = u[i];
          *uv++ = v[i];
        }
      }
      return;
    }
    if ((src == AV_PIX_FMT_YUV420P || src == AV_PIX_FMT_YUVJ420P) &&
        (f->colorspace == AVCOL_SPC_BT709 || f->colorspace == AVCOL_SPC_SMPTE170M ||
         f->colorspace == AVCOL_SPC_BT470BG)) {
      // The RGB fallback and GPU sampler both place chroma at the even
      // luma centers. swscale's default chroma phase differs for 4:2:0.
      const bool full = f->color_range == AVCOL_RANGE_JPEG;
      const bool hd = f->colorspace == AVCOL_SPC_BT709;
      const float kr = hd ? .2126f : .299f, kb = hd ? .0722f : .114f;
      auto pack = [](float x) { return static_cast<uint8_t>(std::clamp(x * 255 + .5f, 0.f, 255.f)); };
      auto *out = sample.buffer->data;
      for (int j = 0; j < height; ++j) {
        for (int i = 0; i < width; ++i) {
          auto chroma = [&](int c) {
            const int x = i / 2, x2 = std::min((i + 1) / 2, (width - 1) / 2);
            auto *a = f->data[c] + (j / 2) * f->linesize[c];
            auto *b = f->data[c] + std::min((j + 1) / 2, (height - 1) / 2) * f->linesize[c];
            return ((a[x] + a[x2] + b[x] + b[x2]) * .25f - 128.f) / (full ? 255.f : 224.f);
          };
          float y = (f->data[0][j * f->linesize[0] + i] - (full ? 0.f : 16.f)) / (full ? 255.f : 219.f);
          float r = y + 2 * (1 - kr) * chroma(2), b = y + 2 * (1 - kb) * chroma(1);
          *out++ = pack(b);
          *out++ = pack((y - kr * r - kb * b) / (1 - kr - kb));
          *out++ = pack(r);
          *out++ = 255;
        }
      }
      return;
    }
    const int full = f->color_range == AVCOL_RANGE_JPEG;
    const int matrix = f->colorspace == AVCOL_SPC_BT709 ? SWS_CS_ITU709 : SWS_CS_DEFAULT;
    if (!scaler.value || matrix != last_matrix || src != last_format || full != last_range) {
      sws_freeContext(scaler.value);
      auto *s = scaler.value = sws_alloc_context();
      require(s, "Cannot convert recording format");
      s->src_w = s->dst_w = width;
      s->src_h = s->dst_h = height;
      s->src_format = src;
      s->dst_format = AV_PIX_FMT_BGRA;
      s->threads = count >= 1920 * 1080 ? 4 : 1;
      s->flags = SWS_BILINEAR | SWS_ACCURATE_RND;
      s->src_range = full;
      s->dst_range = 1;
      check(sws_init_context(s, nullptr, nullptr), "Cannot convert recording format");
      const int *coeff = sws_getCoefficients(matrix);
      check(sws_setColorspaceDetails(s, coeff, full, coeff, 1, 0, 65536, 65536),
            "Invalid recording color description");
      last_matrix = matrix;
      last_format = src;
      last_range = full;
    }
    // Give swscale the whole frame so its slice workers can convert the
    // image concurrently. The destination already owns the exact stride
    // expected by the upload path, including for odd-sized recordings.
    Frame output;
    auto *dst = output.value;
    dst->width = width;
    dst->height = height;
    dst->format = AV_PIX_FMT_BGRA;
    dst->color_range = AVCOL_RANGE_JPEG;
    dst->buf[0] = av_buffer_ref(sample.buffer);
    require(dst->buf[0], "Cannot retain recording buffer");
    dst->data[0] = sample.buffer->data;
    dst->linesize[0] = width * 4;
    check(sws_scale_frame(scaler.value, dst, f), "Cannot convert decoded video");
    require(dst->data[0] == sample.buffer->data && dst->linesize[0] == width * 4,
            "Converter replaced the recording buffer");
  }

  int last_matrix = -1, last_format = -1, last_range = -1;

  int next(Time through, Time &pts, Sample &sample) {
    Frame selected;
    const bool seeking = requested >= 0;
    const auto target = seeking ? requested : units(through, video->time_base);
    int64_t at = -1;
    int decoded = 0;
    // Decode through preroll and late playback slots in presentation
    // order. Keep their actual neighbors but pack only the chosen picture.
    while (advance()) {
      auto next = decoder.pts();
      if (at >= 0 && next > target) break;
      at = next;
      ++decoded;
      std::move_backward(times.begin(), times.end() - 1, times.end());
      times[1].next = at;
      times[0] = {at, times[1].at, -1};
      av_frame_unref(selected.value);
      av_frame_move_ref(selected.value, decoder.frame.value);
      pending = false;
      if (at >= target) break;
    }
    if (at < 0) return 0;
    requested = -1;
    if (pending) times[0].next = decoder.pts();
    pts = time_of(at, video->time_base);
    convert(selected.value, sample);
    return seeking ? 1 : decoded;
  }
};
} // namespace

extern "C" void *rv_source_open(const char *path, uint32_t panorama, Info *info,
                                 void **front, char *message) {
  return guarded<void *>(message, nullptr, [&] {
    auto source = std::make_unique<Source>();
    source->open(path, 0);
    source->describe(*info, panorama != 0);
    if (panorama) {
      auto other = std::make_unique<Source>();
      Info lens{};
      other->open(path, 1);
      other->describe(lens, true);
      require(info->video && lens.width == info->width &&
              av_compare_ts(lens.duration.ticks, {1, lens.duration.scale},
                            info->duration.ticks, {1, info->duration.scale}) == 0,
              "OSV lens tracks disagree");
      *front = other.release();
    }
    return source.release();
  });
}

extern "C" void *rv_source_cursor(Source *source) {
  return guarded<void *>(nullptr, nullptr, [&] {
    auto other = std::make_unique<Source>();
    other->open(source->path.c_str(), source->eye);
    return other.release();
  });
}

extern "C" int rv_seek(Source *source, Time at, uint32_t format, char *message) {
  return guarded(message, 0, [&] { source->seek(at, format); return 1; });
}

extern "C" int rv_next(Source *source, Time through, Time *pts, void **out, char *message) {
  return guarded(message, -1, [&] {
    auto sample = std::make_unique<Sample>();
    int decoded = source->next(through, *pts, *sample);
    if (!decoded) return 0;
    *out = sample.release();
    return decoded;
  });
}

extern "C" void rv_planes(const Sample *sample, Planes *out) {
  *out = {sample->width, sample->height, sample->format, sample->buffer->data, sample->bytes};
}

extern "C" int rv_read_audio(Source *source, int64_t start, uint32_t count, float *dest, char *message) {
  return guarded(message, 0, [&] {
    if (!source->audio) return 1;
    // Audio seeks must not disturb an independently held video cursor.
    if (source->video && !source->soundtrack) {
      auto audio = std::make_unique<Decoder>();
      audio->input.open(source->path.c_str());
      source->soundtrack = std::move(audio);
    }
    Decoder &reader = source->soundtrack ? *source->soundtrack : source->decoder;
    auto index = static_cast<unsigned>(source->audio->index);
    require(index < reader.input.format->nb_streams, "Recording track changed");
    auto *stream = reader.input.format->streams[index];
    require(stream->codecpar->codec_type == AVMEDIA_TYPE_AUDIO, "Recording audio changed");
    reader.select(stream);
    constexpr AVRational clock{1, 48000};
    int64_t begin = std::max<int64_t>(0, start - 4800);
    reader.seek(av_rescale_q(begin, clock, stream->time_base));
    struct Resampler {
      SwrContext *s = nullptr;
      ~Resampler() { swr_free(&s); }
    } conversion;
    auto *codec = reader.codec.value;
    AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
    check(swr_alloc_set_opts2(&conversion.s, &stereo, AV_SAMPLE_FMT_FLT, 48000, &codec->ch_layout,
                              codec->sample_fmt, codec->sample_rate, 0, nullptr), "Cannot prepare stereo mix");
    check(swr_init(conversion.s), "Cannot start audio converter");
    std::vector<float> block;
    int64_t next = -1, end = start + count;
    while (next < end) {
      bool more = reader.next();
      auto *frame = reader.frame.value;
      int n = more ? frame->nb_samples : 0;
      if (more) {
        require(frame->sample_rate == codec->sample_rate && frame->format == codec->sample_fmt &&
                frame->ch_layout.nb_channels == codec->ch_layout.nb_channels, "Recording audio format changed");
        int64_t pos = av_rescale_q(reader.pts(), stream->time_base, clock);
        pos -= swr_get_delay(conversion.s, 48000);
        if (next < 0 || std::abs(pos - next) > 1) next = pos;
        if (next >= end) break;
      }
      int capacity = swr_get_out_samples(conversion.s, n);
      require(capacity >= 0 && capacity <= 480000, "Audio block exceeds mixing limit");
      block.resize(2 * capacity);
      auto *output = reinterpret_cast<uint8_t *>(block.data());
      int written = swr_convert(conversion.s, &output, capacity, more ? frame->extended_data : nullptr, n);
      check(written, "Cannot convert recording audio");
      auto lo = std::max(next, start), hi = std::min(next + written, end);
      if (lo < hi)
        std::copy_n(block.data() + 2 * (lo - next), 2 * (hi - lo), dest + 2 * (lo - start));
      next += written;
      if (!more || next >= end) break;
    }
    return 1;
  });
}

extern "C" int rv_neighbors(Source *source, Time at, Time *prior, Time *next, Time *step) {
  return guarded(nullptr, 0, [&] {
    auto *track = source->video;
    auto tick = units(at, track->time_base);
    for (auto &t : source->times) {
      if (t.at != tick) continue;
      if (t.previous >= 0) *prior = time_of(t.previous, track->time_base);
      if (t.next < 0 && &t == &source->times[0] && source->advance())
        t.next = source->decoder.pts();
      if (t.next >= 0) *next = time_of(t.next, track->time_base);
      auto rate = track->r_frame_rate;
      if (rate.num > 0 && rate.den > 0) *step = {rate.den, rate.num};
      return 1;
    }
    return 0;
  });
}
} // namespace review
