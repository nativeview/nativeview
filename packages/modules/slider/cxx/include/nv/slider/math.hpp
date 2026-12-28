// Pure C++20 policy accessors, leaf measurement, IEEE-754 payload codecs, and range/fluid/tick
// math for `nv.slider`. Included by `nv/slider/state.hpp`.
//
// Zero hand-copied constants: every default dimension and color comes directly from generated
// `nv_slider_policy.generated.h` (`SLIDER_POLICY`).
#pragma once

#include <nv/slider/nv_slider_policy.generated.h>
#include <nv/slider/nv_slider_tables.generated.h>

#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/value_range.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <utility>

namespace nv::slider {

/// Integer range resolution shared by integer-stepped native slider widgets (`QSlider`, Win32 Trackbar).
inline constexpr int kSliderIntRange = 10000;

[[nodiscard]] constexpr float policy_default_length_px() noexcept {
  return static_cast<float>(NV_SLIDER_DEFAULT_LENGTH_PX);
}
[[nodiscard]] constexpr float policy_thickness_px() noexcept { return static_cast<float>(NV_SLIDER_THICKNESS_PX); }
[[nodiscard]] constexpr float policy_rail_thickness_px() noexcept {
  return static_cast<float>(NV_SLIDER_RAIL_THICKNESS_PX);
}
[[nodiscard]] constexpr float policy_thumb_diameter_px() noexcept {
  return static_cast<float>(NV_SLIDER_THUMB_DIAMETER_PX);
}
[[nodiscard]] constexpr float policy_fluid_rest_thickness_px() noexcept {
  return static_cast<float>(NV_SLIDER_FLUID_REST_THICKNESS_PX);
}
[[nodiscard]] constexpr float policy_fluid_expanded_thickness_px() noexcept {
  return static_cast<float>(NV_SLIDER_FLUID_EXPANDED_THICKNESS_PX);
}
[[nodiscard]] constexpr float policy_fluid_stretch_limit_px() noexcept {
  return static_cast<float>(NV_SLIDER_FLUID_STRETCH_LIMIT_PX);
}
[[nodiscard]] constexpr float policy_fluid_icon_nudge_px() noexcept {
  return static_cast<float>(NV_SLIDER_FLUID_ICON_NUDGE_PX);
}
[[nodiscard]] constexpr float policy_tick_diameter_px() noexcept {
  return static_cast<float>(NV_SLIDER_TICK_DIAMETER_PX);
}
[[nodiscard]] constexpr uint16_t policy_max_rendered_ticks() noexcept {
  return static_cast<uint16_t>(NV_SLIDER_MAX_RENDERED_TICKS);
}

[[nodiscard]] constexpr host::Rgba policy_fill_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SLIDER_FILL_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_track_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SLIDER_TRACK_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_track_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SLIDER_DARK_TRACK_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_thumb_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SLIDER_THUMB_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_thumb_border_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SLIDER_THUMB_BORDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_thumb_border_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SLIDER_DARK_THUMB_BORDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_disabled_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SLIDER_DISABLED_RGBA)};
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `SliderMeasureHook`.
[[nodiscard]] inline bool measure_slider_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                              float thickness = policy_thickness_px()) noexcept {
  if (host::leaf_has_visual_children(input)) return false;
  const bool vertical = host::leaf_row_bits(input, NV_TABLE_SLIDER_VERTICAL) != 0u;
  const float inset_x = host::leaf_clamp_non_neg(input.padding_x) + host::leaf_clamp_non_neg(input.border_width) * 2.0f;
  const float inset_y = host::leaf_clamp_non_neg(input.padding_y) + host::leaf_clamp_non_neg(input.border_width) * 2.0f;
  const float base_w = vertical ? thickness : policy_default_length_px();
  const float base_h = vertical ? policy_default_length_px() : thickness;
  const float cw = std::max(0.0f, base_w - inset_x);
  const float ch = std::max(0.0f, base_h - inset_y);
  const float thumb_w = std::max(0.0f, policy_thumb_diameter_px() - inset_x);
  const float thumb_h = std::max(0.0f, policy_thumb_diameter_px() - inset_y);
  float iw = cw;
  float ih = ch;
  if (!vertical) {
    if (input.avail_width_kind == NV_AVAIL_SPACE_DEFINITE) {
      iw = std::min(cw, host::leaf_clamp_non_neg(input.avail_width));
    } else if (input.avail_width_kind == NV_AVAIL_SPACE_MIN_CONTENT) {
      iw = thumb_w;
    }
  } else {
    if (input.avail_height_kind == NV_AVAIL_SPACE_DEFINITE) {
      ih = std::min(ch, host::leaf_clamp_non_neg(input.avail_height));
    } else if (input.avail_height_kind == NV_AVAIL_SPACE_MIN_CONTENT) {
      ih = thumb_h;
    }
  }
  out_w = host::leaf_has_known(input.known_width) ? host::leaf_clamp_non_neg(input.known_width) : iw;
  out_h = host::leaf_has_known(input.known_height) ? host::leaf_clamp_non_neg(input.known_height) : ih;
  return true;
}

/// Encodes a slider `f32` value into a `u32` inline event payload word (`v.to_bits()`).
[[nodiscard]] constexpr uint32_t encode_f32_bits(float v) noexcept {
  return std::bit_cast<uint32_t>(v == 0.0f ? 0.0f : v);
}

/// Decodes a finite `f32` slider value from an inline event payload word, rejecting `NaN`/`inf`.
[[nodiscard]] inline std::optional<float> decode_f32_bits(uint32_t word) noexcept {
  const float v = std::bit_cast<float>(word);
  return std::isfinite(v) ? std::optional<float>(v == 0.0f ? 0.0f : v) : std::nullopt;
}

/// Normalizes `(min, max)` into a finite ordered pair `(lo, hi)` matching `nativeview_slider::normalize_slider_bounds`.
[[nodiscard]] inline std::pair<float, float> normalize_slider_bounds(float min, float max) noexcept {
  return host::normalize_f32_bounds(min, max);
}

/// Clamps `value` into `[min, max]` and snaps to the `step` grid anchored at `min` (`max` is always reachable).
/// Matches `nativeview_slider::quantize_slider_value` exactly.
[[nodiscard]] inline float quantize_slider_value(float value, float min, float max, float step) noexcept {
  const auto [lo, hi] = normalize_slider_bounds(min, max);
  if (!std::isfinite(value) || hi <= lo) return lo;
  const float clamped = std::clamp(value, lo, hi);
  if (!std::isfinite(step) || step <= 0.0f || clamped >= hi) {
    return clamped == 0.0f ? 0.0f : clamped;
  }
  const double lo64 = static_cast<double>(lo);
  const double hi64 = static_cast<double>(hi);
  const double step64 = static_cast<double>(step);
  const double span64 = hi64 - lo64;
  if (!std::isfinite(span64) || step64 < span64 * 1e-7) {
    return clamped == 0.0f ? 0.0f : clamped;
  }
  const double clamped64 = static_cast<double>(clamped);
  const double steps = std::round((clamped64 - lo64) / step64);
  const double grid = std::clamp(lo64 + steps * step64, lo64, hi64);
  const float snapped =
      (grid < hi64 && (hi64 - clamped64) < std::fabs(clamped64 - grid)) ? hi : static_cast<float>(grid);
  return snapped == 0.0f ? 0.0f : snapped;
}

/// Computes normalized `[0.0, 1.0]` progress fraction of `value` within `[min, max]`.
/// Matches `nativeview_slider::slider_fraction` exactly.
[[nodiscard]] inline float slider_fraction(float value, float min, float max) noexcept {
  if (!std::isfinite(value)) return 0.0f;
  const auto [lo, hi] = normalize_slider_bounds(min, max);
  if (hi <= lo) return 0.0f;
  const double lo64 = static_cast<double>(lo);
  const double hi64 = static_cast<double>(hi);
  const double span = hi64 - lo64;
  const double frac = (std::isfinite(span) && span > 0.0)
                          ? ((static_cast<double>(value) - lo64) / span)
                          : ((static_cast<double>(value) * 0.5 - lo64 * 0.5) / (hi64 * 0.5 - lo64 * 0.5));
  const float clamped = static_cast<float>(std::clamp(frac, 0.0, 1.0));
  return clamped == 0.0f ? 0.0f : clamped;
}

/// Apple-style asymptotic rubber-band stretch in logical px, matching Rust `rubber_band_stretch`.
[[nodiscard]] inline float rubber_band_stretch(float overscroll_px,
                                               float limit_px = policy_fluid_stretch_limit_px()) noexcept {
  if (!std::isfinite(overscroll_px) || !std::isfinite(limit_px) || limit_px <= 0.0f || overscroll_px == 0.0f) {
    return 0.0f;
  }
  const double c = static_cast<double>(NV_SLIDER_FLUID_RUBBER_BAND_COEFF_MILLE) / 1000.0;
  const double abs_x = std::fabs(static_cast<double>(overscroll_px));
  const double d = static_cast<double>(limit_px);
  const double mag = (abs_x * d * c) / (d + c * abs_x);
  const float signed_v = static_cast<float>(overscroll_px < 0.0f ? -mag : mag);
  return signed_v == 0.0f ? 0.0f : signed_v;
}

/// Volume-conserving fluid track cross-axis thickness, matching Rust `fluid_track_thickness`.
[[nodiscard]] inline float fluid_track_thickness(float resting_px, float expanded_px, float active_t,
                                                 float stretch_ratio) noexcept {
  if (!std::isfinite(resting_px) || !std::isfinite(expanded_px)) return 0.0f;
  const float t = std::isfinite(active_t) ? std::clamp(active_t, 0.0f, 1.0f) : 0.0f;
  const float sr = std::isfinite(stretch_ratio) ? std::clamp(std::fabs(stretch_ratio), 0.0f, 1.0f) : 0.0f;
  const float base = resting_px + (expanded_px - resting_px) * t;
  const float thinning = static_cast<float>(NV_SLIDER_FLUID_THINNING_MILLE) / 1000.0f;
  const float thickness = std::max(1.0f, base * (1.0f - thinning * sr));
  return thickness == 0.0f ? 0.0f : thickness;
}

/// Normalized `[0.0, 1.0]` neutral anchor fraction when `neutral_value` is present and finite.
[[nodiscard]] inline std::optional<float> slider_neutral_fraction(std::optional<float> neutral_value, float min,
                                                                  float max) noexcept {
  if (!neutral_value || !std::isfinite(*neutral_value)) return std::nullopt;
  const auto [lo, hi] = normalize_slider_bounds(min, max);
  if (hi <= lo) return std::nullopt;
  return slider_fraction(*neutral_value, lo, hi);
}

/// Normalized `(start, end)` active fill span in `[0.0, 1.0]` for optional neutral anchor.
[[nodiscard]] inline std::pair<float, float> slider_fill_span(float value_fraction,
                                                              std::optional<float> neutral_fraction) noexcept {
  const float v = std::isfinite(value_fraction) ? std::clamp(value_fraction, 0.0f, 1.0f) : 0.0f;
  if (neutral_fraction && std::isfinite(*neutral_fraction)) {
    const float nc = std::clamp(*neutral_fraction, 0.0f, 1.0f);
    return nc <= v ? std::pair<float, float>{nc, v} : std::pair<float, float>{v, nc};
  }
  return {0.0f, v};
}

/// Normalized `[0.0, 1.0]` position of tick `index` within `tick_count` evenly spaced ticks.
[[nodiscard]] inline float slider_tick_fraction(uint16_t index, uint16_t tick_count) noexcept {
  if (tick_count < 2) return 0.0f;
  const uint16_t idx = std::min<uint16_t>(index, static_cast<uint16_t>(tick_count - 1));
  const float frac = static_cast<float>(static_cast<double>(idx) / static_cast<double>(tick_count - 1));
  return frac == 0.0f ? 0.0f : frac;
}

/// Quantizes `value` into `[min, max]`, snapping to `tick_count` evenly spaced ticks when enabled.
[[nodiscard]] inline float quantize_slider_ticks(float value, float min, float max, float step, uint16_t tick_count,
                                                 bool snap_to_ticks) noexcept {
  if (snap_to_ticks && tick_count >= 2) {
    const auto [lo, hi] = normalize_slider_bounds(min, max);
    if (!std::isfinite(value) || hi <= lo) return lo;
    const float clamped = std::clamp(value, lo, hi);
    const double intervals = static_cast<double>(tick_count - 1);
    const double lo64 = static_cast<double>(lo);
    const double hi64 = static_cast<double>(hi);
    const double frac = std::clamp((static_cast<double>(clamped) - lo64) / (hi64 - lo64), 0.0, 1.0);
    const double idx = std::clamp(std::round(frac * intervals), 0.0, intervals);
    const float snapped = idx >= intervals ? hi
                          : idx <= 0.0     ? lo
                                           : static_cast<float>(lo64 + (hi64 - lo64) * (idx / intervals));
    return snapped == 0.0f ? 0.0f : snapped;
  }
  return quantize_slider_value(value, min, max, step);
}

/// Maps a continuous slider value into an integer track position in `[0, range]`.
[[nodiscard]] inline int slider_value_to_int(float value, float min, float max, int range = kSliderIntRange) noexcept {
  if (range <= 0) return 0;
  const float frac = slider_fraction(value, min, max);
  const long pos = std::lround(static_cast<double>(frac) * static_cast<double>(range));
  return static_cast<int>(std::clamp<long>(pos, 0L, static_cast<long>(range)));
}

/// Maps an integer track position in `[0, range]` back into a quantized `f32` value in `[min, max]`.
[[nodiscard]] inline float slider_int_to_value(int pos, float min, float max, float step,
                                               int range = kSliderIntRange) noexcept {
  const auto [lo, hi] = normalize_slider_bounds(min, max);
  if (range <= 0 || hi <= lo) return lo;
  const double frac = std::clamp(static_cast<double>(pos) / static_cast<double>(range), 0.0, 1.0);
  const double lo64 = static_cast<double>(lo);
  const double hi64 = static_cast<double>(hi);
  const double span = hi64 - lo64;
  const double raw = std::isfinite(span) ? (lo64 + frac * span) : (lo64 * (1.0 - frac) + hi64 * frac);
  return quantize_slider_value(static_cast<float>(raw), lo, hi, step);
}

/// Computes a safe integer single-step increment in `[1, range]` without `std::lround` overflow UB.
[[nodiscard]] inline int slider_int_single_step(float min, float max, float step,
                                                int range = kSliderIntRange) noexcept {
  if (range <= 0) return 1;
  const auto [lo, hi] = normalize_slider_bounds(min, max);
  const double span = static_cast<double>(hi) - static_cast<double>(lo);
  if (!std::isfinite(span) || span <= 0.0 || !std::isfinite(step) || step <= 0.0f) {
    return std::max(1, range / 100);
  }
  const double ratio = std::clamp(static_cast<double>(step) / span, 0.0, 1.0);
  const long scaled = std::lround(ratio * static_cast<double>(range));
  return static_cast<int>(std::clamp<long>(scaled, 1L, static_cast<long>(range)));
}

/// Computes a safe integer page-step increment in `[max(1, range / 10), range]` without overflow.
[[nodiscard]] inline int slider_int_page_step(float min, float max, float step,
                                              int range = kSliderIntRange) noexcept {
  if (range <= 0) return 1;
  const long single = static_cast<long>(slider_int_single_step(min, max, step, range));
  const long ten_steps = std::min<long>(single * 10L, static_cast<long>(range));
  const long min_page = std::max<long>(1L, static_cast<long>(range / 10));
  return static_cast<int>(std::clamp<long>(ten_steps, min_page, static_cast<long>(range)));
}

}  // namespace nv::slider
