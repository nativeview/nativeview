// NV host runtime: O(changed) retained native-view reconciler over `NvSceneView`.
//
// Mirrors the published scene into one native view per live box-generating node through an
// `Adapter` (a `display: contents` node gets none: its children join its nearest box-generating
// ancestor in document order, positioned relative to it, see `NodeGeometry::parent`):
//
//   using Handle = ...;                                        // default-constructible, movable
//   uint32_t tag(const NodeData&);                             // view type; a change recreates it
//   Handle create(const NodeData&);                            // every non-root node
//   void update(Handle&, const NodeData&);                     // after create and on every change
//   void move(Handle&, const NodeGeometry&);                   // optional: geometry-only change
//   void update_root(const NodeData&);                         // root node (the host's own view)
//   void destroy(uint32_t id, Handle&);
//   void set_children(const NodeGeometry& parent, Handle* parent_view /* null for root */,
//                     std::span<Handle* const> kids);           // in scene child order, with
//                                                              // contents children flattened
//   uint32_t module_resource(const NodeData&);                 // optional: resource id a module
//                                                              // table attaches (canvas draw list)
//   void begin_sync(const SceneReader&, bool incremental);     // optional: before the first
//                                                              // adapter call of a non-empty sync
//   void finish_sync();                                        // optional: after its last call
//                                                              // (flush batched container work)
//
// The first sync, any `frame_id` that is not the next one (a regression, or a skipped frame whose
// change sets were never seen), and any new `scene_epoch` (the runtime discarded its scene: app
// attach / swap / detach, pairing, keyframe; ids may reappear without removals) visit every live
// node, keeping views whose node, generation and tag still match. Afterwards a sync costs
// O(changed): `removed_ids`, `dirty_indices` (created, or row, tables or children changed), views
// reading a resource listed in `dirty_resources` (box shadows, background fill, `module_resource`:
// same id, new bytes) and descendants whose inherited typography changed get `update`. Inside `update`, an adapter may keep what it decoded from a resource only when
// `resource_unchanged(scene, id, applied_id)`: the same id (`id == applied_id`), an incremental
// sync (no frame gap or new epoch, whose dirty ids were never seen), and `!scene.resource_dirty(id)`.
// `moved_indices` (only the box relative to the parent changed; a moved node's descendants are
// not listed, so adapters position views relative to their parent) get `move`, which receives
// the node's `NodeGeometry` (identity and geometry only). Adapters without `move` get a full `update`
// instead. Views are keyed by node index and checked against the packed `NodeId` generation, so a
// recycled slot recreates its view.
//
// `NodeData` (and its `TextStyle::font_family`) borrows the scene: valid only inside the adapter call.
#pragma once

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <vector>

#include "bound_table.hpp"
#include "detail/resource_users.hpp"
#include "detail/retained_tree_batch.hpp"
#include "runtime_session.hpp"
#include "scene_nodes.hpp"
#include "top_layer_policy.hpp"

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

/// The core resource ids live node `n` reads (box shadows, background fill, aria relations; padded
/// to `ResourceUsers::kCoreSlots` = 4; plugin resources live in `ResourceUsers`'s overflow pool).
[[nodiscard]] inline ResourceUsers::Ids core_node_resources(const NodeData& n) noexcept {
  return {n.visual.box_shadows, n.visual.background_fill, n.a11y.relations, n.visual.clip_path};
}

template <class Adapter>
class RetainedTree {
 public:
  using Handle = typename Adapter::Handle;

  explicit RetainedTree(TreeSyncMode mode = TreeSyncMode::RetainedView) noexcept : mode_(mode) {}

  void set_mode(TreeSyncMode mode) noexcept { mode_ = mode; }
  [[nodiscard]] TreeSyncMode mode() const noexcept { return mode_; }
  [[nodiscard]] const ResourceUsers& resource_users() const noexcept { return users_; }

  /// Reconciles `scene` (bound into `tables`); returns the number of views created or updated
  /// (`moved()` counts the geometry-only `move`s).
  size_t sync(const SceneReader& scene, SceneTables& tables, Adapter& adapter) {
    const bool same_epoch = initialized_ && scene.scene_epoch() == scene_epoch_;
    if (same_epoch && scene.frame_id() == last_frame_) {
      moved_ = 0u;
      return 0u;  // this frame is already mirrored
    }
    const bool full = !same_epoch || scene.frame_id() != last_frame_ + 1u;
    // Reset before any throwing work (`resize`, `reserve_views`, `begin_sync`) so an exception
    // before normal-path `finish_sync()` succeeds forces a full resync next time instead of skipping.
    initialized_ = false;
    incremental_ = false;
    tables.bind(scene);
    if (++epoch_ == 0u) {
      for (Entry& e : entries_) e.stamp = e.resolved = e.linked = 0u;
      epoch_ = 1u;
    }
    if (entries_.size() < scene.node_capacity()) entries_.resize(scene.node_capacity());
    users_.reserve_views(entries_.size());
    updated_ = 0u;
    moved_ = 0u;
    work_.clear();
    if constexpr (SyncHooksAdapter<Adapter>) adapter.begin_sync(scene, !full);
    struct SyncGuard {
      RetainedTree& self;
      Adapter& adapter;
      bool active = true;
      ~SyncGuard() {
        self.clear_scratch();
        if (active) {
          self.initialized_ = false;
          self.incremental_ = false;
          if constexpr (SyncHooksAdapter<Adapter>) {
            try {
              adapter.finish_sync();
            } catch (...) {
            }
          }
        }
      }
    } guard{*this, adapter};
    incremental_ = !full;

    if (full) {
      users_.reset(); typo_watchers_.clear();
      for (uint32_t i = 0; i < entries_.size(); ++i) {
        entries_[i].watches_typo = false;
        const NvNodeRow* row = scene.is_live(i) && !scene.is_inline(i) ? scene.row(i) : nullptr;
        if (entries_[i].mirrored() && (row == nullptr || node_generation(entries_[i].id) != row->generation)) {
          queue_destroy(i, adapter);
        }
        if (row != nullptr && i != 0u) work_.push_back(i);
      }
    } else {
      for (const uint32_t id : scene.removed_ids()) {
        const uint32_t i = node_index(id);
        if (i < entries_.size() && entries_[i].mirrored() && entries_[i].id == id) queue_destroy(i, adapter);
      }
      for (const uint32_t i : scene.dirty_indices()) {
        if (i >= entries_.size()) continue;
        if (scene.is_live(i) && !scene.is_inline(i)) {
          work_.push_back(i);
        } else if (entries_[i].mirrored()) {
          // Became inline (rendered by its paragraph): destroy the stale view and relink its parent.
          const uint32_t parent = scene.row(i) != nullptr ? scene.row(i)->parent : 0u;
          queue_destroy(i, adapter);
          if (parent != 0u) relink_.push_back(node_index(parent));
        }
      }
      if constexpr (TableWatchAdapter<Adapter>) if (adapter.has_typography_watchers()) {
        for (const uint32_t i : typo_watchers_) {
          if (i < entries_.size() && entries_[i].live && scene.is_live(i) && !scene.is_inline(i) &&
              entries_[i].applied_dir != scene.layout_direction(i)) work_.push_back(i);
        }
      }
    }

    for (const uint32_t i : work_) {
      if (i < entries_.size() && entries_[i].stamp != epoch_) visit(scene, tables, adapter, i);
    }
    if (!full) {
      // Same id, new bytes: collect core/legacy users and per-table plugin bindings before `visit`
      // re-points the very lists being walked.
      for (const uint32_t id : scene.dirty_resources()) {
        users_.for_each_binding(id, [&](uint32_t view_idx, uint16_t slot) {
          if (slot == ResourceUsers::kCoreSlot || slot == ResourceUsers::kLegacyModuleSlot) {
            resource_work_.push_back(view_idx);
          } else if (slot < 128u && scene.has_table(view_idx, static_cast<uint8_t>(slot))) {
            batch_.res_dirty.push(static_cast<uint8_t>(slot), view_idx);
          }
        });
      }
      for (const uint32_t i : resource_work_) {
        if (i < entries_.size() && entries_[i].live && entries_[i].stamp != epoch_ && scene.is_live(i) &&
            !scene.is_inline(i)) {
          visit(scene, tables, adapter, i);
        }
      }
      resource_work_.clear();
    }
    drain_cascade(scene, tables, adapter);
    if (!full) {
      for (const uint32_t i : scene.moved_indices()) {
        if (i < entries_.size() && entries_[i].stamp != epoch_ && scene.is_live(i) && !scene.is_inline(i)) {
          schedule_move(scene, tables, adapter, i);
        }
      }
      // Pure scroll/resize anchor updates may move an open overlay without marking it dirty/moved.
      const TopLayerPolicy prev = top_layer();
      for (const NvOverlayItem& ov : scene.overlays()) {
        const uint32_t oi = node_index(ov.node_id);
        const NvOverlayItem* was = prev.find(ov.node_id);
        if (oi < entries_.size() && entries_[oi].live && entries_[oi].stamp != epoch_ &&
            (was == nullptr || was->x != ov.x || was->y != ov.y || was->width != ov.width ||
             was->height != ov.height)) {
          schedule_move(scene, tables, adapter, oi);
        }
      }
      drain_cascade(scene, tables, adapter);
    }
    batch_.flush_mounts(scene, tables, adapter);
    if constexpr (TableWatchAdapter<Adapter>) {
      if (!full && adapter.has_children_watchers()) {
        for (const uint32_t r : relink_) note_children_watcher_node(scene, adapter, link_target(scene, r));
      }
    }
    if (!full) batch_.propagate_extra_watchers(scene, tables, adapter);
    batch_.res_dirty.finalize();
    batch_.removed_by_slot.finalize();
    batch_.extra_dirty.finalize();
    batch_.notify_paint_invalidations(scene, entries_, adapter);
    batch_.sync_tables(scene, tables, entries_, users_, adapter, full);
    if constexpr (MovingAdapter<Adapter>) {
      for (const uint32_t i : move_work_) {
        if (i < entries_.size() && entries_[i].stamp != epoch_ && scene.is_live(i) && !scene.is_inline(i)) {
          move_live(scene, tables, adapter, i);
        }
      }
      move_work_.clear();
    }
    // Children of every dirty node, plus the parents of views (re)created under a clean parent.
    for (const uint32_t i : work_) relink_.push_back(i);
    for (const uint32_t r : relink_) {
      const uint32_t i = link_target(scene, r);
      if (i < entries_.size() && entries_[i].linked != epoch_) {
        entries_[i].linked = epoch_;
        sync_children(scene, tables, adapter, i);
      }
    }
    relink_.clear();
    sync_top_layers(scene, adapter, full);
    guard.active = false;
    clear_scratch();
    if constexpr (SyncHooksAdapter<Adapter>) {
      try {
        adapter.finish_sync();
      } catch (...) {
        incremental_ = false;
        throw;
      }
    }
    scene_epoch_ = scene.scene_epoch();
    last_frame_ = scene.frame_id();
    initialized_ = true;
    return updated_;
  }

  void clear(Adapter& adapter) {
    if constexpr (TopLayerAdapter<Adapter>) {
      if (!prev_top_layers_.empty()) adapter.set_top_layers({});
    }
    overlays_.clear(); top_layer_facts_ = {}; top_layers_.clear(); prev_top_layers_.clear();
    incremental_ = false;
    for (uint32_t i = 0; i < entries_.size(); ++i) {
      if (entries_[i].live) queue_destroy(i, adapter);
      else entries_[i].contents = entries_[i].batch_mounted = false;
    }
    batch_.flush_unmounts(adapter);
    batch_.clear();
    users_.reset();
    initialized_ = false;
    last_frame_ = 0u;
  }

  /// Forces the next `sync()` to run a full pass (re-evaluating tags and recreating only views
  /// whose tag changed while keeping unchanged views intact).
  void force_resync() noexcept { initialized_ = false; }

  /// Every live view (ROOT excluded), attached or not.
  template <class Visit>
  void for_each_view(Visit&& visit) {
    for (Entry& e : entries_) {
      if (e.live && node_index(e.id) != kRootIndex) visit(e.handle);
    }
  }

  /// View of packed `NodeId` `id` (generation-checked).
  [[nodiscard]] Handle* find(uint32_t id) noexcept {
    const uint32_t i = node_index(id);
    return i < entries_.size() && entries_[i].live && entries_[i].id == id && i != kRootIndex
               ? &entries_[i].handle
               : nullptr;
  }

  /// During (or after) `sync` of `scene`: whether a view may keep what it decoded from resource
  /// `applied_id` now that its node reads `id` (same id, incremental sync, bytes not redefined).
  [[nodiscard]] bool resource_unchanged(const SceneReader& scene, uint32_t id,
                                        uint32_t applied_id) const noexcept {
    return incremental_ && id == applied_id && !scene.resource_dirty(id);
  }

  /// The shared top-layer policy over the open overlays of the last sync (back to front).
  [[nodiscard]] TopLayerPolicy top_layer() const noexcept { return TopLayerPolicy(overlays_, top_layer_facts_); }

  /// Geometry-only `move`s of the last sync.
  [[nodiscard]] size_t moved() const noexcept { return moved_; }

  [[nodiscard]] size_t size() const noexcept {
    size_t n = 0u;
    for (const Entry& e : entries_) n += (e.live && node_index(e.id) != kRootIndex) ? 1u : 0u;
    return n;
  }

 private:
  struct Entry {
    uint32_t id = 0u, tag = 0u, stamp = 0u, resolved = 0u, linked = 0u, batch_stamp = 0u;
    uint32_t table_set[4]{};
    bool live = false, contents = false, batch_mounted = false, watches_typo = false;
    [[nodiscard]] bool mirrored() const noexcept { return live || contents; }
    Handle handle{};
    TextStyle style, applied;
    std::string applied_family;
    uint8_t applied_dir = NV_LAYOUT_DIR_LTR;
  };

  void clear_scratch() noexcept {
    resource_work_.clear(); cascade_.clear(); move_work_.clear(); relink_.clear(); batch_.clear();
  }

  void drain_cascade(const SceneReader& scene, const SceneTables& tables, Adapter& adapter) {
    // Inherited typography: a changed resolved style re-renders descendants until it stops changing.
    for (size_t q = 0u; q < cascade_.size(); ++q) {
      const uint32_t i = cascade_[q];
      if (i < entries_.size() && entries_[i].stamp != epoch_ && scene.is_live(i) && !scene.is_inline(i)) {
        visit(scene, tables, adapter, i);
      }
    }
    cascade_.clear();
  }

  [[nodiscard]] static bool same_applied(const Entry& e, const TextStyle& s, uint8_t dir) noexcept {
    TextStyle bare = s; bare.font_family = {};
    return e.applied == bare && e.applied_family == s.font_family && e.applied_dir == dir;
  }
  static void store_applied(Entry& e, const TextStyle& s, uint8_t dir) {
    e.applied = s; e.applied.font_family = {};
    e.applied_family.assign(s.font_family); e.applied_dir = dir;
  }

  void set_node_resources(uint32_t i, Adapter& adapter, const NodeData& node) {
    users_.set(i, core_node_resources(node));
    const uint32_t fv = node.text_style.font_variations;
    if (fv != 0u) users_.set_extra(i, std::span<const uint32_t>(&fv, 1u), ResourceUsers::kCoreSlot);
    else users_.clear_slot(i, ResourceUsers::kCoreSlot);
    if constexpr (ModuleResourceAdapter<Adapter>) {
      const uint32_t mod = adapter.module_resource(node);
      if (mod != 0u) users_.set_extra(i, std::span<const uint32_t>(&mod, 1u), ResourceUsers::kLegacyModuleSlot);
      else users_.clear_slot(i, ResourceUsers::kLegacyModuleSlot);
    }
  }

  void destroy_immediate(uint32_t i, Adapter& adapter) {
    Entry& e = entries_[i];
    if (incremental_ && e.live) batch_.record_removed_tables(adapter, e.table_set, e.id);
    if (e.live && i != kRootIndex) adapter.destroy(e.id, e.handle);
    users_.clear(i);
    e.live = e.contents = e.batch_mounted = false;
    e.table_set[0] = e.table_set[1] = e.table_set[2] = e.table_set[3] = 0u;
    e.handle = Handle{};
  }

  void queue_destroy(uint32_t i, Adapter& adapter) {
    if (!batch_.try_queue_unmount(entries_[i], i, adapter, users_, incremental_)) {
      destroy_immediate(i, adapter);
    }
  }

  /// Calls `f(child)` for every scene child of live node `i` in document order, descending into
  /// `display: contents` children (their children take their place; iterative: deep chains safe).
  template <class F>
  void for_each_box_child(const SceneReader& scene, uint32_t i, F&& f) {
    if (scene.paragraph_of(i) != nullptr) return;  // inline descendants render in the paragraph
    flat_.clear();
    flat_.push_back(scene.node_children(i).value_or(std::span<const uint32_t>()));
    while (!flat_.empty()) {
      std::span<const uint32_t>& rest = flat_.back();
      if (rest.empty()) {
        flat_.pop_back();
        continue;
      }
      const uint32_t child = rest.front();
      rest = rest.subspan(1u);
      const uint32_t c = node_index(child);
      const NvNodeRow* row = scene.is_inline(c) ? nullptr : scene.row(c);
      if (row != nullptr && row->generation == node_generation(child) && is_display_contents(scene, c) &&
          flat_.size() <= entries_.size()) {
        if (scene.paragraph_of(c) == nullptr) {
          flat_.push_back(scene.node_children(c).value_or(std::span<const uint32_t>()));
        }
      } else {
        f(child);
      }
    }
  }

  /// The node whose native children `relink_` entry `i` changes: `i`, or for a live
  /// `display: contents` node its nearest box-generating ancestor.
  [[nodiscard]] uint32_t link_target(const SceneReader& scene, uint32_t i) const noexcept {
    if (i >= entries_.size() || scene.is_inline(i) || !is_display_contents(scene, i)) return i;
    const NvNodeRow* row = scene.row(i);
    return row != nullptr ? node_index(box_parent(scene, i, *row)) : i;
  }

  void note_children_watcher_node(const SceneReader& scene, const Adapter& adapter, uint32_t idx) {
    if constexpr (TableWatchAdapter<Adapter>) {
      if (const NvNodeRow* r = scene.is_live(idx) ? scene.row(idx) : nullptr) {
        const uint32_t nid = make_node_id(idx, r->generation);
        adapter.for_each_children_watcher(*r, [&](uint8_t s) { batch_.extra_dirty.push(s, nid); });
      }
    }
  }

  void note_children_watchers(const SceneReader& scene, const Adapter& adapter, uint32_t idx, const NvNodeRow& row) {
    if constexpr (TableWatchAdapter<Adapter>) {
      if (adapter.has_typography_watchers() && !entries_[idx].watches_typo) {
        bool hit = false; adapter.for_each_typography_watcher(row, [&](uint8_t) { hit = true; });
        if (hit) { entries_[idx].watches_typo = true; typo_watchers_.push_back(idx); }
      }
      if (!incremental_ || !adapter.has_children_watchers()) return;
      const uint32_t nid = make_node_id(idx, row.generation);
      adapter.for_each_children_watcher(row, [&](uint8_t s) { batch_.extra_dirty.push(s, nid); });
      const uint32_t pidx = node_index(row.parent);
      if (row.parent != 0u && scene.is_live(pidx) && scene.node_id(pidx) == row.parent) {
        note_children_watcher_node(scene, adapter, pidx);
        if (pidx < entries_.size() && entries_[pidx].live && entries_[pidx].batch_mounted && entries_[pidx].stamp != epoch_) cascade_.push_back(pidx);
      }
    }
  }
  /// Mirrors `display: contents` node `i` (view-less): a node that just lost its box (or appeared)
  /// hands its children to its box ancestor (their local rects match their scene parent's).
  void visit_contents(const SceneReader& scene, Adapter& adapter, uint32_t i,
                      const TextStyle& style) {
    Entry& e = entries_[i];
    const NvNodeRow& row = *scene.row(i);
    note_children_watchers(scene, adapter, i, row);
    const uint32_t id = make_node_id(i, row.generation);
    const bool entered = !e.contents || e.id != id;
    if (e.live) queue_destroy(i, adapter);  // box -> contents: its view goes, its children reattach
    if (entered) relink_.push_back(node_index(box_parent(scene, i, row)));
    users_.clear(i);
    const uint8_t dir = scene.layout_direction(i);
    const bool style_changed = entered || !same_applied(e, style, dir);
    e.id = id; e.contents = true; store_applied(e, style, dir);
    if (style_changed) {
      if (const auto kids = scene.node_children(i)) {
        for (const uint32_t child : *kids) cascade_.push_back(node_index(child));  // bounds-checked on pop
      }
    }
  }

  /// Resolved inherited style of live node `i`, memoized per epoch (iterative: deep trees safe).
  const TextStyle& resolve_style(const SceneReader& scene, const SceneTables& tables, uint32_t i) {
    chain_.clear();
    uint32_t cur = i;
    while (cur < entries_.size() && entries_[cur].resolved != epoch_ && scene.is_live(cur)) {
      chain_.push_back(cur);
      if (cur == kRootIndex || chain_.size() > entries_.size()) break;
      cur = node_index(scene.row(cur)->parent);
    }
    for (size_t k = chain_.size(); k-- > 0u;) {
      const uint32_t n = chain_[k];
      const uint32_t parent = n == kRootIndex ? 0u : node_index(scene.row(n)->parent);
      const bool has_parent = parent < entries_.size() && entries_[parent].resolved == epoch_ && parent != n;
      entries_[n].style = inherit_text_style(has_parent ? entries_[parent].style : TextStyle{}, tables, scene, n);
      entries_[n].resolved = epoch_;
    }
    return entries_[i].style;
  }

  void visit(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i,
             bool from_move = false) {
    Entry& e = entries_[i];
    e.stamp = epoch_;
    if (is_display_contents(scene, i)) {
      const TextStyle style = resolve_style(scene, tables, i);
      visit_contents(scene, adapter, i, style);
      return;
    }
    if (batch_.try_visit_batch(
            scene, tables, adapter, mode_, e, i, from_move, users_, relink_, top_layers_dirty_,
            [&] { queue_destroy(i, adapter); },
            [&](bool was_live) {
              const TextStyle style = resolve_style(scene, tables, i);
              const uint8_t dir = scene.layout_direction(i);
              if (!was_live || !same_applied(e, style, dir)) {
                store_applied(e, style, dir);
                if constexpr (TableWatchAdapter<Adapter>) if (incremental_ && adapter.has_typography_watchers()) {
                  if (const NvNodeRow* r = scene.row(i)) {
                    const uint32_t nid = make_node_id(i, r->generation);
                    adapter.for_each_typography_watcher(*r, [&](uint8_t s) { batch_.extra_dirty.push(s, nid); });
                  }
                }
                if (scene.paragraph_of(i) == nullptr) if (const auto kids = scene.node_children(i)) {
                  for (const uint32_t child : *kids) cascade_.push_back(node_index(child));
                }
              }
            })) {
      if (const NvNodeRow* r = scene.row(i)) note_children_watchers(scene, adapter, i, *r);
      ++updated_;
      return;
    }
    const TextStyle style = resolve_style(scene, tables, i);
    const NodeData node = read_node(scene, tables, i, style);
    const uint8_t dir = scene.layout_direction(i);
    const bool style_changed = !e.live || !same_applied(e, style, dir);
    if constexpr (TableWatchAdapter<Adapter>) if (const NvNodeRow* r = scene.row(i)) {
      note_children_watchers(scene, adapter, i, *r);
      if (incremental_ && style_changed && adapter.has_typography_watchers()) {
        adapter.for_each_typography_watcher(*r, [&](uint8_t s) { batch_.extra_dirty.push(s, node.id); });
      }
    }
    if (i == kRootIndex) {
      if (!e.live) batch_.mounted_nodes.push_back(node.id);
      adapter.update_root(node);
      e.id = node.id;
      e.live = true;
      e.batch_mounted = false;
    } else {
      uint32_t tag = 0u;
      if constexpr (SlotTagAdapter<Adapter>) {
        tag = make_node_tag(scene.row(i)->primary_slot, static_cast<uint16_t>(adapter.subtag(scene, tables, i)));
      } else {
        tag = adapter.tag(node);
      }
      e.contents = false;  // contents -> box: the new view adopts the children its ancestor held
      if (e.live && (e.id != node.id || should_recreate_node(adapter, mode_, e, tag, false))) queue_destroy(i, adapter);
      if (!e.live) {
        e.handle = adapter.create(node);
        e.id = node.id;
        e.tag = tag;
        e.live = true;
        e.batch_mounted = false;
        batch_.mounted_nodes.push_back(node.id);
        relink_.push_back(i);
        if (node.parent != 0u) relink_.push_back(node_index(node.parent));
        top_layers_dirty_ = top_layers_dirty_ || tables.overlay.has(i);
      } else {
        e.tag = tag;
      }
      adapter.update(e.handle, node);
    }
    copy_entry_table_set<Adapter>(e, scene.row(i));
    set_node_resources(i, adapter, node);
    store_applied(e, style, dir);
    ++updated_;
    if (style_changed && !node.paragraph.has_value()) {
      for (const uint32_t child : node.children) cascade_.push_back(node_index(child));  // bounds-checked on pop
    }
  }

  /// Defers live `MovingAdapter::move` until after `flush_mounts`, or falls back to `visit` now so
  /// any late-mounted batch views enter `flush_mounts` + `sync_tables` on the same frame.
  void schedule_move(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i) {
    if constexpr (MovingAdapter<Adapter>) {
      if (i != kRootIndex && entries_[i].live && entries_[i].id == scene.node_id(i)) {
        move_work_.push_back(i);
        return;
      }
    }
    visit(scene, tables, adapter, i, true);
  }

  void move_live(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i) {
    Entry& e = entries_[i];
    if (const std::optional<NodeGeometry> g = read_geometry(scene, tables, i); g && e.live && e.id == g->id) {
      e.stamp = epoch_;
      adapter.move(e.handle, *g);
      ++moved_;
    }
  }

  /// Hands live node `i`'s child views to the adapter (`relink_` may name dead or recycled slots).
  /// Only hoisted top-layer roots leave their parent: a closed overlay, or an open one an
  /// ancestor's `display: none` keeps out of the top layer, stays nested (hidden with it). The
  /// runtime dirties a node and its parent when its hoisting flips, so the parent relinks here.
  void sync_children(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i) {
    Entry& e = entries_[i];
    if (!e.live || !scene.is_live(i) || scene.is_inline(i)) return;
    const std::optional<NodeGeometry> g = read_geometry(scene, tables, i);
    if (!g || g->id != e.id) return;
    kids_.clear();
    for_each_box_child(scene, i, [&](uint32_t child) {
      if (scene.top_layer_state(child) == NV_TOP_LAYER_STATE_HOISTED) return;  // in the top layer
      if (Handle* h = find(child)) kids_.push_back(h);
    });
    adapter.set_children(*g, i == kRootIndex ? nullptr : &e.handle, std::span<Handle* const>(kids_));
  }

  /// Mirrors the open overlays (allocation-free once the vectors hold the largest overlay count)
  /// and hands the realized ones to the adapter when they changed.
  void sync_top_layers(const SceneReader& scene, Adapter& adapter, bool full) {
    const auto ovs = scene.overlays();
    overlays_.assign(ovs.begin(), ovs.end());
    top_layer_facts_ = TopLayerFacts::of(scene.facts());
    if constexpr (TopLayerAdapter<Adapter>) {
      top_layers_.clear();
      for (const NvOverlayItem& ov : ovs) top_layers_.push_back(TopLayerEntry<Handle>{find(ov.node_id), ov});
      if (full || top_layers_dirty_ || top_layers_ != prev_top_layers_) {
        top_layers_dirty_ = false;
        adapter.set_top_layers(std::span<const TopLayerEntry<Handle>>(top_layers_));
        prev_top_layers_ = top_layers_;
      }
    }
  }

  TreeSyncMode mode_ = TreeSyncMode::RetainedView;
  std::vector<Entry> entries_;
  ResourceUsers users_;
  std::vector<uint32_t> work_, resource_work_, cascade_, move_work_, relink_, chain_, typo_watchers_;
  std::vector<std::span<const uint32_t>> flat_;
  std::vector<Handle*> kids_;
  BatchSyncState<Handle> batch_;
  std::vector<NvOverlayItem> overlays_;
  TopLayerFacts top_layer_facts_;
  std::vector<TopLayerEntry<Handle>> top_layers_, prev_top_layers_;
  uint64_t last_frame_ = 0u;
  uint32_t scene_epoch_ = 0u, epoch_ = 0u;
  size_t updated_ = 0u, moved_ = 0u;
  bool initialized_ = false, incremental_ = false, top_layers_dirty_ = false;
};

}  // namespace nv::host
