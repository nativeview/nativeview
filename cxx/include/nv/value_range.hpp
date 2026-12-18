// Finite `f32` value-range normalization shared by range controls (`nv.slider`, `nv.stepper`),
// matching their Rust cores bit for bit.
#pragma once

#include <algorithm>
#include <cmath>
#include <utility>

namespace nv::host {

/// `v` with `-0.0f` canonicalized to `0.0f`.
[[nodiscard]] constexpr float canonical_zero(float v) noexcept { return v == 0.0f ? 0.0f : v; }

/// `(min, max)` as a finite ordered pair `(lo, hi)` with canonical zeros; `(0, 0)` when either
/// bound is not finite.
[[nodiscard]] inline std::pair<float, float> normalize_f32_bounds(float min, float max) noexcept {
  if (!std::isfinite(min) || !std::isfinite(max)) return {0.0f, 0.0f};
  return {canonical_zero(std::min(min, max)), canonical_zero(std::max(min, max))};
}

}  // namespace nv::host
