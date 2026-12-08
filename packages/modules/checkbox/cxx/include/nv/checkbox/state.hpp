// Shared C++20 `nv.checkbox` state decoder, policy projection, and fallback paint geometry for
// desktop native leaves (GTK4 `GtkCheckButton`, Qt Widgets `QCheckBox` / Quick `QQuickPaintedItem`,
// Windows Win32 `BUTTON` `BS_3STATE` / Direct2D fallback).
//
// Zero hand-copied constants: every default dimension and color comes directly from generated
// `nv_checkbox_policy.generated.h` (`CHECKBOX_POLICY`).
#pragma once

#include <nv/checkbox/nv_checkbox_policy.generated.h>
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/nv_checkbox_values.generated.h>

#include <nv/host/component_registry.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <unordered_map>

namespace nv::checkbox {

[[nodiscard]] constexpr uint8_t clamp_checkbox_state(uint8_t state) noexcept {
  return state <= NV_CHECKBOX_STATE_INDETERMINATE ? state : static_cast<uint8_t>(NV_CHECKBOX_STATE_UNCHECKED);
}

[[nodiscard]] constexpr float policy_box_size_px() noexcept { return static_cast<float>(NV_CHECKBOX_BOX_SIZE_PX); }
[[nodiscard]] constexpr float policy_radius_px() noexcept { return static_cast<float>(NV_CHECKBOX_RADIUS_PX); }
[[nodiscard]] constexpr float policy_border_px() noexcept { return static_cast<float>(NV_CHECKBOX_BORDER_PX); }

[[nodiscard]] constexpr host::Rgba policy_accent_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_CHECKBOX_ACCENT_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_border_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_CHECKBOX_BORDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_check_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_CHECKBOX_CHECK_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_fill_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_CHECKBOX_FILL_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_disabled_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_CHECKBOX_DISABLED_RGBA)};
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `CheckboxMeasureHook`.
[[nodiscard]] inline bool measure_checkbox_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                                float box_size = policy_box_size_px()) noexcept {
  return host::leaf_measure_fixed_box(input, box_size, box_size, out_w, out_h);
}

/// Maps `CheckboxState` to core `NV_ARIA_TRI_STATE_*` (`FALSE`, `TRUE`, `MIXED`).
[[nodiscard]] constexpr uint8_t checkbox_state_to_aria(uint8_t state) noexcept {
  switch (clamp_checkbox_state(state)) {
    case NV_CHECKBOX_STATE_CHECKED: return static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE);
    case NV_CHECKBOX_STATE_INDETERMINATE: return static_cast<uint8_t>(NV_ARIA_TRI_STATE_MIXED);
    default: return static_cast<uint8_t>(NV_ARIA_TRI_STATE_FALSE);
  }
}

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D fallback painters.
struct CheckboxEntry {
  uint8_t state = static_cast<uint8_t>(NV_CHECKBOX_STATE_UNCHECKED);
  bool disabled = false;
  std::optional<host::Rgba> tint;
  std::optional<float> border_radius;
  bool has_explicit_bg = false;
  bool has_explicit_border = false;
  bool has_explicit_opacity = false;
  bool defer_to_children = false;

  friend bool operator==(const CheckboxEntry&, const CheckboxEntry&) = default;
};

/// Resolved fallback paint geometry matching `nativeview-checkbox-skia`.
struct CheckboxGeometry {
  float box_x = 0.0f;
  float box_y = 0.0f;
  float box_size = 0.0f;
  float radius = 0.0f;
  bool active = false;
  bool is_checked = false;
  bool draw_fill = false;
  bool draw_border = false;
  float border_width = 0.0f;
  float glyph_stroke_width = 0.0f;
  host::Rgba fill_color{};
  host::Rgba border_color{};
  host::Rgba glyph_color{};
  float p0x = 0.0f, p0y = 0.0f;
  float p1x = 0.0f, p1y = 0.0f;
  float p2x = 0.0f, p2y = 0.0f;
};

[[nodiscard]] inline std::optional<CheckboxGeometry> compute_checkbox_geometry(const CheckboxEntry& entry, float w,
                                                                               float h) noexcept {
  if (entry.defer_to_children || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return std::nullopt;
  }
  const float box_sz = std::min(w, h);
  if (box_sz <= 0.0f) return std::nullopt;

  const float ox = (w - box_sz) * 0.5f;
  const float oy = (h - box_sz) * 0.5f;
  const float radius = std::min(entry.border_radius.value_or(policy_radius_px()), box_sz * 0.5f);
  const float alpha_scale = (entry.disabled && !entry.has_explicit_opacity) ? 0.5f : 1.0f;
  const uint8_t st = clamp_checkbox_state(entry.state);
  const bool active = st != NV_CHECKBOX_STATE_UNCHECKED;

  CheckboxGeometry g{};
  g.box_x = ox;
  g.box_y = oy;
  g.box_size = box_sz;
  g.radius = radius;
  g.active = active;
  g.is_checked = (st == NV_CHECKBOX_STATE_CHECKED);

  if (active) {
    g.draw_fill = !entry.has_explicit_bg;
    g.fill_color = host::scale_rgba_alpha(entry.tint.value_or(policy_accent_color()), alpha_scale);
    g.glyph_stroke_width = std::clamp(box_sz * 0.12f, 1.5f, 3.0f);
    g.glyph_color = host::scale_rgba_alpha(policy_check_color(), alpha_scale);
    if (g.is_checked) {
      g.p0x = ox + box_sz * 0.24f;
      g.p0y = oy + box_sz * 0.52f;
      g.p1x = ox + box_sz * 0.43f;
      g.p1y = oy + box_sz * 0.72f;
      g.p2x = ox + box_sz * 0.77f;
      g.p2y = oy + box_sz * 0.30f;
    } else {
      g.p0x = ox + box_sz * 0.25f;
      g.p0y = oy + box_sz * 0.50f;
      g.p1x = ox + box_sz * 0.75f;
      g.p1y = oy + box_sz * 0.50f;
    }
  } else {
    const host::Rgba bg = policy_fill_color();
    g.draw_fill = !entry.has_explicit_bg && bg.a() > 0u;
    g.fill_color = host::scale_rgba_alpha(bg, alpha_scale);
    g.draw_border = !entry.has_explicit_border;
    g.border_width = std::min(policy_border_px(), box_sz * 0.25f);
    g.border_color = host::scale_rgba_alpha(policy_border_color(), alpha_scale);
  }
  return g;
}

/// Fully resolved state and style overrides for one `nv.checkbox` node.
struct CheckboxResolvedState {
  uint8_t state = static_cast<uint8_t>(NV_CHECKBOX_STATE_UNCHECKED);
  bool disabled = false;
  bool core_disabled = false;
  std::string label;
  std::optional<host::Rgba> tint;
  bool rtl = false;
  bool has_visual_children = false;
  host::ControlStyleOverrides style;

  [[nodiscard]] constexpr bool is_checked() const noexcept { return state == NV_CHECKBOX_STATE_CHECKED; }
  [[nodiscard]] constexpr bool is_indeterminate() const noexcept { return state == NV_CHECKBOX_STATE_INDETERMINATE; }
  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] constexpr uint8_t aria_checked() const noexcept { return checkbox_state_to_aria(state); }

  [[nodiscard]] constexpr CheckboxEntry to_paint_entry() const noexcept {
    return CheckboxEntry{
        state,
        effective_disabled(),
        tint,
        style.visual_border_radius,
        style.visual_background.has_value(),
        style.has_visual_border(),
        style.has_explicit_opacity,
        has_visual_children,
    };
  }

  friend bool operator==(const CheckboxResolvedState&, const CheckboxResolvedState&) = default;
};

/// Resolves one `nv.checkbox` node's fields, ancestor disabled state, `Visual`/`Typography`
/// overrides, and `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_checkbox_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                                 const host::TableReader& checkbox_table, uint32_t node_index,
                                                 CheckboxResolvedState& out) {
  const std::optional<uint32_t> row_idx = checkbox_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&checkbox_table, *row_idx, &NV_TABLE_CHECKBOX_DESC);
  out = CheckboxResolvedState{};
  out.state = clamp_checkbox_state(static_cast<uint8_t>(r.bits(NV_TABLE_CHECKBOX_STATE)));
  out.disabled = r.boolean(NV_TABLE_CHECKBOX_DISABLED);
  out.label.assign(r.str(NV_TABLE_CHECKBOX_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_CHECKBOX_TINT);
  out.rtl = scene.is_rtl(node_index);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.checkbox`:
///   bit 0 = `has_visual_children` (`0` = native checkbox control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t checkbox_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

/// Per-node snapshot cache for `nv.checkbox` fallback `PaintComponent` adapters (Windows D2D).
using CheckboxPaintState = host::ResolvedPaintState<CheckboxResolvedState, CheckboxEntry, resolve_checkbox_state>;

}  // namespace nv::checkbox
