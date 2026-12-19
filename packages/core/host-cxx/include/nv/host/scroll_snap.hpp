// Scene-level scroll-snap resolution shared by every C++/ObjC++ retained-view host
// (Apple UIKit/AppKit, Windows Direct2D, GTK4, Qt 6). Single-pass, zero heap allocation.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>

#include "scene_nodes.hpp"
#include "scrollbar.hpp"

namespace nv::host {

/// Effective RTL inline direction for `index`, walking ancestors until an explicit `LTR`/`RTL` row.
[[nodiscard]] inline bool effective_is_rtl(const SceneReader& scene, const BoundTable& layout,
                                           uint32_t index) noexcept {
  const uint32_t cap = scene.node_capacity();
  uint32_t cur = index;
  for (uint32_t hops = 0u; hops < cap && scene.is_live(cur); ++hops) {
    const NvNodeRow* row = scene.row(cur);
    if (row == nullptr) break;
    if (const RowRef l = layout.at(cur, *row); l.present()) {
      const uint32_t dir = l.bits(NV_TABLE_LAYOUT_DIRECTION);
      if (dir == NV_DIRECTION_RTL) return true;
      if (dir == NV_DIRECTION_LTR) return false;
    }
    if (row->parent == 0u) break;
    const uint32_t p = node_index(row->parent);
    if (p == cur) break;
    cur = p;
  }
  return false;
}

namespace detail {

/// Stack-only traversal of snap-eligible children under `container_idx`, flattening
/// `display: contents` wrappers and skipping `display: none` subtrees. Calls `fn(child_idx,
/// align, stop, snap_item_index)` where `snap_item_index` is 0-based among snap-aligned items.
template <class Fn>
inline void for_each_snap_child(const SceneReader& scene, const BoundTable& layout, uint32_t container_idx,
                                Fn&& fn) noexcept {
  struct Frame {
    std::span<const uint32_t> kids;
    size_t pos = 0u;
  };
  constexpr size_t kMaxDepth = 16u;
  std::array<Frame, kMaxDepth> stack{};
  const auto root_kids = scene.node_children(container_idx);
  if (!root_kids || root_kids->empty()) return;
  size_t sp = 1u;
  stack[0] = Frame{*root_kids, 0u};
  uint32_t snap_item_idx = 0u;

  while (sp > 0u) {
    Frame& top = stack[sp - 1u];
    if (top.pos >= top.kids.size()) {
      --sp;
      continue;
    }
    const uint32_t child_id = top.kids[top.pos++];
    const uint32_t idx = node_index(child_id);
    if (!scene.is_live(idx) || is_display_none(scene, idx)) continue;
    if (is_display_contents(scene, idx)) {
      if (sp < kMaxDepth) {
        if (const auto grand = scene.node_children(idx); grand && !grand->empty()) {
          stack[sp++] = Frame{*grand, 0u};
        }
      }
      continue;
    }
    const NvNodeRow* crow = scene.row(idx);
    if (crow == nullptr) continue;
    const RowRef cl = layout.at(idx, *crow);
    const uint8_t align =
        cl.present() ? static_cast<uint8_t>(cl.bits(NV_TABLE_LAYOUT_SCROLL_SNAP_ALIGN)) : NV_SCROLL_SNAP_ALIGN_NONE;
    if (align == NV_SCROLL_SNAP_ALIGN_NONE) continue;
    const uint8_t stop =
        cl.present() ? static_cast<uint8_t>(cl.bits(NV_TABLE_LAYOUT_SCROLL_SNAP_STOP)) : NV_SCROLL_SNAP_STOP_NORMAL;
    fn(idx, align, stop, snap_item_idx++);
  }
}

}  // namespace detail

/// True when any snap-aligned child of `container_idx` carries `ScrollSnapStop::Always`.
[[nodiscard]] inline bool scene_scroll_has_always_stop(const SceneReader& scene, const SceneTables& t,
                                                       uint32_t container_idx) noexcept {
  bool found = false;
  detail::for_each_snap_child(scene, t.layout, container_idx,
                              [&](uint32_t, uint8_t, uint8_t stop, uint32_t) noexcept {
                                if (stop == NV_SCROLL_SNAP_STOP_ALWAYS) found = true;
                              });
  return found;
}

/// Resolves 2D scroll-snap landing target `(x, y)` and optional 0-based snapped item index
/// (`item_index_plus_one`, `0` = none) for `container_idx`.
///
/// Handles both item-level `Scroll::scroll_snap_axis` and legacy viewport `Scroll::paging`
/// fallback. When `force_mandatory` is true (e.g. reporting the nearest snapped item index at
/// settle), proximity misses still report the closest aligned item.
[[nodiscard]] inline SceneScrollSnapResult resolve_scene_scroll_snap(
    const SceneReader& scene, const SceneTables& t, uint32_t container_idx, float current_x, float current_y,
    float projected_x, float projected_y, float velocity_x, float velocity_y, float viewport_w, float viewport_h,
    float content_w, float content_h, bool force_mandatory = false) noexcept {
  const auto clean_off = [](float v, float max_v) noexcept {
    if (!std::isfinite(v)) return 0.0f;
    return std::clamp(v, 0.0f, std::max(0.0f, max_v));
  };
  const float max_x = (std::isfinite(content_w) && std::isfinite(viewport_w)) ? std::max(0.0f, content_w - viewport_w) : 0.0f;
  const float max_y = (std::isfinite(content_h) && std::isfinite(viewport_h)) ? std::max(0.0f, content_h - viewport_h) : 0.0f;
  SceneScrollSnapResult out{};
  out.x = clean_off(projected_x, max_x);
  out.y = clean_off(projected_y, max_y);

  const NvNodeRow* row = scene.row(container_idx);
  const NvLayoutRect* crect_ptr = scene.rect(container_idx);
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
      out.x = paging_snap_axis(out.x, viewport_w, content_w);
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
  const bool is_rtl = effective_is_rtl(scene, t.layout, container_idx);

  const bool snap_x = allow_x && (snap_axis == NV_SCROLL_SNAP_AXIS_X || snap_axis == NV_SCROLL_SNAP_AXIS_BOTH);
  const bool snap_y = allow_y && (snap_axis == NV_SCROLL_SNAP_AXIS_Y || snap_axis == NV_SCROLL_SNAP_AXIS_BOTH);

  std::optional<ItemSnapAxisResult> res_x;
  if (snap_x && viewport_w > 0.0f) {
    const ItemSnapAxisParams px{clean_off(current_x, max_x), out.x,      velocity_x, viewport_w, 0.0f,
                                max_x,                       pad_left,   pad_right,  strictness, is_rtl};
    res_x = resolve_item_snap_axis(px, [&](auto&& emit_span) noexcept {
      detail::for_each_snap_child(scene, t.layout, container_idx,
                                  [&](uint32_t cidx, uint8_t align, uint8_t stop, uint32_t item_idx) noexcept {
                                    const NvLayoutRect* r = scene.rect(cidx);
                                    if (r == nullptr) return;
                                    const NvLayoutRect cr = sealed_rect(*r);
                                    emit_span(ItemSnapSpan{cr.x - crect.x, cr.width, align, stop, item_idx});
                                  });
    });
    if (res_x) {
      out.x = res_x->offset;
      out.snapped_x = true;
    }
  }

  std::optional<ItemSnapAxisResult> res_y;
  if (snap_y && viewport_h > 0.0f) {
    const ItemSnapAxisParams py{clean_off(current_y, max_y), out.y,      velocity_y, viewport_h, 0.0f,
                                max_y,                       pad_top,    pad_bottom, strictness, false};
    res_y = resolve_item_snap_axis(py, [&](auto&& emit_span) noexcept {
      detail::for_each_snap_child(scene, t.layout, container_idx,
                                  [&](uint32_t cidx, uint8_t align, uint8_t stop, uint32_t item_idx) noexcept {
                                    const NvLayoutRect* r = scene.rect(cidx);
                                    if (r == nullptr) return;
                                    const NvLayoutRect cr = sealed_rect(*r);
                                    emit_span(ItemSnapSpan{cr.y - crect.y, cr.height, align, stop, item_idx});
                                  });
    });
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
