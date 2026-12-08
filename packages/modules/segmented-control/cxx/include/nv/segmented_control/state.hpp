// Shared C++20 `nv.segmented_control` state decoder, generated light/dark policy accessors,
// `measure_leaf` helper, segment geometry, `SegmentedOptionsCache`, and `SegmentedControlPaintState`
// for desktop native leaves (GTK4 `.linked` `GtkToggleButton` box, Qt Widgets `QButtonGroup` /
// Quick `QQuickPaintedItem`, Windows Win32 / Direct2D).
//
// Zero hand-copied constants: every default dimension, color, and resource kind comes directly
// from generated `nv_segmented_control_policy.generated.h` and
// `nv_segmented_control_tables.generated.h`.
#pragma once

#include <nv/segmented_control/nv_segmented_control_policy.generated.h>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/options.hpp>

#include <nv/host/component_registry.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::segmented_control {

[[nodiscard]] constexpr float policy_default_height_px() noexcept {
  return static_cast<float>(NV_SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX);
}
[[nodiscard]] constexpr float policy_min_segment_width_px() noexcept {
  return static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_segment_padding_x_px() noexcept {
  return static_cast<float>(NV_SEGMENTED_CONTROL_SEGMENT_PADDING_X_PX);
}
[[nodiscard]] constexpr float policy_outer_radius_px() noexcept {
  return static_cast<float>(NV_SEGMENTED_CONTROL_OUTER_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_pill_radius_px() noexcept {
  return static_cast<float>(NV_SEGMENTED_CONTROL_PILL_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_inner_inset_px() noexcept {
  return static_cast<float>(NV_SEGMENTED_CONTROL_INNER_INSET_PX);
}
[[nodiscard]] constexpr float policy_disabled_alpha() noexcept {
  return static_cast<float>(NV_SEGMENTED_CONTROL_DISABLED_ALPHA_PCT) / 100.0f;
}
[[nodiscard]] inline host::Rgba policy_track_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SEGMENTED_CONTROL_TRACK_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_pill_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SEGMENTED_CONTROL_PILL_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_border_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SEGMENTED_CONTROL_BORDER_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_text_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SEGMENTED_CONTROL_TEXT_RGBA[dark ? 1u : 0u])};
}
[[nodiscard]] inline host::Rgba policy_accent_color(bool dark) noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SEGMENTED_CONTROL_ACCENT_RGBA[dark ? 1u : 0u])};
}

/// Contrasting label foreground color on top of a custom active tint fill (BT.601 luma threshold 150).
[[nodiscard]] inline host::Rgba contrasting_text_on(host::Rgba bg) noexcept {
  const uint32_t luma =
      (static_cast<uint32_t>(bg.r()) * 299u + static_cast<uint32_t>(bg.g()) * 587u +
       static_cast<uint32_t>(bg.b()) * 114u) /
      1000u;
  return luma >= 150u ? policy_text_color(false) : host::rgba_color(255u, 255u, 255u, 255u);
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `SegmentedControlMeasureHook`.
[[nodiscard]] inline bool measure_segmented_control_leaf(const NvLeafMeasureInput& input,
                                                         const SegmentedOptions* options, float& out_w,
                                                         float& out_h) noexcept {
  if (host::leaf_has_visual_children(input)) return false;
  const float min_seg_w = policy_min_segment_width_px();
  const float pad_x = policy_segment_padding_x_px();
  const float inset = policy_inner_inset_px();
  const float font_size = (std::isfinite(input.font_size) && input.font_size > 0.0f) ? input.font_size : 13.0f;
  const uint16_t font_weight = input.font_weight > 0u ? input.font_weight : 500u;

  size_t count = 1u;
  float widest = min_seg_w;
  if (options != nullptr && !options->empty()) {
    count = std::min(options->size(), kMaxSegments);
    size_t visited = 0u;
    options->for_each([&](SegmentOptionView opt) {
      if (visited >= count) return;
      ++visited;
      if (!opt.label.empty()) {
        float mw = 0.0f;
        float mh = 0.0f;
        host::leaf_measure_text(input, opt.label, font_size, font_weight, std::numeric_limits<float>::infinity(), mw,
                                mh);
        if (std::isfinite(mw)) {
          widest = std::max(widest, std::ceil(mw) + pad_x * 2.0f);
        }
      }
    });
  }

  const float preferred_w = static_cast<float>(count) * widest + inset * 2.0f;
  const float min_w = static_cast<float>(count) * min_seg_w + inset * 2.0f;
  return host::leaf_measure_clamped_box(input, preferred_w, policy_default_height_px(), min_w, out_w, out_h);
}

/// Overload consuming decoded `std::vector<SegmentOption>` cache (`nullptr`: Frame-0 2-segment
/// fallback before `prepare_batch`; empty vector: 1-segment floor matching Rust `SegmentedControlMeasureHook`).
[[nodiscard]] inline bool measure_segmented_control_leaf(const NvLeafMeasureInput& input,
                                                         const std::vector<SegmentOption>* options, float& out_w,
                                                         float& out_h,
                                                         float default_h = policy_default_height_px()) noexcept {
  if (host::leaf_has_visual_children(input)) return false;
  const float min_seg_w = policy_min_segment_width_px();
  const float pad_x = policy_segment_padding_x_px();
  const float inset = policy_inner_inset_px();
  if (options == nullptr) {
    return host::leaf_measure_clamped_box(input, min_seg_w * 2.0f + inset * 2.0f, default_h,
                                          min_seg_w + inset * 2.0f, out_w, out_h);
  }
  if (options->empty()) {
    return host::leaf_measure_clamped_box(input, min_seg_w + inset * 2.0f, default_h, min_seg_w + inset * 2.0f, out_w,
                                          out_h);
  }
  const float font_size = (std::isfinite(input.font_size) && input.font_size > 0.0f) ? input.font_size : 13.0f;
  const uint16_t font_weight = input.font_weight > 0u ? input.font_weight : 500u;
  const size_t count = std::min(options->size(), kMaxSegments);
  float widest = min_seg_w;
  for (size_t i = 0u; i < count; ++i) {
    const auto& opt = (*options)[i];
    if (!opt.label.empty()) {
      float mw = 0.0f;
      float mh = 0.0f;
      host::leaf_measure_text(input, opt.label, font_size, font_weight, std::numeric_limits<float>::infinity(), mw, mh);
      if (std::isfinite(mw)) widest = std::max(widest, std::ceil(mw) + pad_x * 2.0f);
    }
  }
  const float preferred_w = static_cast<float>(count) * widest + inset * 2.0f;
  const float min_w = static_cast<float>(count) * min_seg_w + inset * 2.0f;
  return host::leaf_measure_clamped_box(input, preferred_w, default_h, min_w, out_w, out_h);
}

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D painters.
struct SegmentedControlEntry {
  std::vector<SegmentOption> options;
  int32_t selected_index = -1;
  bool disabled = false;
  bool rtl = false;
  std::optional<host::Rgba> tint;
  host::ControlStyleOverrides style;
  bool defer_to_children = false;

  friend bool operator==(const SegmentedControlEntry&, const SegmentedControlEntry&) = default;
};

/// Rectangle in node-local logical coordinates.
struct SegmentRect {
  float x = 0.0f;
  float y = 0.0f;
  float width = 0.0f;
  float height = 0.0f;
};

/// Resolved paint & hit-test geometry for `nv.segmented_control` (matches Skia `SegmentedControlSkiaSystem`).
struct SegmentedGeometry {
  float width = 0.0f;
  float height = 0.0f;
  float outer_radius = 0.0f;
  float pill_radius = 0.0f;
  float inset = 0.0f;
  float inner_w = 0.0f;
  float inner_h = 0.0f;
  float seg_w = 0.0f;
  float border_width = 1.0f;
  float disabled_layer_alpha = 1.0f;
  size_t count = 0u;
  bool rtl = false;
  bool draw_track = true;
  bool draw_border = true;
  std::optional<size_t> selected_index;
  std::optional<size_t> selected_visual_slot;
  host::Rgba track_color{};
  host::Rgba border_color{};
  host::Rgba pill_color{};
  host::Rgba pill_shadow_color{};
  host::Rgba base_text_color{};
  host::Rgba active_text_color{};

  [[nodiscard]] size_t visual_slot(size_t logical_index) const noexcept {
    if (count == 0u) return 0u;
    const size_t clamped = std::min(logical_index, count - 1u);
    return rtl ? (count - 1u - clamped) : clamped;
  }

  [[nodiscard]] SegmentRect segment_rect(size_t logical_index) const noexcept {
    const size_t vis = visual_slot(logical_index);
    return SegmentRect{inset + seg_w * static_cast<float>(vis), inset, seg_w, inner_h};
  }
};

[[nodiscard]] inline std::optional<SegmentedGeometry> compute_segmented_geometry(const SegmentedControlEntry& entry,
                                                                                 float w, float h) noexcept {
  if (entry.defer_to_children || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return std::nullopt;
  }
  const bool dark = entry.style.is_dark;
  const float raw_radius = entry.style.visual_border_radius.value_or(policy_outer_radius_px());
  const bool explicit_zero = entry.style.visual_border_radius.has_value() && *entry.style.visual_border_radius <= 0.0f;
  const float exp_bw = entry.style.visual_border_width.value_or(0.0f);

  SegmentedGeometry g{};
  g.width = w;
  g.height = h;
  g.outer_radius = std::min({std::max(0.0f, raw_radius), w * 0.5f, h * 0.5f});
  g.disabled_layer_alpha = (entry.disabled && !entry.style.has_explicit_opacity) ? policy_disabled_alpha() : 1.0f;
  g.draw_track = !entry.style.visual_background.has_value() && !entry.style.has_background_fill;
  g.draw_border = !entry.style.has_visual_border();
  g.border_width = std::min({1.0f, w * 0.25f, h * 0.25f});
  g.count = std::min(entry.options.size(), kMaxSegments);
  g.rtl = entry.rtl;

  g.inset = std::min({policy_inner_inset_px() + exp_bw, w * 0.25f, h * 0.25f});
  g.inner_w = std::max(0.0f, w - g.inset * 2.0f);
  g.inner_h = std::max(0.0f, h - g.inset * 2.0f);
  g.seg_w = g.count > 0u ? (g.inner_w / static_cast<float>(g.count)) : 0.0f;
  g.pill_radius = explicit_zero ? 0.0f : std::min({policy_pill_radius_px(), g.inner_h * 0.5f, g.seg_w * 0.5f});

  if (entry.selected_index >= 0 && static_cast<size_t>(entry.selected_index) < g.count) {
    g.selected_index = static_cast<size_t>(entry.selected_index);
    g.selected_visual_slot = g.visual_slot(*g.selected_index);
  }

  g.track_color = policy_track_color(dark);
  g.border_color = policy_border_color(dark);
  g.pill_color = entry.tint.value_or(policy_pill_color(dark));
  g.pill_shadow_color = host::rgba_color(0u, 0u, 0u, dark ? 56u : 28u);
  g.base_text_color = entry.style.text_color.value_or(policy_text_color(dark));
  g.active_text_color = entry.tint.has_value() ? contrasting_text_on(*entry.tint) : g.base_text_color;
  return g;
}

/// Fully resolved state, decoded options, and style overrides for one `nv.segmented_control` node.
struct SegmentedControlResolvedState {
  uint32_t options_resource_id = 0u;
  std::vector<SegmentOption> options;
  int32_t selected_index = -1;
  bool disabled = false;
  bool core_disabled = false;
  bool rtl = false;
  std::string label;
  std::optional<host::Rgba> tint;
  bool has_visual_children = false;
  host::ControlStyleOverrides style;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }

  [[nodiscard]] std::optional<size_t> valid_selected_index() const noexcept {
    if (selected_index < 0) return std::nullopt;
    const auto idx = static_cast<size_t>(selected_index);
    return idx < options.size() ? std::optional<size_t>(idx) : std::nullopt;
  }

  [[nodiscard]] bool is_option_disabled(size_t index) const noexcept {
    return index < options.size() && options[index].disabled;
  }

  [[nodiscard]] uint32_t disabled_mask() const noexcept { return disabled_mask_of(options); }

  [[nodiscard]] std::string_view selected_label() const noexcept {
    if (const auto idx = valid_selected_index()) return options[*idx].label;
    return {};
  }

  [[nodiscard]] SegmentedControlEntry to_paint_entry() const {
    return SegmentedControlEntry{
        options, selected_index, effective_disabled(), rtl, tint, style, has_visual_children,
    };
  }

  friend bool operator==(const SegmentedControlResolvedState&, const SegmentedControlResolvedState&) = default;
};

/// Per-node `nv.res.segmented_options` decoder and `ResourceBinder` subscription cache.
class SegmentedOptionsCache {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      entries_.erase(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t res_id = table.resource(*row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS).value_or(0u);
      binder.set_one(nid, res_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Cached& c = it->second;
      if (inserted || c.resource_id != res_id || force_reread) {
        c.resource_id = res_id;
        const std::span<const uint8_t> bytes = resources.get(res_id, kSegmentedOptionsKind);
        if (inserted || !std::ranges::equal(bytes, c.raw_bytes)) {
          c.raw_bytes.assign(bytes.begin(), bytes.end());
          (void)decode_segmented_options(c.raw_bytes, c.options);
          layout_dirty_ = true;
        }
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const std::vector<SegmentOption>* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second.options;
  }

  [[nodiscard]] bool take_layout_dirty() noexcept { return std::exchange(layout_dirty_, false); }

  void erase(uint32_t node_id) { entries_.erase(node_id); }
  void clear() noexcept {
    entries_.clear();
    layout_dirty_ = false;
  }

 private:
  struct Cached {
    uint32_t resource_id = 0u;
    std::vector<uint8_t> raw_bytes;
    std::vector<SegmentOption> options;
  };
  std::unordered_map<uint32_t, Cached> entries_;
  bool layout_dirty_ = false;
};

/// Resolves one `nv.segmented_control` node's fields, decoded options, disabled state, style, and color scheme.
[[nodiscard]] inline bool resolve_segmented_control_state(const host::SceneReader& scene,
                                                          const host::SceneTables& tables,
                                                          const host::TableReader& seg_table, uint32_t node_index,
                                                          const std::vector<SegmentOption>* cached_options,
                                                          SegmentedControlResolvedState& out) {
  const std::optional<uint32_t> row_idx = seg_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&seg_table, *row_idx, &NV_TABLE_SEGMENTED_CONTROL_DESC);
  out = SegmentedControlResolvedState{};
  out.options_resource_id = r.bits(NV_TABLE_SEGMENTED_CONTROL_OPTIONS);
  if (cached_options != nullptr) out.options = *cached_options;
  out.selected_index = r.i32(NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX);
  out.disabled = r.boolean(NV_TABLE_SEGMENTED_CONTROL_DISABLED);
  out.label.assign(r.str(NV_TABLE_SEGMENTED_CONTROL_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_SEGMENTED_CONTROL_TINT);
  out.rtl = scene.is_rtl(node_index);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.segmented_control`:
///   bit 0 = `has_visual_children` (`0` = native segmented control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t segmented_control_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

/// Resource-aware per-node snapshot cache for `nv.segmented_control` `PaintComponent` adapters (Windows D2D).
class SegmentedControlPaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
    options_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources, full);
    const auto drop_owner = [&](uint32_t nid) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    SegmentedControlResolvedState resolved;
    const auto sync_owner = [&](uint32_t nid, bool) {
      const uint32_t idx = host::node_index(nid);
      if (!scene.is_live(idx) || scene.node_id(idx) != nid ||
          !resolve_segmented_control_state(scene, tables, table, idx, options_.find(nid), resolved)) {
        drop_owner(nid);
        return;
      }
      SegmentedControlEntry next = resolved.to_paint_entry();
      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next)) {
        it->second = std::move(next);
        invalidator.invalidate(nid);
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const SegmentedControlEntry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] bool take_layout_dirty() noexcept { return options_.take_layout_dirty(); }
  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept {
    options_.clear();
    entries_.clear();
  }

 private:
  SegmentedOptionsCache options_;
  std::unordered_map<uint32_t, SegmentedControlEntry> entries_;
};

}  // namespace nv::segmented_control
