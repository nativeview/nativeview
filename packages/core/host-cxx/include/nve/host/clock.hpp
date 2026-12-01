// NVE host runtime: monotonic steady-clock timestamps in microseconds and milliseconds.
#pragma once

#include <chrono>
#include <cstdint>

namespace nve::host {

[[nodiscard]] inline uint64_t steady_now_us() noexcept {
  return static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::microseconds>(
                                   std::chrono::steady_clock::now().time_since_epoch())
                                   .count());
}

[[nodiscard]] inline uint64_t steady_now_ms() noexcept {
  return static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::milliseconds>(
                                   std::chrono::steady_clock::now().time_since_epoch())
                                   .count());
}

}  // namespace nve::host
