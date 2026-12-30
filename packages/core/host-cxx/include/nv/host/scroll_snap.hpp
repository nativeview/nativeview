// Scene-level scroll-snap resolution shared by every C++/ObjC++ retained-view host
// (Apple UIKit/AppKit, Windows Direct2D, GTK4, Qt 6). Single-pass, zero heap allocation.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>

#include "scene_nodes.hpp"
#include "scroll_box.hpp"
#include "scrollbar.hpp"

namespace nv::host {

namespace detail {

template <class Fn>
inline void walk_snap_items(const SceneReader& scene, const SceneTables& t, uint32_t parent_idx, uint32_t depth,
                            uint32_t& count, Fn& fn) noexcept {
  const auto kids = scene.node_children(parent_idx);
  if (!kids || depth > NV_MAX_TREE_DEPTH) return;
  for (const uint32_t id : *kids) {
    const uint32_t idx = node_index(id);
    const NvNodeRow* row = scene.row(idx);
    if (row == nullptr || !scene.is_live(idx) || is_display_none(scene, idx) ||
        scene.top_layer_state(id) == NV_TOP_LAYER_STATE_HOISTED) {
      continue;
    }
    if (!is_display_contents(scene, idx)) {
      const RowRef l = t.layout.at(idx, *row);
      if (l.bits(NV_TABLE_LAYOUT_POSITION) == NV_POSITION_FIXED) continue;
      const auto align = static_cast<uint8_t>(l.bits(NV_TABLE_LAYOUT_SCROLL_SNAP_ALIGN));
      if (align != NV_SCROLL_SNAP_ALIGN_NONE) {
        fn(idx, align, static_cast<uint8_t>(l.bits(NV_TABLE_LAYOUT_SCROLL_SNAP_STOP)), count++);
        continue;
      }
      if (is_scroll_box(scene, t.visual, t.scroll, idx)) continue;
    }
    walk_snap_items(scene, t, idx, depth + 1u, count, fn);
  }
}

/// Calls `fn(node_idx, align, stop, item_index)` with every snap item of `container_idx` in document
/// order, `item_index` from 0 (zero heap allocations).
///
/// As in CSS, an item belongs to its nearest scroll container, however many boxes are between
/// them. The walk goes down through every box without `scroll-snap-align`, and leaves out what
/// `display: none` hides (`display: contents` has no box, but its children do), what does not scroll
/// with the container (`position: fixed` and top-layer nodes), what is in a nested scroll container
/// (which can be an item itself), and what is in another item: nested snap areas are not supported.
///
/// The port of `nativeview_layout::for_each_snap_item` ([INV:scroll-snap-conformance]).
template <class Fn>
inline void for_each_snap_item(const SceneReader& scene, const SceneTables& t, uint32_t container_idx,
                               Fn&& fn) noexcept {
  uint32_t count = 0u;
  walk_snap_items(scene, t, container_idx, 0u, count, fn);
}

}  // namespace detail

/// True when any snap item of `container_idx` carries `ScrollSnapStop::Always`.
[[nodiscard]] inline bool scene_scroll_has_always_stop(const SceneReader& scene, const SceneTables& t,
                                                       uint32_t container_idx) noexcept {
  bool found = false;
  detail::for_each_snap_item(scene, t, container_idx, [&](uint32_t, uint8_t, uint8_t stop, uint32_t) noexcept {
    if (stop == NV_SCROLL_SNAP_STOP_ALWAYS) found = true;
  });
  return found;
}

/// Resolves 2D scroll-snap landing target `(x, y)` and optional 0-based snapped item index
/// (`item_index_plus_one`, `0` = none) for `container_idx`.
///
/// Handles both item-level `Scroll::scroll_snap_axis` and viewport `Scroll::paging`. When
/// `force_mandatory` is true (e.g. reporting the nearest snapped item index at settle), proximity
/// misses still report the closest aligned item.
[[nodiscard]] inline SceneScrollSnapResult resolve_scene_scroll_snap(
    const SceneReader& scene, const SceneTables& t, uint32_t container_idx, float current_x, float current_y,
    float projected_x, float projected_y, float velocity_x, float velocity_y, float viewport_w, float viewport_h,
    float content_w, float content_h, bool force_mandatory = false) noexcept {
  const auto clean_range = [](float v, float lo, float hi) noexcept {
    return std::isfinite(v) ? std::clamp(v, lo, hi) : 0.0f;
  };
  const float max_x = (std::isfinite(content_w) && std::isfinite(viewport_w)) ? std::max(0.0f, content_w - viewport_w) : 0.0f;
  const float max_y = (std::isfinite(content_h) && std::isfinite(viewport_h)) ? std::max(0.0f, content_h - viewport_h) : 0.0f;
  const NvNodeRow* row = scene.row(container_idx);
  const NvLayoutRect* crect_ptr = scene.rect(container_idx);
  const bool is_rtl = row != nullptr && effective_is_rtl(scene, t.layout, container_idx);
  const float min_x = is_rtl ? -max_x : 0.0f;
  const float hi_x = is_rtl ? 0.0f : max_x;
  SceneScrollSnapResult out{};
  out.x = clean_range(projected_x, min_x, hi_x);
  out.y = clean_range(projected_y, 0.0f, max_y);

  if (row == nullptr || crect_ptr == nullptr) return out;
  const RowRef sr = t.scroll.at(container_idx, *row);
  if (!sr.present()) return out;

  const uint8_t axes = static_cast<uint8_t>(sr.bits(NV_TABLE_SCROLL_AXES));
  const bool paging = sr.boolean(NV_TABLE_SCROLL_PAGING);
  const uint8_t snap_axis = static_cast<uint8_t>(sr.bits(NV_TABLE_SCROLL_SCROLL_SNAP_AXIS));
  const uint8_t strictness =
      force_mandatory ? static_cast<uint8_t>(NV_SCROLL_SNAP_STRICTNESS_MANDATORY)
                      : static_cast<uint8_t>(sr.bits(NV_TABLE_SCROLL_SCROLL_SNAP_STRICTNESS));

  const bool allow_x = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool allow_y = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;

  if (snap_axis == NV_SCROLL_SNAP_AXIS_NONE) {
    if (!paging) return out;
    if (allow_x && viewport_w > 0.0f) {
      out.x = is_rtl ? -paging_snap_axis(-out.x, viewport_w, content_w) : paging_snap_axis(out.x, viewport_w, content_w);
      out.snapped_x = true;
    }
    if (allow_y && viewport_h > 0.0f) {
      out.y = paging_snap_axis(out.y, viewport_h, content_h);
      out.snapped_y = true;
    }
    return out;
  }

  const NvLayoutRect crect = sealed_rect(*crect_ptr);
  const float pad_top = static_cast<float>(sr.bits(NV_TABLE_SCROLL_SCROLL_PADDING_TOP));
  const float pad_right = static_cast<float>(sr.bits(NV_TABLE_SCROLL_SCROLL_PADDING_RIGHT));
  const float pad_bottom = static_cast<float>(sr.bits(NV_TABLE_SCROLL_SCROLL_PADDING_BOTTOM));
  const float pad_left = static_cast<float>(sr.bits(NV_TABLE_SCROLL_SCROLL_PADDING_LEFT));

  const bool snap_x = allow_x && (snap_axis == NV_SCROLL_SNAP_AXIS_X || snap_axis == NV_SCROLL_SNAP_AXIS_BOTH);
  const bool snap_y = allow_y && (snap_axis == NV_SCROLL_SNAP_AXIS_Y || snap_axis == NV_SCROLL_SNAP_AXIS_BOTH);

  // Every item as a span along one axis, from the origin of the container.
  const auto spans = [&](bool horizontal) noexcept {
    return [&, horizontal](auto&& emit_span) noexcept {
      detail::for_each_snap_item(scene, t, container_idx,
                                 [&](uint32_t idx, uint8_t align, uint8_t stop, uint32_t item_idx) noexcept {
                                   const NvLayoutRect* r = scene.rect(idx);
                                   if (r == nullptr) return;
                                   const NvLayoutRect ir = sealed_rect(*r);
                                   emit_span(horizontal
                                                 ? ItemSnapSpan{ir.x - crect.x, ir.width, align, stop, item_idx}
                                                 : ItemSnapSpan{ir.y - crect.y, ir.height, align, stop, item_idx});
                                 });
    };
  };

  std::optional<ItemSnapAxisResult> res_x;
  if (snap_x && viewport_w > 0.0f) {
    const ItemSnapAxisParams px{clean_range(current_x, min_x, hi_x), out.x,      velocity_x, viewport_w, min_x,
                                hi_x,                                pad_left,   pad_right,  strictness, is_rtl};
    res_x = resolve_item_snap_axis(px, spans(true));
    if (res_x) {
      out.x = res_x->offset;
      out.snapped_x = true;
    }
  }

  std::optional<ItemSnapAxisResult> res_y;
  if (snap_y && viewport_h > 0.0f) {
    const ItemSnapAxisParams py{clean_range(current_y, 0.0f, max_y), out.y,      velocity_y, viewport_h, 0.0f,
                                max_y,                               pad_top,    pad_bottom, strictness, false};
    res_y = resolve_item_snap_axis(py, spans(false));
    if (res_y) {
      out.y = res_y->offset;
      out.snapped_y = true;
    }
  }

  if (res_x && (!res_y || std::abs(velocity_x) >= std::abs(velocity_y))) {
    out.item_index_plus_one = res_x->item_index + 1u;
  } else if (res_y) {
    out.item_index_plus_one = res_y->item_index + 1u;
  }
  return out;
}

/// Acquires the current scene from `runtime` and resolves 2D scroll-snap landing target for `node_id`.
[[nodiscard]] inline SceneScrollSnapResult resolve_session_scroll_snap(
    const RuntimeSession& runtime, uint32_t node_id, float current_x, float current_y, float projected_x,
    float projected_y, float velocity_x, float velocity_y, float viewport_w, float viewport_h, float content_w,
    float content_h, bool force_mandatory = false) noexcept {
  SceneScrollSnapResult out{projected_x, projected_y, false, false, 0u};
  if (node_id == 0u) return out;
  if (auto guard = runtime.acquire_scene()) {
    const uint32_t idx = node_index(node_id);
    if (guard->reader().is_live(idx)) {
      SceneTables tables;
      tables.bind(guard->reader());
      out = resolve_scene_scroll_snap(guard->reader(), tables, idx, current_x, current_y, projected_x, projected_y,
                                      velocity_x, velocity_y, viewport_w, viewport_h, content_w, content_h,
                                      force_mandatory);
    }
  }
  return out;
}

}  // namespace nv::host
