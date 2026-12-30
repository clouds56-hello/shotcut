#pragma once
#include "bridge.h"
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/opt.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
}

namespace review {
inline void quiet_codecs() {
  static const bool configured = [] { av_log_set_level(AV_LOG_ERROR); return true; }();
  (void)configured;
}
inline void check(int status, const char *why) {
  if (status >= 0) return;
  char detail[AV_ERROR_MAX_STRING_SIZE]{};
  av_strerror(status, detail, sizeof detail);
  throw std::runtime_error(std::string(why) + " (" + detail + ")");
}

inline int64_t units(Time t, AVRational base) {
  return av_rescale_q_rnd(t.ticks, {1, t.scale}, base, AV_ROUND_DOWN);
}

inline Time time_of(int64_t ticks, AVRational base) {
  require(base.num > 0 && base.den > 0 && ticks >= 0 && ticks <= INT64_MAX / base.num,
          "Invalid media time");
  return {ticks * base.num, base.den};
}

struct Frame {
  AVFrame *value = av_frame_alloc();
  Frame() { require(value, "Cannot allocate frame"); }
  Frame(const Frame &) = delete;
  ~Frame() { av_frame_free(&value); }
};

struct Packet {
  AVPacket *value = av_packet_alloc();
  Packet() { require(value, "Cannot allocate packet"); }
  Packet(const Packet &) = delete;
  ~Packet() { av_packet_free(&value); }
};

struct Codec {
  AVCodecContext *value = nullptr;
  Codec() = default;
  Codec(const Codec &) = delete;
  ~Codec() { avcodec_free_context(&value); }
};

struct Scaler {
  SwsContext *value = nullptr;
  Scaler() = default;
  Scaler(const Scaler &) = delete;
  ~Scaler() { sws_freeContext(value); }
};
}
