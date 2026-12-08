// Shared C++20 `nv.toggle` state decoder and style override reader for desktop native leaves
// (GTK4 `GtkSwitch`, Qt Widgets `QCheckBox` / Quick `QQuickPaintedItem`, Windows `BUTTON` / D2D).
#pragma once

#include <nv/toggle/nv_toggle_policy.generated.h>
#include <nv/toggle/paint_state.hpp>

#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/text_style.hpp>

#include <cmath>
#include <cstdint>
#include <optional>
#include <string>

namespace nv::toggle {

[[nodiscard]] constexpr float policy_capsule_width_px() noexcept {
  return static_cast<float>(NV_TOGGLE_CAPSULE_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_capsule_height_px() noexcept {
  return static_cast<float>(NV_TOGGLE_CAPSULE_HEIGHT_PX);
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `ToggleMeasureHook`.
[[nodiscard]] inline bool measure_toggle_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                              float box_w = policy_capsule_width_px(),
                                              float box_h = policy_capsule_height_px()) noexcept {
  return host::leaf_measure_fixed_box(input, box_w, box_h, out_w, out_h);
}

/// Fully resolved state and style overrides for one `nv.toggle` node.
struct ToggleResolvedState {
  bool checked = false;
  bool disabled = false;
  bool core_disabled = false;
  std::string label;
  std::optional<host::Rgba> tint;
  bool has_visual_children = false;

  std::optional<host::Rgba> visual_background;
  std::optional<host::Rgba> visual_border_color;
  std::optional<float> visual_border_width;
  std::optional<float> visual_border_radius;

  std::optional<host::Rgba> text_color;
  std::optional<float> font_size;
  std::optional<uint16_t> font_weight;
  std::string font_family;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] constexpr bool has_visual_border() const noexcept {
    return visual_border_width.has_value() && *visual_border_width > 0.0f && visual_border_color.has_value() &&
           visual_border_color->a() > 0u;
  }

  [[nodiscard]] constexpr ToggleEntry to_paint_entry() const noexcept {
    return ToggleEntry{checked, effective_disabled(), tint, has_visual_children};
  }

  friend bool operator==(const ToggleResolvedState&, const ToggleResolvedState&) = default;
};

/// Resolves one `nv.toggle` node's fields, ancestor disabled state, `Visual`/`Typography`
/// overrides, and `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_toggle_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                               const host::TableReader& toggle_table, uint32_t node_index,
                                               ToggleResolvedState& out) {
  const std::optional<uint32_t> row_idx = toggle_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&toggle_table, *row_idx, &NV_TABLE_TOGGLE_DESC);
  out = ToggleResolvedState{};
  out.checked = r.boolean(NV_TABLE_TOGGLE_CHECKED);
  out.disabled = r.boolean(NV_TABLE_TOGGLE_DISABLED);
  out.label.assign(r.str(NV_TABLE_TOGGLE_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_TOGGLE_TINT);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);

  if (const NvNodeRow* node_row = scene.row(node_index)) {
    if (const host::RowRef vr = tables.visual.at(node_index, *node_row); vr.present()) {
      const host::Rgba bg{vr.bits(NV_TABLE_VISUAL_BACKGROUND)};
      if (bg.a() > 0u) out.visual_background = bg;

      const host::Rgba bc{vr.bits(NV_TABLE_VISUAL_BORDER_COLOR)};
      if (bc.a() > 0u) out.visual_border_color = bc;

      const float bw = vr.f32(NV_TABLE_VISUAL_BORDER_WIDTH);
      if (std::isfinite(bw) && bw > 0.0f) out.visual_border_width = bw;

      const float br = vr.f32(NV_TABLE_VISUAL_BORDER_RADIUS);
      if (std::isfinite(br) && br > 0.0f) out.visual_border_radius = br;
    }

    if (const host::RowRef tr = tables.typography.at(node_index, *node_row); tr.present()) {
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_COLOR)) {
        out.text_color = host::Rgba{tr.bits(NV_TABLE_TYPOGRAPHY_COLOR)};
      }
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_SIZE)) {
        const float sz = tr.f32(NV_TABLE_TYPOGRAPHY_FONT_SIZE);
        if (std::isfinite(sz) && sz > 0.0f) out.font_size = sz;
      }
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT)) {
        const uint32_t fw = tr.bits(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT);
        if (fw > 0u) out.font_weight = static_cast<uint16_t>(fw);
      }
    }
  }

  out.font_family.assign(host::resolve_inherited_text_style(scene, tables.typography, node_index).font_family);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.toggle`:
///   bit 0 = `has_visual_children` (`0` = native control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t toggle_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

}  // namespace nv::toggle
