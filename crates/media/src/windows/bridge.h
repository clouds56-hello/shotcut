#pragma once
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

// Each successful open transfers exactly one handle to Rust. Keep the
// exception boundary outside every entry point that can allocate or fail.
namespace review {
struct Handle {
  virtual ~Handle() = default;
};

struct Time {
  int64_t ticks;
  int32_t scale;
};

template<class T, class F>
T guarded(char *message, T failure, F fn) noexcept {
  try {
    return fn();
  } catch (const std::exception &e) {
    if (message) std::snprintf(message, 512, "%s", e.what());
  } catch (...) {
    if (message) std::snprintf(message, 512, "Native media operation failed");
  }
  return failure;
}

inline void require(bool ok, const char *why) {
  if (!ok) throw std::runtime_error(why);
}
}
