// Shared C++20 `nv.slider` state decoder, pure range math (`quantize_slider_value`,
// `slider_fraction`, `encode_f32_bits`), policy projection, and fallback paint geometry for desktop
// native leaves (GTK4 `GtkScale`, Qt Widgets `QSlider` / Quick `QQuickPaintedItem`, Windows Win32
// `TRACKBAR_CLASSW` / Direct2D fallback).
//
// Zero hand-copied constants: every default dimension and color comes directly from generated
// `nv_slider_policy.generated.h` (`SLIDER_POLICY`).
#pragma once

#include <nv/slider/math.hpp>

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_nodes.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <unordered_map>
#include <utility>

namespace nv::slider {

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D fallback painters.
struct SliderEntry {
  float value = 0.0f;
  float min = 0.0f;
  float max = 100.0f;
  bool disabled = false;
  bool vertical = false;
  bool rtl = false;
  std::optional<host::Rgba> tint;
  std::optional<host::Rgba> visual_background;
  bool has_explicit_bg = false;
  bool has_explicit_opacity = false;
  bool defer_to_children = false;
  uint32_t slider_style = NV_SLIDER_STYLE_DEFAULT;
  std::optional<float> neutral_value;
  uint16_t tick_count = 0;

  [[nodiscard]] constexpr bool is_fluid() const noexcept { return slider_style == NV_SLIDER_STYLE_FLUID; }

  friend bool operator==(const SliderEntry&, const SliderEntry&) = default;
};

/// Resolved fallback/fluid paint geometry matching `nativeview-slider-skia`.
struct SliderGeometry {
  bool draw_inactive = false;
  float inactive_x = 0.0f, inactive_y = 0.0f, inactive_w = 0.0f, inactive_h = 0.0f;
  bool draw_fill = false;
  float fill_x = 0.0f, fill_y = 0.0f, fill_w = 0.0f, fill_h = 0.0f;
  /// Full track bounds used for clipping fluid fills and positioning tick marks.
  float track_x = 0.0f, track_y = 0.0f, track_w = 0.0f, track_h = 0.0f;
  float rail_radius = 0.0f;
  float tick_radius = 0.0f;
  bool draw_thumb = true;
  float thumb_cx = 0.0f, thumb_cy = 0.0f, thumb_r = 0.0f;
  bool draw_thumb_border = false;
  host::Rgba track_color{};
  host::Rgba fill_color{};
  host::Rgba thumb_color{};
  host::Rgba thumb_border_color{};
  host::Rgba tick_color{};
};

/// Returns the `(cx, cy)` center of tick `index` within `rendered_count` (defaulting to
/// `min(entry.tick_count, policy_max_rendered_ticks())`) evenly spaced ticks along `g`'s track.
[[nodiscard]] inline std::pair<float, float> slider_tick_center(const SliderEntry& entry, const SliderGeometry& g,
                                                                uint16_t index,
                                                                uint16_t rendered_count = 0u) noexcept {
  const uint16_t total =
      rendered_count >= 2u ? rendered_count : std::min(entry.tick_count, policy_max_rendered_ticks());
  const float tf = slider_tick_fraction(index, total);
  if (entry.vertical) {
    const float inset = entry.is_fluid() ? std::min(g.rail_radius, g.track_h * 0.5f) : 0.0f;
    const float usable = std::max(0.0f, g.track_h - inset * 2.0f);
    const float cy = g.track_y + inset + usable * (1.0f - tf);
    return {g.track_x + g.track_w * 0.5f, cy};
  }
  const float inset = entry.is_fluid() ? std::min(g.rail_radius, g.track_w * 0.5f) : 0.0f;
  const float usable = std::max(0.0f, g.track_w - inset * 2.0f);
  const float eff_tf = entry.rtl ? (1.0f - tf) : tf;
  const float cx = g.track_x + inset + usable * eff_tf;
  return {cx, g.track_y + g.track_h * 0.5f};
}

[[nodiscard]] inline std::optional<SliderGeometry> compute_slider_geometry(const SliderEntry& entry, float w, float h,
                                                                           float active_t = 0.0f,
                                                                           float stretch_px = 0.0f) noexcept {
  if (entry.defer_to_children || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return std::nullopt;
  }
  const float alpha_scale = (entry.disabled && !entry.has_explicit_opacity) ? 0.5f : 1.0f;
  const float frac = slider_fraction(entry.value, entry.min, entry.max);
  const std::optional<float> neutral_frac = slider_neutral_fraction(entry.neutral_value, entry.min, entry.max);
  const auto [fill_f0, fill_f1] = slider_fill_span(frac, neutral_frac);

  SliderGeometry g{};
  g.track_color = host::scale_rgba_alpha(policy_track_color(), alpha_scale);
  g.fill_color = host::scale_rgba_alpha(entry.tint.value_or(policy_fill_color()), alpha_scale);
  g.thumb_color = host::scale_rgba_alpha(policy_thumb_color(), alpha_scale);
  g.thumb_border_color = host::scale_rgba_alpha(policy_thumb_border_color(), alpha_scale);
  g.tick_color = host::scale_rgba_alpha(policy_thumb_border_color(), alpha_scale);

  if (entry.is_fluid()) {
    g.track_color = host::scale_rgba_alpha(entry.visual_background.value_or(policy_track_color()), alpha_scale);
    const float limit = policy_fluid_stretch_limit_px();
    const float stretch = std::isfinite(stretch_px) ? std::clamp(stretch_px, -limit, limit) : 0.0f;
    const float stretch_ratio = limit > 0.0f ? (stretch / limit) : 0.0f;
    const float raw_thick = fluid_track_thickness(
        policy_fluid_rest_thickness_px(), policy_fluid_expanded_thickness_px(), active_t, stretch_ratio);

    g.draw_thumb = false;
    g.draw_thumb_border = false;
    g.thumb_r = 0.0f;

    if (entry.vertical) {
      // Vertical sliders are always bottom=min, top=max regardless of RTL.
      // `stretch < 0` pulls bottom downward (`track_y = 0, track_h = h + |stretch|`);
      // `stretch > 0` pulls top upward (`track_y = -stretch, track_h = h + stretch`).
      const float rail_thick = std::min(raw_thick, w);
      const float track_x = (w - rail_thick) * 0.5f;
      const float track_y = stretch > 0.0f ? -stretch : 0.0f;
      const float track_h = h + std::fabs(stretch);

      g.rail_radius = rail_thick * 0.5f;
      g.tick_radius = std::min(policy_tick_diameter_px(), rail_thick) * 0.5f;
      g.track_x = track_x;
      g.track_y = track_y;
      g.track_w = rail_thick;
      g.track_h = track_h;

      g.draw_inactive = rail_thick > 0.0f && track_h > 0.0f;
      g.inactive_x = track_x;
      g.inactive_y = track_y;
      g.inactive_w = rail_thick;
      g.inactive_h = track_h;

      const float start_y = track_y + track_h * (1.0f - fill_f1);
      const float end_y = track_y + track_h * (1.0f - fill_f0);
      const float fill_h = std::max(0.0f, end_y - start_y);
      g.draw_fill = fill_h > 0.0f && rail_thick > 0.0f;
      g.fill_x = track_x;
      g.fill_y = start_y;
      g.fill_w = rail_thick;
      g.fill_h = fill_h;
      g.thumb_cx = w * 0.5f;
      g.thumb_cy = track_y + track_h * (1.0f - frac);
    } else {
      const float rail_thick = std::min(raw_thick, h);
      const float dx = entry.rtl ? -stretch : stretch;
      const float track_x = dx < 0.0f ? dx : 0.0f;
      const float track_w = w + std::fabs(dx);
      const float track_y = (h - rail_thick) * 0.5f;

      g.rail_radius = rail_thick * 0.5f;
      g.tick_radius = std::min(policy_tick_diameter_px(), rail_thick) * 0.5f;
      g.track_x = track_x;
      g.track_y = track_y;
      g.track_w = track_w;
      g.track_h = rail_thick;

      g.draw_inactive = track_w > 0.0f && rail_thick > 0.0f;
      g.inactive_x = track_x;
      g.inactive_y = track_y;
      g.inactive_w = track_w;
      g.inactive_h = rail_thick;

      const float start_x = entry.rtl ? (track_x + track_w * (1.0f - fill_f1)) : (track_x + track_w * fill_f0);
      const float end_x = entry.rtl ? (track_x + track_w * (1.0f - fill_f0)) : (track_x + track_w * fill_f1);
      const float fill_w = std::max(0.0f, end_x - start_x);
      g.draw_fill = fill_w > 0.0f && rail_thick > 0.0f;
      g.fill_x = start_x;
      g.fill_y = track_y;
      g.fill_w = fill_w;
      g.fill_h = rail_thick;
      g.thumb_cx = entry.rtl ? (track_x + track_w * (1.0f - frac)) : (track_x + track_w * frac);
      g.thumb_cy = h * 0.5f;
    }
    return g;
  }

  const float thumb_d = std::min({policy_thumb_diameter_px(), w, h});
  const float thumb_r = thumb_d * 0.5f;
  const float rail_thick = std::min(policy_rail_thickness_px(), thumb_d);

  g.rail_radius = rail_thick * 0.5f;
  g.tick_radius = std::min(policy_tick_diameter_px(), std::max(rail_thick, 2.0f)) * 0.5f;
  g.draw_thumb = true;
  g.thumb_r = thumb_r;
  g.draw_thumb_border = thumb_r > 2.0f;

  if (entry.vertical) {
    // Vertical sliders are always bottom=min, top=max regardless of RTL.
    const float cx = w * 0.5f;
    const float rail_x = cx - rail_thick * 0.5f;
    const float travel = std::max(h - thumb_d, 0.0f);
    const float cy = travel > 0.0f ? (thumb_r + travel * (1.0f - frac)) : (h * 0.5f);
    const float rail_start = thumb_r;
    const float rail_end = h - thumb_r;

    g.track_x = rail_x;
    g.track_y = rail_start;
    g.track_w = rail_thick;
    g.track_h = std::max(0.0f, rail_end - rail_start);

    if (neutral_frac.has_value()) {
      g.draw_inactive = !entry.has_explicit_bg && g.track_h > 0.0f;
      g.inactive_x = rail_x;
      g.inactive_y = rail_start;
      g.inactive_w = rail_thick;
      g.inactive_h = g.track_h;

      const float fill_top = rail_start + travel * (1.0f - fill_f1);
      const float fill_bot = rail_start + travel * (1.0f - fill_f0);
      const float fill_h = std::max(0.0f, fill_bot - fill_top);
      g.draw_fill = fill_h > 0.0f;
      g.fill_x = rail_x;
      g.fill_y = fill_top;
      g.fill_w = rail_thick;
      g.fill_h = fill_h;
    } else {
      const float inactive_h = std::max(0.0f, cy - rail_start);
      g.draw_inactive = !entry.has_explicit_bg && inactive_h > 0.0f;
      g.inactive_x = rail_x;
      g.inactive_y = rail_start;
      g.inactive_w = rail_thick;
      g.inactive_h = inactive_h;

      const float fill_h = std::max(0.0f, rail_end - cy);
      g.draw_fill = fill_h > 0.0f;
      g.fill_x = rail_x;
      g.fill_y = cy;
      g.fill_w = rail_thick;
      g.fill_h = fill_h;
    }
    g.thumb_cx = cx;
    g.thumb_cy = cy;
  } else {
    const float cy = h * 0.5f;
    const float rail_y = cy - rail_thick * 0.5f;
    const float travel = std::max(w - thumb_d, 0.0f);
    const float rail_start = thumb_r;
    const float rail_end = w - thumb_r;
    const float eff_frac = entry.rtl ? (1.0f - frac) : frac;
    const float cx = travel > 0.0f ? (thumb_r + travel * eff_frac) : (w * 0.5f);

    g.track_x = rail_start;
    g.track_y = rail_y;
    g.track_w = std::max(0.0f, rail_end - rail_start);
    g.track_h = rail_thick;

    if (neutral_frac.has_value()) {
      g.draw_inactive = !entry.has_explicit_bg && g.track_w > 0.0f;
      g.inactive_x = rail_start;
      g.inactive_y = rail_y;
      g.inactive_w = g.track_w;
      g.inactive_h = rail_thick;

      const float start_x = entry.rtl ? (rail_start + travel * (1.0f - fill_f1)) : (rail_start + travel * fill_f0);
      const float end_x = entry.rtl ? (rail_start + travel * (1.0f - fill_f0)) : (rail_start + travel * fill_f1);
      const float fill_w = std::max(0.0f, end_x - start_x);
      g.draw_fill = fill_w > 0.0f;
      g.fill_x = start_x;
      g.fill_y = rail_y;
      g.fill_w = fill_w;
      g.fill_h = rail_thick;
    } else if (entry.rtl) {
      const float inactive_w = std::max(0.0f, cx - rail_start);
      g.draw_inactive = !entry.has_explicit_bg && inactive_w > 0.0f;
      g.inactive_x = rail_start;
      g.inactive_y = rail_y;
      g.inactive_w = inactive_w;
      g.inactive_h = rail_thick;

      const float fill_w = std::max(0.0f, rail_end - cx);
      g.draw_fill = fill_w > 0.0f;
      g.fill_x = cx;
      g.fill_y = rail_y;
      g.fill_w = fill_w;
      g.fill_h = rail_thick;
    } else {
      const float inactive_w = std::max(0.0f, rail_end - cx);
      g.draw_inactive = !entry.has_explicit_bg && inactive_w > 0.0f;
      g.inactive_x = cx;
      g.inactive_y = rail_y;
      g.inactive_w = inactive_w;
      g.inactive_h = rail_thick;

      const float fill_w = std::max(0.0f, cx - rail_start);
      g.draw_fill = fill_w > 0.0f;
      g.fill_x = rail_start;
      g.fill_y = rail_y;
      g.fill_w = fill_w;
      g.fill_h = rail_thick;
    }
    g.thumb_cx = cx;
    g.thumb_cy = cy;
  }
  return g;
}

/// Fully resolved state and style overrides for one `nv.slider` node.
struct SliderResolvedState {
  float value = 0.0f;
  float min = 0.0f;
  float max = 100.0f;
  float step = 0.0f;
  bool disabled = false;
  bool core_disabled = false;
  bool vertical = false;
  bool rtl = false;
  std::string label;
  std::optional<host::Rgba> tint;
  uint32_t slider_style = NV_SLIDER_STYLE_DEFAULT;
  std::optional<float> neutral_value;
  uint16_t tick_count = 0;
  bool snap_to_ticks = false;
  bool has_visual_children = false;
  host::ControlStyleOverrides style;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] constexpr bool is_fluid() const noexcept { return slider_style == NV_SLIDER_STYLE_FLUID; }
  [[nodiscard]] std::pair<float, float> normalized_bounds() const noexcept {
    return normalize_slider_bounds(min, max);
  }
  [[nodiscard]] bool has_degenerate_range() const noexcept {
    const auto [lo, hi] = normalized_bounds();
    return hi <= lo;
  }
  [[nodiscard]] float quantize(float raw) const noexcept {
    return quantize_slider_ticks(raw, min, max, step, tick_count, snap_to_ticks);
  }
  [[nodiscard]] float quantized_value() const noexcept { return quantize(value); }
  [[nodiscard]] float fraction() const noexcept { return slider_fraction(quantized_value(), min, max); }
  [[nodiscard]] float from_fraction(float raw_frac) const noexcept {
    const auto [lo, hi] = normalized_bounds();
    if (hi <= lo) return lo;
    const double f = std::isfinite(raw_frac) ? std::clamp(static_cast<double>(raw_frac), 0.0, 1.0) : 0.0;
    const double lo64 = static_cast<double>(lo);
    const double hi64 = static_cast<double>(hi);
    const double span = hi64 - lo64;
    const double raw = std::isfinite(span) ? (lo64 + f * span) : (lo64 * (1.0 - f) + hi64 * f);
    return quantize(static_cast<float>(raw));
  }
  [[nodiscard]] int to_int_pos(int range = kSliderIntRange) const noexcept {
    return slider_value_to_int(quantized_value(), min, max, range);
  }
  [[nodiscard]] float from_int_pos(int pos, int range = kSliderIntRange) const noexcept {
    const auto [lo, hi] = normalized_bounds();
    if (range <= 0 || hi <= lo) return lo;
    return from_fraction(static_cast<float>(static_cast<double>(pos) / static_cast<double>(range)));
  }
  [[nodiscard]] float effective_step() const noexcept {
    if (snap_to_ticks && tick_count >= 2) {
      const auto [lo, hi] = normalized_bounds();
      const double span = static_cast<double>(hi) - static_cast<double>(lo);
      if (std::isfinite(span) && span > 0.0) {
        return static_cast<float>(span / static_cast<double>(tick_count - 1));
      }
    }
    return step;
  }
  [[nodiscard]] int int_single_step(int range = kSliderIntRange) const noexcept {
    return slider_int_single_step(min, max, effective_step(), range);
  }
  [[nodiscard]] int int_page_step(int range = kSliderIntRange) const noexcept {
    return slider_int_page_step(min, max, effective_step(), range);
  }

  [[nodiscard]] SliderEntry to_paint_entry() const noexcept {
    const auto [lo, hi] = normalized_bounds();
    return SliderEntry{
        quantized_value(),
        lo,
        hi,
        effective_disabled(),
        vertical,
        rtl,
        tint,
        style.visual_background,
        style.visual_background.has_value(),
        style.has_explicit_opacity,
        has_visual_children,
        slider_style,
        neutral_value,
        tick_count,
    };
  }

  friend bool operator==(const SliderResolvedState&, const SliderResolvedState&) = default;
};

/// Resolves one `nv.slider` node's fields, ancestor disabled state, `Visual`/`Typography`
/// overrides, and `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_slider_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                               const host::TableReader& slider_table, uint32_t node_index,
                                               SliderResolvedState& out) {
  const std::optional<uint32_t> row_idx = slider_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&slider_table, *row_idx, &NV_TABLE_SLIDER_DESC);
  out = SliderResolvedState{};
  out.value = r.f32(NV_TABLE_SLIDER_VALUE);
  out.min = r.f32(NV_TABLE_SLIDER_MIN);
  out.max = r.f32(NV_TABLE_SLIDER_MAX);
  out.step = r.f32(NV_TABLE_SLIDER_STEP);
  out.disabled = r.boolean(NV_TABLE_SLIDER_DISABLED);
  out.vertical = r.boolean(NV_TABLE_SLIDER_VERTICAL);
  out.rtl = scene.is_rtl(node_index);
  out.label.assign(r.str(NV_TABLE_SLIDER_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_SLIDER_TINT);
  out.slider_style = r.opt_u32(NV_TABLE_SLIDER_STYLE).value_or(NV_SLIDER_STYLE_DEFAULT);
  out.neutral_value = r.opt_f32(NV_TABLE_SLIDER_NEUTRAL_VALUE);
  out.tick_count = static_cast<uint16_t>(r.opt_u32(NV_TABLE_SLIDER_TICK_COUNT).value_or(0u));
  out.snap_to_ticks = r.boolean(NV_TABLE_SLIDER_SNAP_TO_TICKS);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Result of sampling a pointer coordinate along a fluid slider's primary axis.
struct FluidPointerSample {
  float value = 0.0f;
  float stretch_px = 0.0f;
};

/// Maps a local pointer coordinate `(local_x, local_y)` inside a `(w, h)` fluid slider into a
/// quantized value and signed rubber-band edge stretch in logical px (`< 0` past min, `> 0` past max).
[[nodiscard]] inline FluidPointerSample sample_fluid_pointer(const SliderResolvedState& state, float local_x,
                                                             float local_y, float w, float h) noexcept {
  const float axis_len = state.vertical ? h : w;
  if (!std::isfinite(axis_len) || axis_len <= 0.0f) {
    return {state.quantized_value(), 0.0f};
  }
  const float coord = state.vertical ? local_y : local_x;
  if (!std::isfinite(coord)) return {state.quantized_value(), 0.0f};
  const float raw_frac = (state.vertical || state.rtl) ? (1.0f - coord / axis_len) : (coord / axis_len);
  float overscroll_px = 0.0f;
  if (raw_frac < 0.0f) {
    overscroll_px = raw_frac * axis_len;
  } else if (raw_frac > 1.0f) {
    overscroll_px = (raw_frac - 1.0f) * axis_len;
  }
  return {
      state.from_fraction(raw_frac),
      rubber_band_stretch(overscroll_px, policy_fluid_stretch_limit_px()),
  };
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.slider`:
///   bit 0 = `has_visual_children` (`0` = native slider control, `1` = child-deferral container).
///   bit 1 = `is_fluid` (`1` when `SliderStyle::Fluid` and no visual children).
[[nodiscard]] inline uint16_t slider_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  if (host::has_visual_children(scene, node_index)) return 1u;
  if (const auto tbl = scene.find_table(host::Key64{NV_TABLE_SLIDER_KEY})) {
    if (const auto row_idx = tbl->row_of_node(node_index)) {
      const host::RowRef r(&*tbl, *row_idx, &NV_TABLE_SLIDER_DESC);
      if (r.opt_u32(NV_TABLE_SLIDER_STYLE).value_or(NV_SLIDER_STYLE_DEFAULT) == NV_SLIDER_STYLE_FLUID) return 2u;
    }
  }
  return 0u;
}

/// Per-node snapshot cache for `nv.slider` fallback `PaintComponent` adapters (Windows D2D).
using SliderPaintState = host::ResolvedPaintState<SliderResolvedState, SliderEntry, resolve_slider_state>;

}  // namespace nv::slider
