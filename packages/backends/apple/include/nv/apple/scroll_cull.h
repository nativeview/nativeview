#pragma once

#import <nv/apple/table_plugin_registry.h>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/scene_nodes.hpp>

#include <cmath>
#include <cstdint>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::apple {

/// Per-scroll-container culling band in the scroll container's content coordinate space.
struct ScrollViewportBand {
  static constexpr float kRealizeOverscan = 1.0f;
  static constexpr float kKeepOverscan = 1.25f;

  uint32_t scroll_id = 0u;
  uint32_t scroll_index = 0u;
  uint8_t axes = NV_SCROLL_AXES_VERTICAL;
  float origin_x = 0.0f;
  float origin_y = 0.0f;
  float viewport_w = 0.0f;
  float viewport_h = 0.0f;
  float offset_x = 0.0f;
  float offset_y = 0.0f;
  bool active = false;

  [[nodiscard]] bool intersects_band(float x, float y, float w, float h, float overscan) const noexcept {
    if (!active) return true;
    const bool allow_x = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
    const bool allow_y = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
    if (allow_x) {
      const float pad_x = overscan * viewport_w;
      if (x + w < offset_x - pad_x || x > offset_x + viewport_w + pad_x) return false;
    }
    if (allow_y) {
      const float pad_y = overscan * viewport_h;
      if (y + h < offset_y - pad_y || y > offset_y + viewport_h + pad_y) return false;
    }
    return true;
  }

  [[nodiscard]] bool intersects_realize(float x, float y, float w, float h) const noexcept {
    return intersects_band(x, y, w, h, kRealizeOverscan);
  }

  [[nodiscard]] bool intersects_keep(float x, float y, float w, float h) const noexcept {
    return intersects_band(x, y, w, h, kKeepOverscan);
  }
};

/// Computes which scroll-container descendants can stay unrealized (culled) for the current
/// viewport band while keeping every focused, live-region, hoisted top-layer, plugin, and nested
/// scroll descendant — plus its ancestor chain up to the scroll container — realized.
struct ScrollCullPlanner {
  std::vector<uint8_t> cull_mask;
  std::unordered_map<uint32_t, ScrollViewportBand> bands;

  void clear() noexcept {
    cull_mask.clear();
    bands.clear();
  }

  [[nodiscard]] bool should_cull(uint32_t index) const noexcept {
    return index < cull_mask.size() && cull_mask[index] != 0u;
  }

  [[nodiscard]] static ScrollViewportBand make_band(const nv::host::SceneReader &scene,
                                                    const nv::host::SceneTables &tables,
                                                    uint32_t scroll_id, uint32_t scroll_index,
                                                    float offset_x, float offset_y) noexcept {
    ScrollViewportBand b{};
    b.scroll_id = scroll_id;
    b.scroll_index = scroll_index;
    b.offset_x = std::isfinite(offset_x) ? offset_x : 0.0f;
    b.offset_y = std::isfinite(offset_y) ? offset_y : 0.0f;
    const NvNodeRow *row = scene.row(scroll_index);
    const NvLayoutRect *raw = scene.rect(scroll_index);
    if (row == nullptr || raw == nullptr) return b;
    const NvLayoutRect r = nv::host::sealed_rect(*raw);
    b.origin_x = r.x;
    b.origin_y = r.y;
    b.viewport_w = r.width;
    b.viewport_h = r.height;
    if (const auto sr = tables.scroll.at(scroll_index, *row); sr.present()) {
      b.axes = static_cast<uint8_t>(sr.bits(NV_TABLE_SCROLL_AXES));
      // Scroll containers subscribed to `NV_SCROLL_EVENT_PREPARE` are app-virtualized and
      // speculatively mount offscreen lookahead items; never host-cull their prepared items.
      if ((sr.events(NV_TABLE_SCROLL_EVENTS_WORD) & NV_SCROLL_EVENT_SET_PREPARE) != 0u) {
        b.active = false;
        return b;
      }
    }
    const bool allow_x = b.axes == NV_SCROLL_AXES_HORIZONTAL || b.axes == NV_SCROLL_AXES_BOTH;
    const bool allow_y = b.axes == NV_SCROLL_AXES_VERTICAL || b.axes == NV_SCROLL_AXES_BOTH;
    b.active = (allow_x && b.viewport_w > 0.0f) || (allow_y && b.viewport_h > 0.0f);
    return b;
  }

  [[nodiscard]] static bool is_pinned_node(const nv::host::SceneReader &scene,
                                           const nv::host::SceneTables &tables,
                                           const TablePluginRegistry &plugins,
                                           uint32_t idx, uint32_t id, const NvNodeRow &row,
                                           uint32_t focused_node_id) noexcept {
    if (id == focused_node_id && focused_node_id != 0u) return true;
    if (nv::host::is_display_contents(scene, idx)) return true;
    if (scene.top_layer_state(id) == NV_TOP_LAYER_STATE_HOISTED) return true;
    if (plugins.has_slot(row.primary_slot) || plugins.match_view_bitset(row.table_set) != nullptr) {
      return true;
    }
    if (const auto a11y = tables.accessibility.at(idx, row); a11y.present()) {
      const uint32_t live = a11y.opt_bits(NV_TABLE_ACCESSIBILITY_LIVE).value_or(NV_ARIA_LIVE_OFF);
      if (live != NV_ARIA_LIVE_OFF) return true;
    }
    return false;
  }

  template <class OffsetFn, class RealizedFn>
  void prepare(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
               const TablePluginRegistry &plugins, uint32_t focused_node_id,
               OffsetFn &&get_scroll_offset, RealizedFn &&is_currently_realized) {
    cull_mask.assign(scene.node_capacity(), 0u);
    bands.clear();
    if (scene.node_capacity() <= nv::host::kRootIndex || !scene.is_live(nv::host::kRootIndex)) return;
    walk_prepare(scene, tables, plugins, nv::host::kRootIndex, nullptr, focused_node_id,
                 get_scroll_offset, is_currently_realized);
  }

  template <class RealizedFn>
  bool update_scroll_subtree(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                             const TablePluginRegistry &plugins, uint32_t scroll_id, uint32_t scroll_idx,
                             float offset_x, float offset_y, uint32_t focused_node_id,
                             RealizedFn &&is_currently_realized,
                             std::vector<uint32_t> &out_transitions) {
    out_transitions.clear();
    if (cull_mask.size() < scene.node_capacity()) cull_mask.resize(scene.node_capacity(), 0u);
    if (!scene.is_live(scroll_idx)) return false;
    ScrollViewportBand band = make_band(scene, tables, scroll_id, scroll_idx, offset_x, offset_y);
    bands[scroll_id] = band;
    if (const auto kids = scene.node_children(scroll_idx)) {
      for (const uint32_t child : *kids) {
        walk_update_subtree(scene, tables, plugins, nv::host::node_index(child), &band,
                            focused_node_id, is_currently_realized, out_transitions);
      }
    }
    return !out_transitions.empty();
  }

 private:
  template <class OffsetFn, class RealizedFn>
  bool walk_prepare(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                    const TablePluginRegistry &plugins, uint32_t idx,
                    const ScrollViewportBand *active_band, uint32_t focused_node_id,
                    OffsetFn &get_scroll_offset, RealizedFn &is_currently_realized) {
    if (idx >= cull_mask.size() || !scene.is_live(idx) || scene.is_inline(idx)) return false;
    const NvNodeRow *row = scene.row(idx);
    if (row == nullptr) return false;
    const uint32_t id = nv::host::make_node_id(idx, row->generation);

    if (idx != nv::host::kRootIndex && tables.kind_of(*row, idx) == nv::host::NodeKind::Scroll) {
      const auto [ox, oy] = get_scroll_offset(id, idx);
      ScrollViewportBand band = make_band(scene, tables, id, idx, ox, oy);
      bands[id] = band;
      if (const auto kids = scene.node_children(idx)) {
        for (const uint32_t child : *kids) {
          (void)walk_prepare(scene, tables, plugins, nv::host::node_index(child), &band,
                             focused_node_id, get_scroll_offset, is_currently_realized);
        }
      }
      return true;
    }

    if (active_band == nullptr || !active_band->active) {
      if (const auto kids = scene.node_children(idx)) {
        for (const uint32_t child : *kids) {
          (void)walk_prepare(scene, tables, plugins, nv::host::node_index(child), nullptr,
                             focused_node_id, get_scroll_offset, is_currently_realized);
        }
      }
      return true;
    }

    const bool pinned = is_pinned_node(scene, tables, plugins, idx, id, *row, focused_node_id);
    bool in_band = true;
    if (!pinned) {
      if (const NvLayoutRect *raw = scene.rect(idx)) {
        const NvLayoutRect r = nv::host::sealed_rect(*raw);
        const float cx = r.x - active_band->origin_x;
        const float cy = r.y - active_band->origin_y;
        in_band = is_currently_realized(id)
                      ? active_band->intersects_keep(cx, cy, r.width, r.height)
                      : active_band->intersects_realize(cx, cy, r.width, r.height);
      }
    }

    bool any_child_realized = false;
    if (const auto kids = scene.node_children(idx)) {
      for (const uint32_t child : *kids) {
        if (walk_prepare(scene, tables, plugins, nv::host::node_index(child), active_band,
                         focused_node_id, get_scroll_offset, is_currently_realized)) {
          any_child_realized = true;
        }
      }
    }

    const bool keep_realized = pinned || in_band || any_child_realized;
    cull_mask[idx] = keep_realized ? 0u : 1u;
    return keep_realized;
  }

  template <class RealizedFn>
  bool walk_update_subtree(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                           const TablePluginRegistry &plugins, uint32_t idx,
                           const ScrollViewportBand *active_band, uint32_t focused_node_id,
                           RealizedFn &is_currently_realized,
                           std::vector<uint32_t> &out_transitions) {
    if (idx >= cull_mask.size() || !scene.is_live(idx) || scene.is_inline(idx)) return false;
    const NvNodeRow *row = scene.row(idx);
    if (row == nullptr) return false;
    const uint32_t id = nv::host::make_node_id(idx, row->generation);

    // Stop at nested scroll containers (they manage their own viewport band).
    if (tables.kind_of(*row, idx) == nv::host::NodeKind::Scroll) return true;

    const bool pinned = is_pinned_node(scene, tables, plugins, idx, id, *row, focused_node_id);
    const bool was_realized = is_currently_realized(id);
    bool in_band = true;
    if (!pinned && active_band != nullptr && active_band->active) {
      if (const NvLayoutRect *raw = scene.rect(idx)) {
        const NvLayoutRect r = nv::host::sealed_rect(*raw);
        const float cx = r.x - active_band->origin_x;
        const float cy = r.y - active_band->origin_y;
        in_band = was_realized ? active_band->intersects_keep(cx, cy, r.width, r.height)
                               : active_band->intersects_realize(cx, cy, r.width, r.height);
      }
    }

    bool any_child_realized = false;
    if (const auto kids = scene.node_children(idx)) {
      for (const uint32_t child : *kids) {
        if (walk_update_subtree(scene, tables, plugins, nv::host::node_index(child), active_band,
                                focused_node_id, is_currently_realized, out_transitions)) {
          any_child_realized = true;
        }
      }
    }

    const bool keep_realized = pinned || in_band || any_child_realized;
    cull_mask[idx] = keep_realized ? 0u : 1u;
    if (!nv::host::is_display_contents(scene, idx) && keep_realized != was_realized) {
      out_transitions.push_back(idx);
    }
    return keep_realized;
  }
};

/// Resolves the target scroll offset for `scroll_id` BEFORE realizing children so programmatic
/// seeks (`requested_scroll_seq`) realize the target viewport band directly.
template <class Handle>
[[nodiscard]] inline std::pair<float, float> resolved_scroll_target_offset(
    const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
    uint32_t scroll_id, uint32_t scroll_idx, const Handle *h) noexcept {
  const NvScrollOffset off = scene.scroll_offset(scroll_id);
  float tx = std::isfinite(off.x) ? off.x : 0.0f;
  float ty = std::isfinite(off.y) ? off.y : 0.0f;
  if (const NvNodeRow *row = scene.row(scroll_idx)) {
    if (const auto sr = tables.scroll.at(scroll_idx, *row); sr.present()) {
      const uint32_t req_seq = sr.bits(NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ);
      const bool has_seek = req_seq != 0u && (h == nullptr || req_seq != h->last_requested_scroll_seq);
      if (has_seek) {
        if (const auto rx = sr.opt_f32(NV_TABLE_SCROLL_REQUESTED_SCROLL_X); rx && std::isfinite(*rx)) tx = *rx;
        if (const auto ry = sr.opt_f32(NV_TABLE_SCROLL_REQUESTED_SCROLL_Y); ry && std::isfinite(*ry)) ty = *ry;
        return {tx, ty};
      }
    }
  }
  if (h != nullptr && h->has_applied_scroll) {
    if (std::abs(tx - h->last_applied_scroll_x) <= 0.5f && std::abs(ty - h->last_applied_scroll_y) <= 0.5f) {
      return {h->last_applied_scroll_x, h->last_applied_scroll_y};
    }
  }
  return {tx, ty};
}

/// Applies cull <-> realize transitions (recycling exiting views first so entering views reuse
/// them immediately) and relinks every affected box parent in scene paint order.
template <class Adapter>
inline void reconcile_cull_transitions(Adapter &adapter, const nv::host::SceneReader &scene,
                                       const nv::host::SceneTables &tables,
                                       const std::vector<uint32_t> &transitions) {
  if (transitions.empty() || adapter.tree == nullptr) return;
  std::unordered_set<uint32_t> relink_parents;
  // Pass 1: recycle exiting views first so Pass 2 acquires them from the recycle pool.
  for (const uint32_t idx : transitions) {
    if (!adapter.cull.should_cull(idx) || !scene.is_live(idx)) continue;
    const uint32_t nid = scene.node_id(idx);
    if (auto *h = adapter.tree->find(nid); h != nullptr && !h->culled && h->view != nil &&
        h->native_plugin == nullptr && h->paint_plugin == nullptr && h->kind != NodeKind::Scroll) {
      adapter.cull_view(nid, *h);
      if (const NvNodeRow *row = scene.row(idx)) {
        relink_parents.insert(nv::host::node_index(nv::host::box_parent(scene, idx, *row)));
      }
    }
  }
  // Pass 2: realize entering views from the recycle pool.
  for (const uint32_t idx : transitions) {
    if (adapter.cull.should_cull(idx) || !scene.is_live(idx)) continue;
    const uint32_t nid = scene.node_id(idx);
    if (auto *h = adapter.tree->find(nid); h != nullptr && h->culled) {
      adapter.realize_culled_view(scene, tables, idx, *h);
      relink_parents.insert(idx);
      if (const NvNodeRow *row = scene.row(idx)) {
        relink_parents.insert(nv::host::node_index(nv::host::box_parent(scene, idx, *row)));
      }
    }
  }
  // Pass 3: relink affected box parents so realized views are attached in exact z-order.
  for (const uint32_t p_idx : relink_parents) {
    adapter.relink_box_parent(scene, tables, p_idx);
  }
}

/// Reconciles any scroll descendants whose live `culled` state disagrees with `cull.cull_mask`
/// (e.g., after a programmatic scroll seek on an incremental frame where children weren't dirty).
template <class Adapter>
inline void reconcile_all_scroll_bands(Adapter &adapter, const nv::host::SceneReader &scene,
                                       const nv::host::SceneTables &tables) {
  if (adapter.tree == nullptr || adapter.cull.bands.empty()) return;
  std::vector<uint32_t> transitions;
  std::vector<uint32_t> stack;
  for (const auto &[scroll_id, band] : adapter.cull.bands) {
    if (!scene.is_live(band.scroll_index)) continue;
    if (const auto kids = scene.node_children(band.scroll_index)) {
      for (const uint32_t child : *kids) stack.push_back(nv::host::node_index(child));
    }
    while (!stack.empty()) {
      const uint32_t idx = stack.back();
      stack.pop_back();
      if (idx >= adapter.cull.cull_mask.size() || !scene.is_live(idx) || scene.is_inline(idx)) continue;
      const NvNodeRow *row = scene.row(idx);
      if (row == nullptr || tables.kind_of(*row, idx) == nv::host::NodeKind::Scroll) continue;
      const uint32_t nid = nv::host::make_node_id(idx, row->generation);
      if (auto *h = adapter.tree->find(nid)) {
        if (h->culled != adapter.cull.should_cull(idx)) transitions.push_back(idx);
      }
      if (const auto kids = scene.node_children(idx)) {
        for (const uint32_t child : *kids) stack.push_back(nv::host::node_index(child));
      }
    }
  }
  reconcile_cull_transitions(adapter, scene, tables, transitions);
}

}  // namespace nv::apple
