#pragma once

#import <nv/apple/table_plugin_registry.h>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/sticky.hpp>

#include <cmath>
#include <cstdint>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::apple {

/// Per-scroll-container culling band in the scroll container's content coordinate space.
struct ScrollViewportBand {
  static constexpr float kRealizeOverscan = 0.5f;
  static constexpr float kKeepOverscan = 0.85f;
  static constexpr float kRewalkThreshold = 0.25f;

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
/// viewport band while keeping every focused, live-region, hoisted top-layer, and plugin
/// descendant — plus its ancestor chain up to the scroll container — realized. A nested scroll
/// container outside the band goes with everything in it, unless one of these is inside.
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

  /// Whether a node would lose something without its view, wherever it is: the focus, what a plugin
  /// shows, what a screen reader announces, or its place above the page.
  [[nodiscard]] static bool holds_state(const nv::host::SceneReader &scene,
                                        const nv::host::SceneTables &tables,
                                        const TablePluginRegistry &plugins,
                                        uint32_t idx, uint32_t id, const NvNodeRow &row,
                                        uint32_t focused_node_id) noexcept {
    if (id == focused_node_id && focused_node_id != 0u) return true;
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

  /// Whether a node stays realized: it holds state, or its layout rect does not say where it is.
  [[nodiscard]] static bool is_pinned_node(const nv::host::SceneReader &scene,
                                           const nv::host::SceneTables &tables,
                                           const TablePluginRegistry &plugins,
                                           uint32_t idx, uint32_t id, const NvNodeRow &row,
                                           uint32_t focused_node_id) noexcept {
    return holds_state(scene, tables, plugins, idx, id, row, focused_node_id) ||
           nv::host::is_display_contents(scene, idx) || tables.transform.at(idx, row).present() ||
           is_sticky_node(tables, idx, row);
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
    if (const auto prev = bands.find(scroll_id); prev != bands.end() && prev->second.active && band.active &&
        prev->second.scroll_index == band.scroll_index && prev->second.axes == band.axes &&
        std::abs(prev->second.viewport_w - band.viewport_w) <= 0.5f &&
        std::abs(prev->second.viewport_h - band.viewport_h) <= 0.5f) {
      const bool allow_x = band.axes == NV_SCROLL_AXES_HORIZONTAL || band.axes == NV_SCROLL_AXES_BOTH;
      const bool allow_y = band.axes == NV_SCROLL_AXES_VERTICAL || band.axes == NV_SCROLL_AXES_BOTH;
      const bool moved_x = allow_x &&
          std::abs(band.offset_x - prev->second.offset_x) >= ScrollViewportBand::kRewalkThreshold * band.viewport_w;
      const bool moved_y = allow_y &&
          std::abs(band.offset_y - prev->second.offset_y) >= ScrollViewportBand::kRewalkThreshold * band.viewport_h;
      if (!moved_x && !moved_y) return false;
    }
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
  [[nodiscard]] static bool is_sticky_node(const nv::host::SceneTables &tables, uint32_t idx,
                                           const NvNodeRow &row) noexcept {
    const auto lr = tables.layout.at(idx, row);
    return lr.present() && lr.bits(NV_TABLE_LAYOUT_POSITION) == NV_POSITION_STICKY;
  }

  /// Culls everything in a nested scroll container that is outside the band around it. Returns false
  /// if something in there holds state: then the container stays, and its own band decides instead.
  template <class CulledFn>
  bool cull_hidden_subtree(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                           const TablePluginRegistry &plugins, uint32_t parent_idx,
                           uint32_t focused_node_id, const CulledFn &on_culled) {
    const auto kids = scene.node_children(parent_idx);
    if (!kids) return true;
    for (const uint32_t child : *kids) {
      const uint32_t idx = nv::host::node_index(child);
      if (idx >= cull_mask.size() || !scene.is_live(idx) || scene.is_inline(idx)) continue;
      const NvNodeRow *row = scene.row(idx);
      if (row == nullptr) continue;
      const uint32_t id = nv::host::make_node_id(idx, row->generation);
      if (holds_state(scene, tables, plugins, idx, id, *row, focused_node_id)) return false;
      bands.erase(id);
      if (!nv::host::is_display_contents(scene, idx)) {
        cull_mask[idx] = 1u;
        on_culled(idx, id);
      }
      if (!cull_hidden_subtree(scene, tables, plugins, idx, focused_node_id, on_culled)) return false;
    }
    return true;
  }

  template <class OffsetFn, class RealizedFn>
  bool walk_prepare(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                    const TablePluginRegistry &plugins, uint32_t idx,
                    const ScrollViewportBand *active_band, uint32_t focused_node_id,
                    OffsetFn &get_scroll_offset, RealizedFn &is_currently_realized,
                    bool in_sticky = false) {
    if (idx >= cull_mask.size() || !scene.is_live(idx) || scene.is_inline(idx)) return false;
    const NvNodeRow *row = scene.row(idx);
    if (row == nullptr) return false;
    const uint32_t id = nv::host::make_node_id(idx, row->generation);

    if (idx != nv::host::kRootIndex && tables.kind_of(*row, idx) == nv::host::NodeKind::Scroll) {
      const bool sticky_here = is_sticky_node(tables, idx, *row);
      bool keep_scroll = true;
      if (active_band != nullptr && active_band->active &&
          scene.top_layer_state(id) != NV_TOP_LAYER_STATE_HOISTED) {
        const bool pinned = in_sticky || sticky_here || is_pinned_node(scene, tables, plugins, idx, id, *row, focused_node_id);
        if (!pinned) {
          if (const NvLayoutRect *raw = scene.rect(idx)) {
            const NvLayoutRect r = nv::host::sealed_rect(*raw);
            const float cx = r.x - active_band->origin_x;
            const float cy = r.y - active_band->origin_y;
            keep_scroll = is_currently_realized(id)
                              ? active_band->intersects_keep(cx, cy, r.width, r.height)
                              : active_band->intersects_realize(cx, cy, r.width, r.height);
          }
        }
      }
      if (!keep_scroll && cull_hidden_subtree(scene, tables, plugins, idx, focused_node_id, [](uint32_t, uint32_t) {})) {
        cull_mask[idx] = 1u;
        return false;
      }
      cull_mask[idx] = 0u;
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

    if (active_band == nullptr || !active_band->active ||
        scene.top_layer_state(id) == NV_TOP_LAYER_STATE_HOISTED) {
      cull_mask[idx] = 0u;
      if (const auto kids = scene.node_children(idx)) {
        for (const uint32_t child : *kids) {
          (void)walk_prepare(scene, tables, plugins, nv::host::node_index(child), nullptr,
                             focused_node_id, get_scroll_offset, is_currently_realized);
        }
      }
      return true;
    }

    const bool sticky_here = is_sticky_node(tables, idx, *row);
    const bool pinned = in_sticky || sticky_here || is_pinned_node(scene, tables, plugins, idx, id, *row, focused_node_id);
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

    const bool child_sticky = in_sticky || sticky_here;
    bool any_child_realized = false;
    if (const auto kids = scene.node_children(idx)) {
      for (const uint32_t child : *kids) {
        if (walk_prepare(scene, tables, plugins, nv::host::node_index(child), active_band,
                         focused_node_id, get_scroll_offset, is_currently_realized, child_sticky)) {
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
                           std::vector<uint32_t> &out_transitions,
                           bool in_sticky = false) {
    if (idx >= cull_mask.size() || !scene.is_live(idx) || scene.is_inline(idx)) return false;
    const NvNodeRow *row = scene.row(idx);
    if (row == nullptr) return false;
    const uint32_t id = nv::host::make_node_id(idx, row->generation);

    // Stop at hoisted top-layer overlays (they render in the overlay container, never clipped by
    // the scroll view).
    if (scene.top_layer_state(id) == NV_TOP_LAYER_STATE_HOISTED) {
      return true;
    }
    if (tables.kind_of(*row, idx) == nv::host::NodeKind::Scroll) {
      const bool sticky_here = is_sticky_node(tables, idx, *row);
      const bool pinned = in_sticky || sticky_here || is_pinned_node(scene, tables, plugins, idx, id, *row, focused_node_id);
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
      const auto note_culled = [&](uint32_t below, uint32_t below_id) {
        if (is_currently_realized(below_id)) out_transitions.push_back(below);
      };
      if (!in_band && cull_hidden_subtree(scene, tables, plugins, idx, focused_node_id, note_culled)) {
        bands.erase(id);
        cull_mask[idx] = 1u;
        note_culled(idx, id);
        return false;
      }
      // The nested scroll container stays: evaluate its children against its own band.
      cull_mask[idx] = 0u;
      if (!was_realized) out_transitions.push_back(idx);
      const NvScrollOffset off = scene.scroll_offset(id);
      ScrollViewportBand inner_band = make_band(scene, tables, id, idx, off.x, off.y);
      bands[id] = inner_band;
      if (const auto kids = scene.node_children(idx)) {
        for (const uint32_t child : *kids) {
          (void)walk_update_subtree(scene, tables, plugins, nv::host::node_index(child), &inner_band,
                                    focused_node_id, is_currently_realized, out_transitions);
        }
      }
      return true;
    }

    const bool sticky_here = is_sticky_node(tables, idx, *row);
    const bool pinned = in_sticky || sticky_here || is_pinned_node(scene, tables, plugins, idx, id, *row, focused_node_id);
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

    const bool child_sticky = in_sticky || sticky_here;
    bool any_child_realized = false;
    if (const auto kids = scene.node_children(idx)) {
      for (const uint32_t child : *kids) {
        if (walk_update_subtree(scene, tables, plugins, nv::host::node_index(child), active_band,
                                focused_node_id, is_currently_realized, out_transitions, child_sticky)) {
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

/// Resolves the clamped scroll offset for `scroll_id` from `scene.scroll_offset(scroll_id)`
/// (already reconciled and clamped by `LaidOutScene::reconcile_scroll_offsets`).
template <class Handle>
[[nodiscard]] inline std::pair<float, float> resolved_scroll_target_offset(
    const nv::host::SceneReader &scene, uint32_t scroll_id, const Handle *h) noexcept {
  const NvScrollOffset off = scene.scroll_offset(scroll_id);
  const float tx = std::isfinite(off.x) ? off.x : 0.0f;
  const float ty = std::isfinite(off.y) ? off.y : 0.0f;
  if (h != nullptr && h->has_applied_scroll &&
      std::abs(tx - h->last_applied_scroll_x) <= 0.5f &&
      std::abs(ty - h->last_applied_scroll_y) <= 0.5f) {
    return {h->last_applied_scroll_x, h->last_applied_scroll_y};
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
    if (auto *h = adapter.tree->find(nid); h != nullptr && !h->culled && h->view != nil) {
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
      if (row == nullptr) continue;
      const uint32_t nid = nv::host::make_node_id(idx, row->generation);
      if (auto *h = adapter.tree->find(nid)) {
        if (h->culled != adapter.cull.should_cull(idx)) transitions.push_back(idx);
      }
      if (tables.kind_of(*row, idx) == nv::host::NodeKind::Scroll && !adapter.cull.should_cull(idx)) {
        continue;
      }
      if (const auto kids = scene.node_children(idx)) {
        for (const uint32_t child : *kids) stack.push_back(nv::host::node_index(child));
      }
    }
  }
  reconcile_cull_transitions(adapter, scene, tables, transitions);
}

/// Returns true on an incremental frame when no scroll offset, topology, or scroll-node change
/// could affect `cull_mask`, allowing the reconciler to skip the full `cull.prepare` and
/// `reconcile_all_scroll_bands` walks.
template <class Tree>
inline bool can_skip_cull_sync(const ScrollCullPlanner &cull, const nv::host::SceneReader &s,
                               const nv::host::SceneTables *tables, Tree *tree,
                               bool incremental, bool has_pending_seeks) {
  if (!incremental || cull.bands.empty() || cull.cull_mask.size() < s.node_capacity() ||
      !s.removed_ids().empty() || !s.moved_indices().empty() || has_pending_seeks ||
      tree == nullptr) {
    return false;
  }
  for (const auto &[sid, band] : cull.bands) {
    const auto [ox, oy] = resolved_scroll_target_offset(s, sid, tree->find(sid));
    const float thresh_x = std::max(0.5f, band.viewport_w * ScrollViewportBand::kRewalkThreshold);
    const float thresh_y = std::max(0.5f, band.viewport_h * ScrollViewportBand::kRewalkThreshold);
    if (std::abs(ox - band.offset_x) >= thresh_x || std::abs(oy - band.offset_y) >= thresh_y) return false;
  }
  for (const uint32_t idx : s.dirty_indices()) {
    if (idx >= cull.cull_mask.size() || !s.is_live(idx)) return false;
    const uint32_t nid = s.node_id(idx);
    if (tree->find(nid) == nullptr || cull.bands.count(nid) != 0u) return false;
    if (const NvNodeRow *row = s.row(idx); row != nullptr && tables != nullptr) {
      if (tables->kind_of(*row, idx) == nv::host::NodeKind::Scroll) return false;
      // A culled node gaining `position: sticky` or `nv.transform` must un-cull immediately.
      if (cull.should_cull(idx) &&
          (nv::host::is_sticky_node(s, tables->layout, idx) || tables->transform.at(idx, *row).present())) {
        return false;
      }
    }
  }
  return true;
}

}  // namespace nv::apple
