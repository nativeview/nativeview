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

}  // namespace nv::stepper::apple
