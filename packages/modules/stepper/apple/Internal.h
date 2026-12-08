#pragma once

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <utility>

namespace nv::stepper::apple {

[[nodiscard]] constexpr float canonical_zero(float v) noexcept {
  return v == 0.0f ? 0.0f : v;
}

[[nodiscard]] inline uint32_t encode_stepper_value(float v) noexcept {
  return std::bit_cast<uint32_t>(canonical_zero(v));
}

[[nodiscard]] inline std::optional<float> decode_stepper_value(uint32_t word) noexcept {
  const float v = std::bit_cast<float>(word);
  return std::isfinite(v) ? std::optional<float>(canonical_zero(v)) : std::nullopt;
}

[[nodiscard]] inline std::pair<float, float> normalize_stepper_bounds(float min_v, float max_v) noexcept {
  if (!std::isfinite(min_v) || !std::isfinite(max_v)) return {0.0f, 0.0f};
  const float lo = std::min(min_v, max_v);
  const float hi = std::max(min_v, max_v);
  return {canonical_zero(lo), canonical_zero(hi)};
}

[[nodiscard]] inline float normalize_stepper_step(float step) noexcept {
  return (std::isfinite(step) && step > 0.0f) ? step : 1.0f;
}

[[nodiscard]] inline float clamp_stepper_value(float value, float min_v, float max_v) noexcept {
  const auto [lo, hi] = normalize_stepper_bounds(min_v, max_v);
  if (!std::isfinite(value) || hi <= lo) return lo;
  return canonical_zero(std::clamp(value, lo, hi));
}

/// Exact grid-aligned `f64` stepper math matching Rust `nativeview_stepper::step_stepper_value`.
[[nodiscard]] inline std::optional<float> step_stepper_value(
    float current, float min_v, float max_v, float step, bool wraps, int32_t delta_steps) noexcept {
  if (delta_steps == 0) return std::nullopt;
  const auto [lo, hi] = normalize_stepper_bounds(min_v, max_v);
  if (hi <= lo) return std::nullopt;
  const float cur = clamp_stepper_value(current, lo, hi);
  const float st = normalize_stepper_step(step);
  const double lo64 = static_cast<double>(lo);
  const double hi64 = static_cast<double>(hi);
  const double cur64 = static_cast<double>(cur);
  const double st64 = static_cast<double>(st);
  const double span64 = hi64 - lo64;
  const double eps = std::min(1e-5 * std::max(st64, 1e-6), span64 * 0.25);

  double target = cur64 + static_cast<double>(delta_steps) * st64;
  if (std::isfinite(span64) && st64 >= span64 * 1e-7) {
    const double k_cur = (cur64 - lo64) / st64;
    const double k_round = std::round(k_cur);
    if (std::abs(k_cur - k_round) <= 1e-4) {
      target = lo64 + (k_round + static_cast<double>(delta_steps)) * st64;
    }
  }

  const bool at_hi = (hi64 - cur64) <= eps;
  const bool at_lo = (cur64 - lo64) <= eps;

  double next64 = cur64;
  if (delta_steps > 0) {
    if (at_hi) {
      next64 = wraps ? lo64 : hi64;
    } else if (target >= hi64 - eps) {
      next64 = hi64;
    } else {
      next64 = std::clamp(target, lo64, hi64);
    }
  } else if (at_lo) {
    next64 = wraps ? hi64 : lo64;
  } else if (target <= lo64 + eps) {
    next64 = lo64;
  } else {
    next64 = std::clamp(target, lo64, hi64);
  }

  const float canonical = canonical_zero(static_cast<float>(next64));
  if (canonical == cur) return std::nullopt;
  return canonical;
}

[[nodiscard]] inline bool can_decrement(float current, float min_v, float max_v, bool wraps, bool disabled) noexcept {
  if (disabled) return false;
  const auto [lo, hi] = normalize_stepper_bounds(min_v, max_v);
  if (hi <= lo) return false;
  return wraps || clamp_stepper_value(current, lo, hi) > lo;
}

[[nodiscard]] inline bool can_increment(float current, float min_v, float max_v, bool wraps, bool disabled) noexcept {
  if (disabled) return false;
  const auto [lo, hi] = normalize_stepper_bounds(min_v, max_v);
  if (hi <= lo) return false;
  return wraps || clamp_stepper_value(current, lo, hi) < hi;
}

}  // namespace nv::stepper::apple
