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
#include "detail/retained_tree_helpers.hpp"
#include "runtime_session.hpp"
#include "scene_nodes.hpp"
#include "top_layer_policy.hpp"

namespace nv::host {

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

    detail::collect_sync_work(scene, adapter, full, entries_, users_, typo_watchers_, work_, relink_,
                              [&](uint32_t i) { queue_destroy(i, adapter); });

    for (const uint32_t i : work_) {
      if (i < entries_.size() && entries_[i].stamp != epoch_) visit(scene, tables, adapter, i);
    }
    if (!full) {
      // Same id, new bytes: collect core/legacy users and per-table plugin bindings before `visit`
      // re-points the very lists being walked.
      detail::collect_dirty_resource_work(scene, users_, resource_work_, batch_);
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
      detail::collect_moved_and_overlay_work(scene, top_layer(), entries_, epoch_,
                                             [&](uint32_t i) { schedule_move(scene, tables, adapter, i); });
      drain_cascade(scene, tables, adapter);
    }
    batch_.flush_mounts(scene, tables, adapter);
    if constexpr (TableWatchAdapter<Adapter>) {
      if (!full && adapter.has_children_watchers()) {
        for (const uint32_t r : relink_) {
          detail::note_children_watcher_node(scene, adapter, batch_, detail::link_target(scene, entries_.size(), r));
        }
      }
    }
    if (!full) batch_.propagate_extra_watchers(scene, tables, adapter);
    batch_.collect_param_override_dirty(scene, adapter, full);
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
      const uint32_t i = detail::link_target(scene, entries_.size(), r);
      if (i < entries_.size() && entries_[i].linked != epoch_) {
        entries_[i].linked = epoch_;
        sync_children(scene, tables, adapter, i);
      }
    }
    relink_.clear();
    detail::sync_top_layer_entries(scene, adapter, full, overlays_, top_layer_facts_, top_layers_,
                                   prev_top_layers_, top_layers_dirty_, [&](uint32_t id) { return find(id); });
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
    has_scene_epoch_ = true;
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
    batch_.reset_param_overrides();
    users_.reset();
    initialized_ = false;
    has_scene_epoch_ = false;
    scene_epoch_ = 0u;
    last_frame_ = 0u;
  }

  /// `NvSceneView::scene_epoch` of the most recently mirrored scene, or `std::nullopt` before the
  /// first sync or after `clear()`. Preserved across `force_resync()`.
  [[nodiscard]] std::optional<uint32_t> scene_epoch() const noexcept {
    return has_scene_epoch_ ? std::optional<uint32_t>(scene_epoch_) : std::nullopt;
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
  using Entry = detail::RetainedTreeEntry<Handle>;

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

  void set_node_resources(uint32_t i, Adapter& adapter, const NodeData& node) {
    detail::bind_node_resources(users_, i, adapter, node);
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

  void note_children_watchers(const SceneReader& scene, const Adapter& adapter, uint32_t idx, const NvNodeRow& row) {
    detail::note_children_watchers(scene, adapter, entries_, typo_watchers_, cascade_, batch_, epoch_, incremental_, idx, row);
  }

  static uint8_t inherited_flags(const SceneReader& scene, const SceneTables& tables, uint32_t i) noexcept {
    return static_cast<uint8_t>((scene.layout_direction(i) & 0x3u) |
                                (effective_pointer_events_none(scene, tables.interaction, i) ? 0x4u : 0u) |
                                (effective_visibility_hidden(scene, tables.visual, i) ? 0x8u : 0u));
  }

  /// Mirrors `display: contents` node `i` (view-less): a node that just lost its box (or appeared)
  /// hands its children to its box ancestor (their local rects match their scene parent's).
  void visit_contents(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i,
                      const TextStyle& style) {
    Entry& e = entries_[i];
    const NvNodeRow& row = *scene.row(i);
    note_children_watchers(scene, adapter, i, row);
    const uint32_t id = make_node_id(i, row.generation);
    const bool entered = !e.contents || e.id != id;
    if (e.live) queue_destroy(i, adapter);  // box -> contents: its view goes, its children reattach
    if (entered) relink_.push_back(node_index(box_parent(scene, i, row)));
    users_.clear(i);
    const uint8_t flags = inherited_flags(scene, tables, i);
    const bool style_changed = entered || !detail::same_applied_style(e, style, flags);
    e.id = id; e.contents = true; detail::store_applied_style(e, style, flags);
    if (style_changed) {
      if (const auto kids = scene.node_children(i)) {
        for (const uint32_t child : *kids) cascade_.push_back(node_index(child));  // bounds-checked on pop
      }
    }
  }

  const TextStyle& resolve_style(const SceneReader& scene, const SceneTables& tables, uint32_t i) {
    return detail::resolve_inherited_style(scene, tables, entries_, chain_, epoch_, i);
  }

  void visit(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i,
             bool from_move = false) {
    Entry& e = entries_[i];
    e.stamp = epoch_;
    if (is_display_contents(scene, i)) {
      const TextStyle style = resolve_style(scene, tables, i);
      visit_contents(scene, tables, adapter, i, style);
      return;
    }
    if (batch_.try_visit_batch(
            scene, tables, adapter, mode_, e, i, from_move, users_, relink_, top_layers_dirty_,
            [&] { queue_destroy(i, adapter); },
            [&](bool was_live) {
              const TextStyle style = resolve_style(scene, tables, i);
              const uint8_t flags = inherited_flags(scene, tables, i);
              if (!was_live || !detail::same_applied_style(e, style, flags)) {
                const uint8_t prev_flags = e.applied_dir;
                detail::store_applied_style(e, style, flags);
                if (incremental_) {
                  if (const NvNodeRow* r = scene.row(i)) {
                    const uint32_t nid = make_node_id(i, r->generation);
                    if constexpr (TableWatchAdapter<Adapter>) if (adapter.has_typography_watchers()) {
                      adapter.for_each_typography_watcher(*r, [&](uint8_t s) { batch_.extra_dirty.push(s, nid); });
                    }
                    if constexpr (ExtraTableWatchAdapter<Adapter>) {
                      if (((prev_flags ^ flags) & 0x4u) != 0u && adapter.has_interaction_watchers()) {
                        adapter.for_each_interaction_watcher(*r, [&](uint8_t s) { batch_.extra_dirty.push(s, nid); });
                      }
                      if (((prev_flags ^ flags) & 0x8u) != 0u && adapter.has_visual_watchers()) {
                        adapter.for_each_visual_watcher(*r, [&](uint8_t s) { batch_.extra_dirty.push(s, nid); });
                      }
                    }
                  }
                }
                if (const auto kids = scene.node_children(i)) {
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
    const uint8_t flags = static_cast<uint8_t>((scene.layout_direction(i) & 0x3u) |
                                               (node.pointer_events_none ? 0x4u : 0u) |
                                               (node.visibility_hidden ? 0x8u : 0u));
    const bool style_changed = !e.live || !detail::same_applied_style(e, style, flags);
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
        top_layers_dirty_ = top_layers_dirty_ || scene.top_layer_state(node.id) == NV_TOP_LAYER_STATE_HOISTED;
      } else {
        e.tag = tag;
      }
      adapter.update(e.handle, node);
    }
    copy_entry_table_set<Adapter>(e, scene.row(i));
    set_node_resources(i, adapter, node);
    detail::store_applied_style(e, style, flags);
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
    detail::for_each_box_child(scene, i, entries_.size(), flat_, [&](uint32_t child) {
      if (scene.top_layer_state(child) == NV_TOP_LAYER_STATE_HOISTED) return;  // in the top layer
      if (Handle* h = find(child)) kids_.push_back(h);
    });
    adapter.set_children(*g, i == kRootIndex ? nullptr : &e.handle, std::span<Handle* const>(kids_));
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
  bool initialized_ = false, has_scene_epoch_ = false, incremental_ = false, top_layers_dirty_ = false;
};

}  // namespace nv::host
