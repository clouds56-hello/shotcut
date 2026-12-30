#include "codec.h"

namespace review {
namespace {
struct Track {
  Codec codec;
  AVStream *stream = nullptr;
  Frame frame;
  Packet packet;

  void publish(AVFormatContext *format) {
    stream = avformat_new_stream(format, nullptr);
    require(stream, "Cannot allocate movie track");
    stream->time_base = codec.value->time_base;
    check(avcodec_parameters_from_context(stream->codecpar, codec.value), "Invalid encoder parameters");
  }
};

struct Writer final : Handle {
  AVFormatContext *format = nullptr;
  Track video, audio;
  Scaler scaler;
  Packet last_video;
  int64_t samples = 0;
  int buffered = 0;
  ~Writer() {
    if (format) {
      if (format->pb) avio_closep(&format->pb);
      avformat_free_context(format);
    }
  }

  bool start_video(const char *name, int width, int height, Time step, int scale, bool intra) {
    const AVCodec *encoder = avcodec_find_encoder_by_name(name);
    if (!encoder) return false;
    avcodec_free_context(&video.codec.value);
    auto *c = video.codec.value = avcodec_alloc_context3(encoder);
    require(c, "Cannot allocate H.264 encoder");
    c->width = width;
    c->height = height;
    c->pix_fmt = AV_PIX_FMT_YUV420P;
    c->color_primaries = AVCOL_PRI_BT709;
    c->colorspace = AVCOL_SPC_BT709;
    c->color_trc = AVCOL_TRC_BT709;
    c->color_range = AVCOL_RANGE_MPEG;
    c->time_base = {1, scale};
    c->framerate = {step.scale, static_cast<int>(step.ticks)};
    c->max_b_frames = 0;
    c->gop_size = intra ? 1 : 60;
    c->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    c->bit_rate = static_cast<int64_t>(std::max(500000., width * double(height) *
                    av_q2d(c->framerate) * (intra ? 0.95 : 0.19)));
    if (std::strcmp(name, "libx264") == 0) {
      c->thread_count = 4;
      av_opt_set(c->priv_data, "preset", "veryfast", 0);
      av_opt_set(c->priv_data, "crf", intra ? "15" : "16", 0);
    }
    return avcodec_open2(c, encoder, nullptr) >= 0;
  }

  void open(const char *path, int w, int h, Time step, int movie_scale,
            int scale, bool sound, bool hardware, bool intra) {
    quiet_codecs();
    check(avformat_alloc_output_context2(&format, nullptr, "mp4", path), "Cannot create MP4");
    bool ready = hardware
        ? start_video("h264_nvenc", w, h, step, scale, intra) ||
          start_video("h264_qsv", w, h, step, scale, intra) ||
          start_video("h264_amf", w, h, step, scale, intra)
        : start_video("libx264", w, h, step, scale, intra);
    require(ready, hardware ? "No available hardware H.264 encoder" : "FFmpeg needs libx264");
    video.publish(format);
    video.stream->avg_frame_rate = video.codec.value->framerate;
    auto *frame = video.frame.value;
    frame->format = AV_PIX_FMT_YUV420P;
    frame->width = w;
    frame->height = h;
    check(av_frame_get_buffer(frame, 32), "Cannot allocate video output");
    scaler.value = sws_getContext(w, h, AV_PIX_FMT_BGRA, w, h, AV_PIX_FMT_YUV420P,
                                  SWS_BILINEAR | SWS_ACCURATE_RND, nullptr, nullptr, nullptr);
    require(scaler.value, "Cannot convert movie to YUV");
    const int *matrix = sws_getCoefficients(SWS_CS_ITU709);
    check(sws_setColorspaceDetails(scaler.value, matrix, 1, matrix, 0, 0, 65536, 65536),
          "Cannot set BT.709 output");
    if (sound) {
      auto *encoder = avcodec_find_encoder_by_name("aac");
      require(encoder, "No AAC encoder");
      auto *c = audio.codec.value = avcodec_alloc_context3(encoder);
      require(c, "Cannot allocate AAC encoder");
      c->sample_fmt = AV_SAMPLE_FMT_FLTP;
      c->sample_rate = 48000;
      c->time_base = {1, 48000};
      c->bit_rate = 192000;
      c->ch_layout = AV_CHANNEL_LAYOUT_STEREO;
      c->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
      check(avcodec_open2(c, encoder, nullptr), "Cannot start AAC encoder");
      require(c->frame_size > 0, "Invalid AAC block size");
      audio.publish(format);
      auto *a = audio.frame.value;
      a->format = c->sample_fmt;
      a->sample_rate = c->sample_rate;
      a->ch_layout = c->ch_layout;
      a->nb_samples = c->frame_size;
      check(av_frame_get_buffer(a, 0), "Cannot allocate audio output");
    }
    check(avio_open(&format->pb, path, AVIO_FLAG_WRITE), "Cannot open movie file");
    check(av_opt_set_int(format->priv_data, "movie_timescale", movie_scale, 0), "Invalid movie clock");
    check(av_opt_set_int(format->priv_data, "video_track_timescale", scale, 0), "Invalid sample clock");
    check(avformat_write_header(format, nullptr), "Cannot write movie header");
  }

  // Delay exactly one video packet to trim a partial last frame. Each
  // packet duration is measured on the same clock as its presentation.
  void write_video(int64_t until) {
    auto *packet = last_video.value;
    if (!packet->size) return;
    require(until > packet->pts, "Non-increasing movie samples");
    packet->duration = until - packet->pts;
    check(av_interleaved_write_frame(format, packet), "Cannot write picture");
  }

  void encode(Track &track, AVFrame *frame) {
    auto *codec = track.codec.value;
    check(avcodec_send_frame(codec, frame), "Cannot submit movie frame");
    auto *packet = track.packet.value;
    for (;;) {
      int result = avcodec_receive_packet(codec, packet);
      if (result == AVERROR(EAGAIN) || result == AVERROR_EOF) return;
      check(result, "Cannot encode movie");
      av_packet_rescale_ts(packet, codec->time_base, track.stream->time_base);
      packet->stream_index = track.stream->index;
      if (&track == &video) {
        write_video(packet->pts);
        av_packet_move_ref(last_video.value, packet);
      } else {
        check(av_interleaved_write_frame(format, packet), "Cannot write soundtrack");
      }
    }
  }

  void picture(const uint8_t *bgra, Time at) {
    auto *f = video.frame.value;
    check(av_frame_make_writable(f), "Movie frame is unavailable");
    const uint8_t *planes[4] = {bgra};
    const int strides[4] = {f->width * 4};
    require(sws_scale(scaler.value, planes, strides, 0, f->height, f->data, f->linesize) == f->height,
            "Movie conversion failed");
    f->pts = units(at, video.codec.value->time_base);
    encode(video, f);
  }

  void write_audio() {
    if (!buffered) return;
    auto *f = audio.frame.value;
    f->pts = samples - buffered;
    f->nb_samples = buffered;
    encode(audio, f);
    buffered = 0;
  }

  void append(const float *pcm, int count, int64_t start) {
    require(audio.stream && samples == start, "Non-contiguous movie audio");
    auto *f = audio.frame.value;
    const int block = audio.codec.value->frame_size;
    while (count) {
      if (!buffered) check(av_frame_make_writable(f), "Audio output is unavailable");
      int n = std::min(count, block - buffered);
      for (int channel = 0; channel < 2; ++channel) {
        auto *out = reinterpret_cast<float *>(f->data[channel]) + buffered;
        for (int i = 0; i < n; ++i) out[i] = pcm[2 * i + channel];
      }
      count -= n;
      pcm += n * 2;
      buffered += n;
      samples += n;
      if (buffered == block) write_audio();
    }
  }

  void finish(Time end) {
    encode(video, nullptr);
    write_video(units(end, video.stream->time_base));
    if (audio.stream) {
      write_audio();
      encode(audio, nullptr);
    }
    check(av_write_trailer(format), "Cannot finalize MP4");
    check(avio_closep(&format->pb), "Cannot close MP4");
  }
};
} // namespace

extern "C" void *rv_writer_open(const char *path, uint32_t width, uint32_t height, Time step,
                                 int32_t movie_scale, int32_t video_scale, int sound, int hardware,
                                 int intra, char *message) {
  return guarded<void *>(message, nullptr, [&] {
    auto writer = std::make_unique<Writer>();
    writer->open(path, width, height, step, movie_scale, video_scale, sound != 0, hardware != 0, intra != 0);
    return writer.release();
  });
}

extern "C" int rv_writer_next(Writer *, int video, int audio, int prefer_audio, char *) {
  return audio && (prefer_audio || !video) ? 2 : 1;
}

extern "C" int rv_write_frame(Writer *writer, const uint8_t *bgra, Time at, char *message) {
  return guarded(message, 0, [&] { writer->picture(bgra, at); return 1; });
}

extern "C" int rv_write_audio(Writer *writer, const float *pcm, uint32_t count, int64_t start,
                               char *message) {
  return guarded(message, 0, [&] { writer->append(pcm, count, start); return 1; });
}

extern "C" int rv_writer_finish(Writer *writer, Time end, char *message) {
  return guarded(message, 0, [&] { writer->finish(end); return 1; });
}
} // namespace review
