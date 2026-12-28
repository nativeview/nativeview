// NV host runtime: adapter concepts, entry storage, and traversal helpers for `RetainedTree`.
#pragma once

#include <concepts>
#include <cstdint>
#include <span>
#include <string>
#include <vector>

#include "resource_users.hpp"
#include "retained_tree_batch.hpp"
#include "../scene_nodes.hpp"
#include "../top_layer_policy.hpp"

namespace nv::host {

/// `Adapter` repositions a view whose geometry alone changed.
template <class Adapter>
concept MovingAdapter = requires(Adapter& a, typename Adapter::Handle& h, const NodeGeometry& g) { a.move(h, g); };

/// `Adapter` reads one more resource per node than `NodeData` names (e.g. a canvas draw list).
template <class Adapter>
concept ModuleResourceAdapter = requires(Adapter& a, const NodeData& n) {
  { a.module_resource(n) } -> std::convertible_to<uint32_t>;
};

/// `Adapter` brackets every non-empty sync (`begin_sync` / `finish_sync`).
template <class Adapter>
concept SyncHooksAdapter = requires(Adapter& a, const SceneReader& scene, bool incremental) {
  a.begin_sync(scene, incremental);
  a.finish_sync();
};

/// One realized open top-layer overlay handed to a `TopLayerAdapter` in back-to-front order.
template <class Handle>
struct TopLayerEntry {
  Handle* handle = nullptr;
  NvOverlayItem item{};
  [[nodiscard]] bool operator==(const TopLayerEntry& o) const noexcept {
    return handle == o.handle && same_overlay(item, o.item);
  }
};

/// `Adapter` mounts open top-layer overlays in a dedicated root overlay container above content.
template <class Adapter>
concept TopLayerAdapter = requires(Adapter& a, std::span<const TopLayerEntry<typename Adapter::Handle>> entries) {
  a.set_top_layers(entries);
};

/// The core resource ids live node `n` reads (box shadows, background fill, aria relations, clip path;
/// padded to `ResourceUsers::kCoreSlots` = 4; plugin resources live in `ResourceUsers`'s overflow pool).
[[nodiscard]] inline ResourceUsers::Ids core_node_resources(const NodeData& n) noexcept {
  return {n.visual.box_shadows, n.visual.background_fill, n.a11y.relations, n.visual.clip_path};
}

namespace detail {

template <class Handle>
struct RetainedTreeEntry {
  uint32_t id = 0u, tag = 0u, stamp = 0u, resolved = 0u, linked = 0u, batch_stamp = 0u;
  uint32_t table_set[4]{};
  bool live = false, contents = false, batch_mounted = false, watches_typo = false;
  [[nodiscard]] bool mirrored() const noexcept { return live || contents; }
  Handle handle{};
  TextStyle style, applied;
  std::string applied_family;
  uint8_t applied_dir = NV_LAYOUT_DIR_LTR;
};

template <class Entry>
[[nodiscard]] inline bool same_applied_style(const Entry& e, const TextStyle& s, uint8_t dir) noexcept {
  TextStyle bare = s;
  bare.font_family = {};
  return e.applied == bare && e.applied_family == s.font_family && e.applied_dir == dir;
}

template <class Entry>
inline void store_applied_style(Entry& e, const TextStyle& s, uint8_t dir) {
  e.applied = s;
  e.applied.font_family = {};
  e.applied_family.assign(s.font_family);
  e.applied_dir = dir;
}

/// Calls `f(child)` for every box-generating scene child of live node `i` in document order,
/// descending into `display: contents` and inline span wrappers (so inline embedded widget boxes
/// `Display::InlineBlock | InlineFlex` inside a paragraph root surface as box children).
template <class F>
inline void for_each_box_child(const SceneReader& scene, uint32_t i, size_t max_depth,
                               std::vector<std::span<const uint32_t>>& flat, F&& f) {
  flat.clear();
  flat.push_back(scene.node_children(i).value_or(std::span<const uint32_t>()));
  while (!flat.empty()) {
    std::span<const uint32_t>& rest = flat.back();
    if (rest.empty()) {
      flat.pop_back();
      continue;
    }
    const uint32_t child = rest.front();
    rest = rest.subspan(1u);
    const uint32_t c = node_index(child);
    const NvNodeRow* row = scene.row(c);
    const bool valid = row != nullptr && row->generation == node_generation(child);
    if (valid && (scene.is_inline(c) || is_display_contents(scene, c)) && flat.size() <= max_depth) {
      flat.push_back(scene.node_children(c).value_or(std::span<const uint32_t>()));
    } else if (valid && !scene.is_inline(c)) {
      f(child);
    }
  }
}

/// The node whose native children `relink_` entry `i` changes: `i`, or for a live
/// `display: contents` or inline wrapper its nearest box-generating ancestor.
[[nodiscard]] inline uint32_t link_target(const SceneReader& scene, size_t entry_count, uint32_t i) noexcept {
  if (i >= entry_count || (!scene.is_inline(i) && !is_display_contents(scene, i))) return i;
  const NvNodeRow* row = scene.row(i);
  return row != nullptr ? node_index(box_parent(scene, i, *row)) : i;
}

/// Resolved inherited style of live node `i`, memoized per epoch (iterative: deep trees safe).
template <class Entry>
inline const TextStyle& resolve_inherited_style(const SceneReader& scene, const SceneTables& tables,
                                                std::vector<Entry>& entries, std::vector<uint32_t>& chain,
                                                uint32_t epoch, uint32_t i) {
  chain.clear();
  uint32_t cur = i;
  while (cur < entries.size() && entries[cur].resolved != epoch && scene.is_live(cur)) {
    chain.push_back(cur);
    if (cur == kRootIndex || chain.size() > entries.size()) break;
    cur = node_index(scene.row(cur)->parent);
  }
  for (size_t k = chain.size(); k-- > 0u;) {
    const uint32_t n = chain[k];
    const uint32_t parent = n == kRootIndex ? 0u : node_index(scene.row(n)->parent);
    const bool has_parent = parent < entries.size() && entries[parent].resolved == epoch && parent != n;
    entries[n].style = inherit_text_style(has_parent ? entries[parent].style : TextStyle{}, tables, scene, n);
    entries[n].resolved = epoch;
  }
  return entries[i].style;
}

template <class Adapter>
inline void bind_node_resources(ResourceUsers& users, uint32_t i, Adapter& adapter, const NodeData& node) {
  users.set(i, core_node_resources(node));
  bind_core_extras(users, i, node.text_style.font_family_res, node.text_style.font_variations,
                   node.text_style.font_features, node.visual.border_shape, node.visual.box_borders,
                   node.visual.mask_image, node.paragraph ? &*node.paragraph : nullptr);
  if constexpr (ModuleResourceAdapter<Adapter>) {
    const uint32_t mod = adapter.module_resource(node);
    if (mod != 0u) users.set_extra(i, std::span<const uint32_t>(&mod, 1u), ResourceUsers::kLegacyModuleSlot);
    else users.clear_slot(i, ResourceUsers::kLegacyModuleSlot);
  }
}

template <class Adapter, class Entry, class QueueDestroyFn>
inline void collect_sync_work(const SceneReader& scene, Adapter& adapter, bool full,
                              std::vector<Entry>& entries, ResourceUsers& users,
                              std::vector<uint32_t>& typo_watchers, std::vector<uint32_t>& work,
                              std::vector<uint32_t>& relink, QueueDestroyFn&& queue_destroy) {
  if (full) {
    users.reset();
    typo_watchers.clear();
    for (uint32_t i = 0; i < entries.size(); ++i) {
      entries[i].watches_typo = false;
      const NvNodeRow* row = scene.is_live(i) && !scene.is_inline(i) ? scene.row(i) : nullptr;
      if (entries[i].mirrored() && (row == nullptr || node_generation(entries[i].id) != row->generation)) {
        queue_destroy(i);
      }
      if (row != nullptr && i != 0u) work.push_back(i);
    }
    return;
  }
  for (const uint32_t id : scene.removed_ids()) {
    const uint32_t i = node_index(id);
    if (i < entries.size() && entries[i].mirrored() && entries[i].id == id) queue_destroy(i);
  }
  for (const uint32_t i : scene.dirty_indices()) {
    if (i >= entries.size()) continue;
    if (scene.is_live(i) && !scene.is_inline(i)) {
      work.push_back(i);
    } else if (entries[i].mirrored()) {
      // Became inline (rendered by its paragraph): destroy the stale view and relink its parent.
      const uint32_t parent = scene.row(i) != nullptr ? scene.row(i)->parent : 0u;
      queue_destroy(i);
      if (parent != 0u) relink.push_back(node_index(parent));
    }
  }
  if constexpr (TableWatchAdapter<Adapter>) {
    if (adapter.has_typography_watchers()) {
      for (const uint32_t i : typo_watchers) {
        if (i < entries.size() && entries[i].live && scene.is_live(i) && !scene.is_inline(i) &&
            entries[i].applied_dir != scene.layout_direction(i)) {
          work.push_back(i);
        }
      }
    }
  }
}

template <class Handle>
inline void collect_dirty_resource_work(const SceneReader& scene, const ResourceUsers& users,
                                        std::vector<uint32_t>& resource_work, BatchSyncState<Handle>& batch) {
  for (const uint32_t id : scene.dirty_resources()) {
    users.for_each_binding(id, [&](uint32_t view_idx, uint16_t slot) {
      if (slot == ResourceUsers::kCoreSlot || slot == ResourceUsers::kLegacyModuleSlot) {
        resource_work.push_back(view_idx);
      } else if (slot < 128u && scene.has_table(view_idx, static_cast<uint8_t>(slot))) {
        batch.res_dirty.push(static_cast<uint8_t>(slot), view_idx);
      }
    });
  }
}

template <class Entry, class ScheduleMoveFn>
inline void collect_moved_and_overlay_work(const SceneReader& scene, const TopLayerPolicy& prev_top_layer,
                                           const std::vector<Entry>& entries, uint32_t epoch,
                                           ScheduleMoveFn&& schedule_move) {
  for (const uint32_t i : scene.moved_indices()) {
    if (i < entries.size() && entries[i].stamp != epoch && scene.is_live(i) && !scene.is_inline(i)) {
      schedule_move(i);
    }
  }
  // Pure scroll/resize anchor updates may move an open overlay without marking it dirty/moved.
  for (const NvOverlayItem& ov : scene.overlays()) {
    const uint32_t oi = node_index(ov.node_id);
    const NvOverlayItem* was = prev_top_layer.find(ov.node_id);
    if (oi < entries.size() && entries[oi].live && entries[oi].stamp != epoch &&
        (was == nullptr || was->x != ov.x || was->y != ov.y || was->width != ov.width ||
         was->height != ov.height)) {
      schedule_move(oi);
    }
  }
}

template <class Adapter, class Handle, class FindFn>
inline void sync_top_layer_entries(const SceneReader& scene, Adapter& adapter, bool full,
                                   std::vector<NvOverlayItem>& overlays, TopLayerFacts& facts,
                                   std::vector<TopLayerEntry<Handle>>& top_layers,
                                   std::vector<TopLayerEntry<Handle>>& prev_top_layers,
                                   bool& top_layers_dirty, FindFn&& find_handle) {
  const auto ovs = scene.overlays();
  overlays.assign(ovs.begin(), ovs.end());
  facts = TopLayerFacts::of(scene.facts());
  if constexpr (TopLayerAdapter<Adapter>) {
    top_layers.clear();
    for (const NvOverlayItem& ov : ovs) top_layers.push_back(TopLayerEntry<Handle>{find_handle(ov.node_id), ov});
    if (full || top_layers_dirty || top_layers != prev_top_layers) {
      top_layers_dirty = false;
      adapter.set_top_layers(std::span<const TopLayerEntry<Handle>>(top_layers));
      prev_top_layers = top_layers;
    }
  }
}

template <class Adapter, class Handle>
inline void note_children_watcher_node(const SceneReader& scene, const Adapter& adapter,
                                       BatchSyncState<Handle>& batch, uint32_t idx) {
  if constexpr (TableWatchAdapter<Adapter>) {
    if (const NvNodeRow* r = scene.is_live(idx) ? scene.row(idx) : nullptr) {
      const uint32_t nid = make_node_id(idx, r->generation);
      adapter.for_each_children_watcher(*r, [&](uint8_t s) { batch.extra_dirty.push(s, nid); });
    }
  }
}

template <class Adapter, class Entry, class Handle>
inline void note_children_watchers(const SceneReader& scene, const Adapter& adapter,
                                   std::vector<Entry>& entries, std::vector<uint32_t>& typo_watchers,
                                   std::vector<uint32_t>& cascade, BatchSyncState<Handle>& batch,
                                   uint32_t epoch, bool incremental, uint32_t idx, const NvNodeRow& row) {
  if constexpr (TableWatchAdapter<Adapter>) {
    if (adapter.has_typography_watchers() && !entries[idx].watches_typo) {
      bool hit = false;
      adapter.for_each_typography_watcher(row, [&](uint8_t) { hit = true; });
      if (hit) {
        entries[idx].watches_typo = true;
        typo_watchers.push_back(idx);
      }
    }
    if (!incremental || !adapter.has_children_watchers()) return;
    const uint32_t nid = make_node_id(idx, row.generation);
    adapter.for_each_children_watcher(row, [&](uint8_t s) { batch.extra_dirty.push(s, nid); });
    const uint32_t pidx = node_index(row.parent);
    if (row.parent != 0u && scene.is_live(pidx) && scene.node_id(pidx) == row.parent) {
      note_children_watcher_node(scene, adapter, batch, pidx);
      if (pidx < entries.size() && entries[pidx].live && entries[pidx].batch_mounted &&
          entries[pidx].stamp != epoch) {
        cascade.push_back(pidx);
      }
    }
  }
}

}  // namespace detail

}  // namespace nv::host
