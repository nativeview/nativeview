// NV host runtime: monotonic steady-clock timestamps and shared FrameClock (MAX_DT_S = 0.1s).
#pragma once

#include <chrono>
#include <cmath>
#include <cstdint>
#if defined(__APPLE__)
#include <mach/mach_time.h>
#endif

namespace nv::host {

/// Maximum frame delta forwarded to per-frame ticks (100 ms, matching `nativeview_engine::MAX_DT_S`).
inline constexpr float kMaxFrameDtSeconds = 0.1f;

#if defined(__APPLE__)
namespace detail {
[[nodiscard]] inline mach_timebase_info_data_t apple_timebase() noexcept {
  static const mach_timebase_info_data_t info = []() noexcept {
    mach_timebase_info_data_t tb{1u, 1u};
    if (mach_timebase_info(&tb) != KERN_SUCCESS || tb.denom == 0u) {
      tb.numer = 1u;
      tb.denom = 1u;
    }
    return tb;
  }();
  return info;
}
}  // namespace detail

/// Sleep-safe monotonic uptime in nanoseconds (`mach_absolute_time` scaled via `mach_timebase_info`).
/// Pauses across macOS/iOS system sleep so frame deltas never jump across wake events.
[[nodiscard]] inline uint64_t steady_now_ns() noexcept {
  const mach_timebase_info_data_t tb = detail::apple_timebase();
  const uint64_t ticks = mach_absolute_time();
  if (tb.numer == tb.denom) return ticks;
  return static_cast<uint64_t>((static_cast<unsigned __int128>(ticks) * tb.numer) / tb.denom);
}

[[nodiscard]] inline uint64_t steady_now_us() noexcept { return steady_now_ns() / 1000ULL; }

[[nodiscard]] inline uint64_t steady_now_ms() noexcept { return steady_now_ns() / 1'000'000ULL; }
#else
[[nodiscard]] inline uint64_t steady_now_ns() noexcept {
  return static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::nanoseconds>(
                                   std::chrono::steady_clock::now().time_since_epoch())
                                   .count());
}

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
#endif

/// Clamps `dt_s` to `[0.0f, kMaxFrameDtSeconds]` (non-finite or negative values become `0.0f`).
[[nodiscard]] inline float clamp_dt_s(float dt_s) noexcept {
  if (!std::isfinite(dt_s) || dt_s <= 0.0f) return 0.0f;
  return dt_s > kMaxFrameDtSeconds ? kMaxFrameDtSeconds : dt_s;
}

/// Wall-clock monotonic delta timer shared by C++ hosts (`HostSession`, GTK, Qt, Windows).
class FrameClock {
 public:
  [[nodiscard]] static uint64_t now_ms() noexcept { return steady_now_ms(); }

  /// Advances the clock using `steady_clock` when `active` is `true`, returning `0.0f` on the
  /// first active frame and clamping subsequent steps to `[0.0f, kMaxFrameDtSeconds]`. Resets and
  /// returns `0.0f` when `active` is `false`.
  [[nodiscard]] float step(bool active = true) noexcept {
    if (!active) {
      reset();
      return 0.0f;
    }
    return step_at(steady_now_us());
  }

  /// Deterministic microsecond step (`0.0f` on first active call, else clamped to `<= 0.1f`).
  [[nodiscard]] float step_at(uint64_t now_us) noexcept {
    if (!has_last_) {
      has_last_ = true;
      last_us_ = now_us;
      return 0.0f;
    }
    const uint64_t prev = last_us_;
    last_us_ = now_us;
    if (now_us <= prev) return 0.0f;
    return clamp_dt_s(static_cast<float>(static_cast<double>(now_us - prev) * 1e-6));
  }

  void reset() noexcept {
    has_last_ = false;
    last_us_ = 0u;
  }

  [[nodiscard]] bool active() const noexcept { return has_last_; }

 private:
  bool has_last_ = false;
  uint64_t last_us_ = 0u;
};

}  // namespace nv::host
