// Shared C++20 `nv.stepper` state decoder, pure bounded/wrapping step math (`step_stepper_value`,
// `can_decrement`, `can_increment`, `resolve_stepper_nav`, `hit_test_stepper_part`), generated
// light/dark policy accessors, `measure_stepper_leaf`, and split-pill paint geometry for desktop
// native leaves (GTK4 `.linked` `-`/`+` buttons, Qt Widgets / Quick `QQuickPaintedItem`, Windows
// Win32 / Direct2D).
//
// Zero hand-copied constants: every default dimension and light/dark color comes directly from
// generated `nv_stepper_policy.generated.h` (`STEPPER_POLICY`).
#pragma once

#include <nv/stepper/nv_stepper_policy.generated.h>
#include <nv/stepper/nv_stepper_tables.generated.h>

#include <nv/host/component_registry.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdio>
#include <cstdint>
#include <optional>
#include <string>
#include <utility>

namespace nv::stepper {

[[nodiscard]] constexpr float policy_default_width_px() noexcept {
  return static_cast<float>(NV_STEPPER_DEFAULT_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_default_height_px() noexcept {
  return static_cast<float>(NV_STEPPER_DEFAULT_HEIGHT_PX);
}
[[nodiscard]] constexpr float policy_min_width_px() noexcept { return static_cast<float>(NV_STEPPER_MIN_WIDTH_PX); }
[[nodiscard]] constexpr float policy_corner_radius_px() noexcept {
  return static_cast<float>(NV_STEPPER_CORNER_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_border_width_px() noexcept {
  return static_cast<float>(NV_STEPPER_BORDER_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_disabled_alpha() noexcept {
  return static_cast<float>(NV_STEPPER_DISABLED_ALPHA_PCT) / 100.0f;
}
[[nodiscard]] inline host::Rgba policy_surface_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_STEPPER_SURFACE_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_border_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_STEPPER_BORDER_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_divider_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_STEPPER_DIVIDER_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_glyph_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_STEPPER_GLYPH_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_accent_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_STEPPER_ACCENT_RGBA[dark ? 1u : 0u])};
}

/// Resolves effective dark color scheme by walking `Visual::color_scheme` ancestors.
[[nodiscard]] inline bool resolve_effective_is_dark(const host::SceneReader& scene, const host::SceneTables& tables,
                                                    uint32_t node_index, bool default_dark = false) noexcept {
  return host::resolve_effective_is_dark(scene, tables.visual, node_index, default_dark);
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `StepperMeasureHook`.
[[nodiscard]] inline bool measure_stepper_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                               float default_w = policy_default_width_px(),
                                               float default_h = policy_default_height_px(),
                                               float min_w = policy_min_width_px()) noexcept {
  if (host::leaf_has_visual_children(input)) return false;
  return host::leaf_measure_clamped_box(input, default_w, default_h, min_w, out_w, out_h);
}

/// Encodes a stepper `f32` value into `payload[0]`, canonicalizing `-0.0f` to `0.0f`.
[[nodiscard]] constexpr uint32_t encode_stepper_value(float v) noexcept {
  const float canonical = (v == 0.0f) ? 0.0f : v;
  return std::bit_cast<uint32_t>(canonical);
}

/// Decodes a finite `f32` stepper value from `payload[0]`, rejecting NaN/inf and canonicalizing `-0.0f`.
[[nodiscard]] inline std::optional<float> decode_stepper_value(uint32_t word) noexcept {
  const float v = std::bit_cast<float>(word);
  if (!std::isfinite(v)) return std::nullopt;
  return (v == 0.0f) ? 0.0f : v;
}

/// Normalizes `(min, max)` into a finite ordered pair `(lo, hi)` matching Rust `normalize_stepper_bounds`.
[[nodiscard]] inline std::pair<float, float> normalize_stepper_bounds(float min, float max) noexcept {
  if (!std::isfinite(min) || !std::isfinite(max)) return {0.0f, 0.0f};
  const float lo = std::min(min, max);
  const float hi = std::max(min, max);
  return {lo == 0.0f ? 0.0f : lo, hi == 0.0f ? 0.0f : hi};
}

/// Normalizes `step`, falling back to `1.0f` for non-finite or non-positive values.
[[nodiscard]] inline float normalize_stepper_step(float step) noexcept {
  return (std::isfinite(step) && step > 0.0f) ? step : 1.0f;
}

/// Clamps `value` into normalized `[min, max]`, mapping non-finite values to `lo`.
[[nodiscard]] inline float clamp_stepper_value(float value, float min, float max) noexcept {
  const auto [lo, hi] = normalize_stepper_bounds(min, max);
  if (!std::isfinite(value) || hi <= lo) return lo;
  const float clamped = std::clamp(value, lo, hi);
  return clamped == 0.0f ? 0.0f : clamped;
}

/// Steps `current` by `delta_steps * normalize_stepper_step(step)` within `[min, max]`.
/// Uses grid-aligned `double` arithmetic relative to `min` with a small boundary tolerance so
/// decimal steps like `0.1` reach exact `min`/`max` without drift or premature wrapping.
/// Matches Rust `step_stepper_value` exactly.
[[nodiscard]] inline std::optional<float> step_stepper_value(float current, float min, float max, float step,
                                                             bool wraps, int32_t delta_steps) noexcept {
  if (delta_steps == 0) return std::nullopt;
  const auto [lo, hi] = normalize_stepper_bounds(min, max);
  if (hi <= lo) return std::nullopt;
  const float cur = clamp_stepper_value(current, lo, hi);
  const float st = normalize_stepper_step(step);
  const double lo64 = static_cast<double>(lo);
  const double hi64 = static_cast<double>(hi);
  const double cur64 = static_cast<double>(cur);
  const double st64 = static_cast<double>(st);
  const double span64 = hi64 - lo64;
  const double eps = (std::min)(1e-5 * (std::max)(st64, 1e-6), span64 * 0.25);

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

  const float next = static_cast<float>(next64);
  const float canonical = (next == 0.0f) ? 0.0f : next;
  return canonical == cur ? std::nullopt : std::optional<float>(canonical);
}

/// Returns `true` when decrementing from `current` is currently permitted.
[[nodiscard]] inline bool can_decrement(float current, float min, float max, bool wraps, bool disabled) noexcept {
  if (disabled) return false;
  const auto [lo, hi] = normalize_stepper_bounds(min, max);
  if (hi <= lo) return false;
  return wraps || clamp_stepper_value(current, lo, hi) > lo;
}

/// Returns `true` when incrementing from `current` is currently permitted.
[[nodiscard]] inline bool can_increment(float current, float min, float max, bool wraps, bool disabled) noexcept {
  if (disabled) return false;
  const auto [lo, hi] = normalize_stepper_bounds(min, max);
  if (hi <= lo) return false;
  return wraps || clamp_stepper_value(current, lo, hi) < hi;
}

/// Which half of a standalone `nv.stepper` control was hit.
enum class StepperPart : uint8_t {
  Decrement = 0u,
  Increment = 1u,
};

/// Keyboard navigation actions for `nv.stepper`.
enum class StepperNavKey : uint8_t {
  ArrowUp = 0u,
  ArrowDown = 1u,
  ArrowLeft = 2u,
  ArrowRight = 3u,
  Home = 4u,
  End = 5u,
};

/// Resolves RTL-aware stepper keyboard navigation to the next value, or `nullopt` if unchanged.
[[nodiscard]] inline std::optional<float> resolve_stepper_nav(StepperNavKey key, float current, float min, float max,
                                                              float step, bool wraps, bool rtl) noexcept {
  switch (key) {
    case StepperNavKey::ArrowUp: return step_stepper_value(current, min, max, step, wraps, 1);
    case StepperNavKey::ArrowDown: return step_stepper_value(current, min, max, step, wraps, -1);
    case StepperNavKey::ArrowRight: return step_stepper_value(current, min, max, step, wraps, rtl ? -1 : 1);
    case StepperNavKey::ArrowLeft: return step_stepper_value(current, min, max, step, wraps, rtl ? 1 : -1);
    case StepperNavKey::Home: {
      const auto [lo, hi] = normalize_stepper_bounds(min, max);
      if (hi <= lo) return std::nullopt;
      const float cur = clamp_stepper_value(current, lo, hi);
      return lo != cur ? std::optional<float>(lo) : std::nullopt;
    }
    case StepperNavKey::End: {
      const auto [lo, hi] = normalize_stepper_bounds(min, max);
      if (hi <= lo) return std::nullopt;
      const float cur = clamp_stepper_value(current, lo, hi);
      return hi != cur ? std::optional<float>(hi) : std::nullopt;
    }
  }
  return std::nullopt;
}

/// Hit-tests local horizontal coordinate `local_x` in `[0, width]` returning the enabled `StepperPart`.
[[nodiscard]] inline std::optional<StepperPart> hit_test_stepper_part(float local_x, float width, float value,
                                                                      float min, float max, bool wraps, bool rtl,
                                                                      bool disabled) noexcept {
  if (disabled || !std::isfinite(local_x) || !std::isfinite(width) || width <= 0.0f || local_x < 0.0f ||
      local_x > width) {
    return std::nullopt;
  }
  const bool in_left_half = local_x < width * 0.5f;
  const StepperPart part = (in_left_half != rtl) ? StepperPart::Decrement : StepperPart::Increment;
  const bool ok = (part == StepperPart::Decrement) ? can_decrement(value, min, max, wraps, false)
                                                   : can_increment(value, min, max, wraps, false);
  return ok ? std::optional<StepperPart>(part) : std::nullopt;
}

/// Compact locale-independent value formatting for accessibility `value_text`.
[[nodiscard]] inline std::string format_stepper_value(float value) {
  const float clean = (std::isfinite(value) && value != 0.0f) ? value : 0.0f;
  char buf[32]{};
  const int n = std::snprintf(buf, sizeof(buf), "%.6g", static_cast<double>(clean));
  return n > 0 ? std::string(buf, static_cast<size_t>(std::min<int>(n, static_cast<int>(sizeof(buf) - 1u)))) : "0";
}

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D painters.
struct StepperEntry {
  float value = 0.0f;
  float min = 0.0f;
  float max = 100.0f;
  float step = 1.0f;
  bool wraps = false;
  bool disabled = false;
  bool rtl = false;
  std::optional<host::Rgba> tint;
  host::ControlStyleOverrides style;
  bool defer_to_children = false;

  friend bool operator==(const StepperEntry&, const StepperEntry&) = default;
};

/// Resolved split-pill paint geometry for `nv.stepper` (matches `nativeview-stepper-skia`).
struct StepperGeometry {
  float width = 0.0f;
  float height = 0.0f;
  float radius = 0.0f;
  float border_width = 1.0f;
  float disabled_layer_alpha = 1.0f;
  bool draw_surface = true;
  bool draw_border = true;
  bool draw_divider = false;
  float mid_x = 0.0f;
  float div_y0 = 0.0f;
  float div_y1 = 0.0f;
  float dec_cx = 0.0f;
  float inc_cx = 0.0f;
  float cy = 0.0f;
  float arm = 0.0f;
  float glyph_stroke_w = 1.5f;
  bool dec_enabled = false;
  bool inc_enabled = false;
  host::Rgba surface_color{};
  host::Rgba border_color{};
  host::Rgba divider_color{};
  host::Rgba dec_color{};
  host::Rgba inc_color{};
};

[[nodiscard]] inline std::optional<StepperGeometry> compute_stepper_geometry(const StepperEntry& entry, float w,
                                                                             float h) noexcept {
  if (entry.defer_to_children || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return std::nullopt;
  }
  const bool dark = entry.style.is_dark;
  const float raw_radius = entry.style.visual_border_radius.value_or(policy_corner_radius_px());

  StepperGeometry g{};
  g.width = w;
  g.height = h;
  g.radius = std::min({std::max(0.0f, raw_radius), w * 0.5f, h * 0.5f});
  g.disabled_layer_alpha = (entry.disabled && !entry.style.has_explicit_opacity) ? policy_disabled_alpha() : 1.0f;
  g.draw_surface = !entry.style.visual_background.has_value() && !entry.style.has_background_fill;
  g.draw_border = !entry.style.has_visual_border();
  g.border_width = std::min({policy_border_width_px(), w * 0.25f, h * 0.25f});
  g.surface_color = policy_surface_color(dark);
  g.border_color = policy_border_color(dark);
  g.divider_color = policy_divider_color(dark);

  g.mid_x = w * 0.5f;
  const float div_inset = std::min(std::max(h * 0.2f, g.border_width + 1.0f), h * 0.45f);
  g.draw_divider = h > div_inset * 2.0f;
  g.div_y0 = div_inset;
  g.div_y1 = h - div_inset;

  const float half_w = w * 0.5f;
  g.arm = std::clamp(std::min(h * 0.18f, half_w * 0.22f), 3.0f, 7.0f);
  g.glyph_stroke_w = std::clamp(h * 0.055f, 1.5f, 2.25f);
  g.cy = h * 0.5f;
  g.dec_cx = entry.rtl ? (w * 0.75f) : (w * 0.25f);
  g.inc_cx = entry.rtl ? (w * 0.25f) : (w * 0.75f);

  g.dec_enabled = can_decrement(entry.value, entry.min, entry.max, entry.wraps, entry.disabled);
  g.inc_enabled = can_increment(entry.value, entry.min, entry.max, entry.wraps, entry.disabled);

  const host::Rgba base_glyph =
      entry.tint.value_or(entry.style.text_color.value_or(policy_glyph_color(dark)));
  const auto dim_half = [&](host::Rgba c, bool half_enabled) noexcept {
    if (!half_enabled && !entry.disabled) {
      const auto a = static_cast<uint8_t>((static_cast<uint16_t>(c.a()) * 38u) / 100u);
      return host::rgba_color(c.r(), c.g(), c.b(), a);
    }
    return c;
  };
  g.dec_color = dim_half(base_glyph, g.dec_enabled);
  g.inc_color = dim_half(base_glyph, g.inc_enabled);
  return g;
}

/// Fully resolved state and style overrides for one `nv.stepper` node.
struct StepperResolvedState {
  float value = 0.0f;
  float min = 0.0f;
  float max = 100.0f;
  float step = 1.0f;
  bool wraps = false;
  bool disabled = false;
  bool core_disabled = false;
  bool rtl = false;
  std::string label;
  std::optional<host::Rgba> tint;
  bool has_visual_children = false;
  host::ControlStyleOverrides style;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] std::pair<float, float> normalized_bounds() const noexcept {
    return normalize_stepper_bounds(min, max);
  }
  [[nodiscard]] float normalized_step() const noexcept { return normalize_stepper_step(step); }
  [[nodiscard]] float clamped_value() const noexcept { return clamp_stepper_value(value, min, max); }
  [[nodiscard]] bool has_degenerate_range() const noexcept {
    const auto [lo, hi] = normalized_bounds();
    return hi <= lo;
  }
  [[nodiscard]] bool decrement_enabled() const noexcept {
    return can_decrement(value, min, max, wraps, effective_disabled());
  }
  [[nodiscard]] bool increment_enabled() const noexcept {
    return can_increment(value, min, max, wraps, effective_disabled());
  }
  [[nodiscard]] std::optional<float> step_by(int32_t delta_steps) const noexcept {
    if (effective_disabled()) return std::nullopt;
    return step_stepper_value(value, min, max, step, wraps, delta_steps);
  }

  [[nodiscard]] StepperEntry to_paint_entry() const {
    const auto [lo, hi] = normalized_bounds();
    return StepperEntry{
        clamped_value(), lo, hi, normalized_step(), wraps, effective_disabled(), rtl, tint, style, has_visual_children,
    };
  }

  friend bool operator==(const StepperResolvedState&, const StepperResolvedState&) = default;
};

/// Resolves one `nv.stepper` node's fields, normalized bounds/step, ancestor disabled state,
/// `Visual`/`Typography` overrides, color scheme, and `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_stepper_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                                const host::TableReader& st_table, uint32_t node_index,
                                                StepperResolvedState& out) {
  const std::optional<uint32_t> row_idx = st_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&st_table, *row_idx, &NV_TABLE_STEPPER_DESC);
  out = StepperResolvedState{};
  const auto [lo, hi] = normalize_stepper_bounds(r.f32(NV_TABLE_STEPPER_MIN), r.f32(NV_TABLE_STEPPER_MAX));
  out.min = lo;
  out.max = hi;
  out.value = clamp_stepper_value(r.f32(NV_TABLE_STEPPER_VALUE), lo, hi);
  out.step = normalize_stepper_step(r.f32(NV_TABLE_STEPPER_STEP));
  out.wraps = r.boolean(NV_TABLE_STEPPER_WRAPS);
  out.disabled = r.boolean(NV_TABLE_STEPPER_DISABLED);
  out.label.assign(r.str(NV_TABLE_STEPPER_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_STEPPER_TINT);
  out.rtl = scene.is_rtl(node_index);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.stepper`:
///   bit 0 = `has_visual_children` (`0` = native stepper control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t stepper_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

/// Per-node snapshot cache for `nv.stepper` fallback `PaintComponent` adapters (Windows D2D).
using StepperPaintState = host::ResolvedPaintState<StepperResolvedState, StepperEntry, resolve_stepper_state>;

}  // namespace nv::stepper
