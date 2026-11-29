// NVE host runtime: O(changed) retained native-view reconciler over `NveSceneView`.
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
// reading a resource listed in `dirty_resources` (image source, box shadows, background fill,
// `module_resource`: same id, new bytes) and descendants whose inherited typography changed get
// `update`. Inside `update`, an adapter may keep what it decoded from a resource only when
// `resource_unchanged(scene, id, applied_id)`: the same id (`id == applied_id`), an incremental
// sync (no frame gap or new epoch, whose dirty ids were never seen), and `!scene.resource_dirty(id)`.
// `moved_indices` (only the box relative to the parent changed; a moved node's descendants are
// not listed, so adapters position views relative to their parent) get `move`, which receives
// the node's `NodeGeometry` (identity and geometry only). Adapters without `move` get a full `update`
// instead. Views are keyed by node index and checked against the packed `NodeId` generation, so a
// recycled slot recreates its view.
//
// `NodeData` (and its `TextStyle::font_family`) borrows the scene: it is valid only inside the
// adapter call. The tree itself keeps no view into the scene across syncs.
#pragma once

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <vector>

#include "bound_table.hpp"
#include "resource_users.hpp"
#include "runtime_session.hpp"
#include "scene_nodes.hpp"

namespace nve::host {

/// `Adapter` repositions a view whose geometry alone changed.
template <class Adapter>
concept MovingAdapter = requires(Adapter& a, typename Adapter::Handle& h, const NodeGeometry& g) { a.move(h, g); };

/// `Adapter` reads one more resource per node than `NodeData` names (e.g. a canvas draw list).
template <class Adapter>
concept ModuleResourceAdapter = requires(Adapter& a, const NodeData& n) {
  { a.module_resource(n) } -> std::convertible_to<uint32_t>;
};

/// `Adapter` brackets every sync that reaches it (e.g. evicts per-resource caches when not
/// `incremental`, flushes deduplicated container work once in `finish_sync`).
template <class Adapter>
concept SyncHooksAdapter = requires(Adapter& a, const SceneReader& scene, bool incremental) {
  a.begin_sync(scene, incremental);
  a.finish_sync();
};

/// One realized open top-layer overlay handed to a `TopLayerAdapter` in back-to-front order.
template <class Handle>
struct TopLayerEntry {
  uint32_t node_id = 0u;
  Handle* handle = nullptr;
  float x = 0.0f;
  float y = 0.0f;
  float width = 0.0f;
  float height = 0.0f;
  bool is_modal = false;
  bool has_backdrop_scrim = false;
  bool light_dismiss = false;
  uint8_t layer = 0u;
  /// `NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE`: hosts forward `Escape` / Back as a `KeyDown`; the runtime
  /// closes the topmost escapable overlay (never a host-side close).
  bool close_on_escape = false;
  /// Scrim color (`NveOverlayItem::backdrop_color`, RGBA8888 `r | g<<8 | b<<16 | a<<24`), painted
  /// behind modal / scrim overlays.
  uint32_t backdrop_color = 0u;

  [[nodiscard]] bool operator==(const TopLayerEntry&) const noexcept = default;
};

/// `Adapter` mounts open top-layer overlays in a dedicated root overlay container above content.
template <class Adapter>
concept TopLayerAdapter = requires(Adapter& a, std::span<const TopLayerEntry<typename Adapter::Handle>> entries) {
  a.set_top_layers(entries);
};

/// Resource ids live node `n`'s views read: image source, box shadows, background fill, aria
/// relations, and the adapter's `module_resource`.
template <class Adapter>
[[nodiscard]] ResourceUsers::Ids node_resources(Adapter& adapter, const NodeData& n) {
  uint32_t module = 0u;
  if constexpr (ModuleResourceAdapter<Adapter>) module = adapter.module_resource(n);
  return {n.kind == NodeKind::Image ? n.image.src : 0u, n.visual.box_shadows, n.visual.background_fill,
          n.a11y.relations, module};
}

template <class Adapter>
class RetainedTree {
 public:
  using Handle = typename Adapter::Handle;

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
        self.resource_work_.clear();
        self.cascade_.clear();
        self.relink_.clear();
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

    const bool has_overlay_state = tables.overlay.slot().has_value() || !prev_overlays_.empty() || !scene.overlays().empty();
    if (full) {
      users_.reset();  // every live view re-registers below; stale epochs' ids are dropped
      for (uint32_t i = 0; i < entries_.size(); ++i) {
        const bool visible =
            scene.is_live(i) && !scene.is_inline(i) && (!has_overlay_state || !is_under_closed_overlay(scene, tables, i));
        const NveNodeRow* row = visible ? scene.row(i) : nullptr;
        if (entries_[i].mirrored() && (row == nullptr || node_generation(entries_[i].id) != row->generation)) {
          destroy(i, adapter);
        }
        if (row != nullptr && i != 0u) work_.push_back(i);
      }
    } else {
      for (const uint32_t id : scene.removed_ids()) {
        const uint32_t i = node_index(id);
        if (i < entries_.size() && entries_[i].mirrored() && entries_[i].id == id) destroy(i, adapter);
      }
      if (has_overlay_state) {
        // Open -> closed overlays: recursively destroy the entire realized subtree cleanly.
        for (const NveOverlayItem& prev : prev_overlays_) {
          if (scene.find_overlay(prev.node_id) == nullptr) {
            destroy_overlay_subtree(scene, prev.node_id, adapter);
          }
        }
      }
      for (const uint32_t i : scene.dirty_indices()) {
        if (i >= entries_.size()) continue;
        if (scene.is_live(i) && !scene.is_inline(i) &&
            (!has_overlay_state || !is_under_closed_overlay(scene, tables, i))) {
          work_.push_back(i);
        } else if (entries_[i].mirrored()) {
          // Transitioned to inline or under a closed overlay: destroy stale view & relink parent.
          const uint32_t parent = scene.row(i) != nullptr ? scene.row(i)->parent : 0u;
          destroy(i, adapter);
          if (parent != 0u) relink_.push_back(node_index(parent));
        }
      }
      if (has_overlay_state) {
        // Closed -> open overlays: realize overlay root + all live non-inline descendants.
        for (const NveOverlayItem& ov : scene.overlays()) {
          const uint32_t oi = node_index(ov.node_id);
          if (oi < entries_.size() && (!entries_[oi].live || entries_[oi].id != ov.node_id)) {
            enqueue_overlay_subtree(scene, tables, oi);
          }
        }
      }
    }

    for (const uint32_t i : work_) {
      if (i < entries_.size() && entries_[i].stamp != epoch_) visit(scene, tables, adapter, i);
    }
    if (!full) {
      // Same id, new bytes: re-apply every clean view that read it (collected first: `visit`
      // re-points the very lists being walked).
      for (const uint32_t id : scene.dirty_resources()) {
        users_.for_each_user(id, [&](uint32_t i) { resource_work_.push_back(i); });
      }
      for (const uint32_t i : resource_work_) {
        if (i < entries_.size() && entries_[i].live && entries_[i].stamp != epoch_ && scene.is_live(i) &&
            !scene.is_inline(i) && (!has_overlay_state || !is_under_closed_overlay(scene, tables, i))) {
          visit(scene, tables, adapter, i);
        }
      }
      resource_work_.clear();
    }
    // Inherited typography: a changed resolved style re-renders descendants until it stops changing.
    for (size_t q = 0; q < cascade_.size(); ++q) {
      const uint32_t i = cascade_[q];
      if (i < entries_.size() && entries_[i].stamp != epoch_ && scene.is_live(i) && !scene.is_inline(i) &&
          (!has_overlay_state || !is_under_closed_overlay(scene, tables, i))) {
        visit(scene, tables, adapter, i);
      }
    }
    cascade_.clear();
    if (!full) {
      for (const uint32_t i : scene.moved_indices()) {
        if (i < entries_.size() && entries_[i].stamp != epoch_ && scene.is_live(i) && !scene.is_inline(i) &&
            (!has_overlay_state || !is_under_closed_overlay(scene, tables, i))) {
          move(scene, tables, adapter, i);
        }
      }
      if (has_overlay_state) {
        // Pure scroll/resize anchor updates may move an open overlay without marking it dirty/moved.
        for (const NveOverlayItem& ov : scene.overlays()) {
          const uint32_t oi = node_index(ov.node_id);
          if (oi < entries_.size() && entries_[oi].live && entries_[oi].stamp != epoch_ &&
              overlay_rect_changed(ov)) {
            move(scene, tables, adapter, oi);
          }
        }
      }
    }
    // Children of every dirty node, plus the parents of views (re)created under a clean parent.
    for (const uint32_t i : work_) relink_.push_back(i);
    for (const uint32_t r : relink_) {
      const uint32_t i = link_target(scene, tables, r);
      if (i < entries_.size() && entries_[i].linked != epoch_) {
        entries_[i].linked = epoch_;
        sync_children(scene, tables, adapter, i);
      }
    }
    relink_.clear();
    if (has_overlay_state) {
      sync_top_layers(scene, adapter, full);
    }
    guard.active = false;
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

  /// Destroys every view.
  void clear(Adapter& adapter) {
    if constexpr (TopLayerAdapter<Adapter>) {
      if (!prev_top_layers_.empty()) {
        adapter.set_top_layers({});
      }
    }
    prev_overlays_.clear();
    top_layers_.clear();
    prev_top_layers_.clear();
    for (uint32_t i = 0; i < entries_.size(); ++i) {
      if (entries_[i].live) destroy(i, adapter);
    }
    initialized_ = false;
    incremental_ = false;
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

  /// Geometry-only `move`s of the last sync.
  [[nodiscard]] size_t moved() const noexcept { return moved_; }

  [[nodiscard]] size_t size() const noexcept {
    size_t n = 0u;
    for (const Entry& e : entries_) n += (e.live && node_index(e.id) != kRootIndex) ? 1u : 0u;
    return n;
  }

 private:
  struct Entry {
    uint32_t id = 0u;
    uint32_t tag = 0u;
    uint32_t stamp = 0u;     // last epoch this node was visited
    uint32_t resolved = 0u;  // epoch of `style`
    uint32_t linked = 0u;    // last epoch its children were handed to the adapter
    bool live = false;       // owns a view (`handle`)
    bool contents = false;   // mirrored `display: contents` node `id`: no view
    [[nodiscard]] bool mirrored() const noexcept { return live || contents; }
    Handle handle{};
    TextStyle style;             // resolved in epoch `resolved` (borrows that sync's scene)
    TextStyle applied;           // last style handed to the adapter, without `font_family`
    std::string applied_family;  // ... whose family is owned here
  };

  [[nodiscard]] static bool same_applied(const Entry& e, const TextStyle& s) noexcept {
    TextStyle bare = s;
    bare.font_family = {};
    return e.applied == bare && e.applied_family == s.font_family;
  }

  static void store_applied(Entry& e, const TextStyle& s) {
    e.applied = s;
    e.applied.font_family = {};
    e.applied_family.assign(s.font_family);
  }

  void destroy(uint32_t i, Adapter& adapter) {
    Entry& e = entries_[i];
    if (e.live && i != kRootIndex) adapter.destroy(e.id, e.handle);
    users_.clear(i);
    e.live = false;
    e.contents = false;
    e.handle = Handle{};
  }

  /// Calls `f(child)` for every scene child of live node `i` in document order, descending into
  /// `display: contents` children (their children take their place; iterative: deep chains safe).
  template <class F>
  void for_each_box_child(const SceneReader& scene, const SceneTables& tables, uint32_t i, F&& f) {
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
      const NveNodeRow* row = scene.is_inline(c) ? nullptr : scene.row(c);
      if (row != nullptr && row->generation == node_generation(child) && is_display_contents(tables, c) &&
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
  [[nodiscard]] uint32_t link_target(const SceneReader& scene, const SceneTables& tables, uint32_t i) const noexcept {
    if (i >= entries_.size() || scene.is_inline(i) || !is_display_contents(tables, i)) return i;
    const NveNodeRow* row = scene.row(i);
    return row != nullptr ? node_index(box_parent(scene, tables, i, *row)) : i;
  }

  /// Mirrors `display: contents` node `i` (view-less): a node that just lost its box (or appeared)
  /// hands its children to its box ancestor. Their frames need no extra pass: layout places a
  /// contents node's zero rect at its box ancestor's origin, so a child's rect relative to its scene
  /// parent (what `moved_indices` tracks) equals its `local` relative to the box ancestor.
  void visit_contents(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i,
                      const TextStyle& style) {
    Entry& e = entries_[i];
    const NveNodeRow& row = *scene.row(i);
    const uint32_t id = make_node_id(i, row.generation);
    const bool entered = !e.contents || e.id != id;
    if (e.live) destroy(i, adapter);  // box -> contents: its view goes, its children reattach
    if (entered) relink_.push_back(node_index(box_parent(scene, tables, i, row)));
    users_.clear(i);
    const bool style_changed = entered || !same_applied(e, style);
    e.id = id;
    e.contents = true;
    store_applied(e, style);
    if (style_changed) {
      for (const uint32_t child : scene.node_children(i).value_or(std::span<const uint32_t>())) {
        cascade_.push_back(node_index(child));  // bounds-checked on pop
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

  void visit(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i) {
    Entry& e = entries_[i];
    e.stamp = epoch_;
    const TextStyle style = resolve_style(scene, tables, i);
    if (is_display_contents(tables, i)) {
      visit_contents(scene, tables, adapter, i, style);
      return;
    }
    const NodeData node = read_node(scene, tables, i, style);
    const bool style_changed = !e.live || !same_applied(e, style);
    if (i == kRootIndex) {
      adapter.update_root(node);
      e.id = node.id;
      e.live = true;
    } else {
      const uint32_t tag = adapter.tag(node);
      e.contents = false;  // contents -> box: the new view adopts the children its ancestor held
      if (e.live && (e.id != node.id || e.tag != tag)) destroy(i, adapter);
      if (!e.live) {
        e.handle = adapter.create(node);
        e.id = node.id;
        e.tag = tag;
        e.live = true;
        // A new view joins its parent and adopts its children (also when recreated by a cascade).
        relink_.push_back(i);
        if (node.parent != 0u) relink_.push_back(node_index(node.parent));
      }
      adapter.update(e.handle, node);
    }
    users_.set(i, node_resources(adapter, node));
    store_applied(e, style);
    ++updated_;
    if (style_changed && !node.paragraph.has_value()) {
      for (const uint32_t child : node.children) cascade_.push_back(node_index(child));  // bounds-checked on pop
    }
  }

  /// A node whose geometry alone changed: `move` when its view is current, else a full visit.
  void move(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i) {
    Entry& e = entries_[i];
    if constexpr (MovingAdapter<Adapter>) {
      const std::optional<NodeGeometry> g = read_geometry(scene, tables, i);
      if (g && i != kRootIndex && e.live && e.id == g->id) {
        e.stamp = epoch_;
        adapter.move(e.handle, *g);
        ++moved_;
        return;
      }
    }
    visit(scene, tables, adapter, i);
  }

  /// Hands live node `i`'s child views to the adapter (`relink_` may name dead or recycled slots).
  void sync_children(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, uint32_t i) {
    Entry& e = entries_[i];
    if (!e.live || !scene.is_live(i) || scene.is_inline(i)) return;
    const std::optional<NodeGeometry> g = read_geometry(scene, tables, i);
    if (!g || g->id != e.id) return;
    kids_.clear();
    for_each_box_child(scene, tables, i, [&](uint32_t child) {
      if (tables.overlay.has(node_index(child))) return;  // hoisted into the top layer
      if (Handle* h = find(child)) kids_.push_back(h);
    });
    adapter.set_children(*g, i == kRootIndex ? nullptr : &e.handle, std::span<Handle* const>(kids_));
  }

  [[nodiscard]] bool is_under_closed_overlay(const SceneReader& scene, const SceneTables& tables,
                                             uint32_t index) const noexcept {
    if (!tables.overlay.slot().has_value()) return false;
    uint32_t cur = index;
    for (size_t hops = 0u; hops < entries_.size() && cur != 0u && cur != kRootIndex; ++hops) {
      const NveNodeRow* row = scene.row(cur);
      if (row == nullptr || !scene.is_live(cur)) return false;
      if (tables.overlay.has(cur)) {
        return scene.find_overlay(make_node_id(cur, row->generation)) == nullptr;
      }
      cur = node_index(row->parent);
    }
    return false;
  }

  [[nodiscard]] bool overlay_rect_changed(const NveOverlayItem& ov) const noexcept {
    for (const NveOverlayItem& prev : prev_overlays_) {
      if (prev.node_id == ov.node_id) {
        return prev.x != ov.x || prev.y != ov.y || prev.width != ov.width || prev.height != ov.height;
      }
    }
    return true;
  }

  void enqueue_overlay_subtree(const SceneReader& scene, const SceneTables& tables, uint32_t root_idx) {
    overlay_stack_.clear();
    overlay_stack_.push_back(root_idx);
    while (!overlay_stack_.empty()) {
      const uint32_t cur = overlay_stack_.back();
      overlay_stack_.pop_back();
      if (cur >= entries_.size() || !scene.is_live(cur) || scene.is_inline(cur)) continue;
      work_.push_back(cur);
      if (scene.paragraph_of(cur) != nullptr) continue;
      const auto children = scene.node_children(cur).value_or(std::span<const uint32_t>());
      for (const uint32_t child : children) {
        const uint32_t ci = node_index(child);
        if (ci < entries_.size() && !tables.overlay.has(ci)) {
          overlay_stack_.push_back(ci);
        }
      }
    }
  }

  void destroy_overlay_subtree(const SceneReader& scene, uint32_t root_id, Adapter& adapter) {
    const uint32_t root_idx = node_index(root_id);
    if (root_idx >= entries_.size()) return;
    overlay_stack_.clear();
    overlay_stack_.push_back(root_idx);
    while (!overlay_stack_.empty()) {
      const uint32_t cur = overlay_stack_.back();
      overlay_stack_.pop_back();
      if (cur >= entries_.size()) continue;
      if (scene.is_live(cur)) {
        const auto children = scene.node_children(cur).value_or(std::span<const uint32_t>());
        for (const uint32_t child : children) {
          const uint32_t ci = node_index(child);
          // View-less `display: contents` entries are walked through: their descendants own views.
          if (ci < entries_.size() && entries_[ci].mirrored() && entries_[ci].id == child) {
            overlay_stack_.push_back(ci);
          }
        }
      }
      if (entries_[cur].mirrored() && (cur != root_idx || entries_[cur].id == root_id)) {
        destroy(cur, adapter);
      }
    }
  }

  void sync_top_layers(const SceneReader& scene, Adapter& adapter, bool full) {
    const auto ovs = scene.overlays();
    prev_overlays_.assign(ovs.begin(), ovs.end());
    if constexpr (TopLayerAdapter<Adapter>) {
      top_layers_.clear();
      for (const NveOverlayItem& ov : ovs) {
        if (Handle* h = find(ov.node_id)) {
          top_layers_.push_back(TopLayerEntry<Handle>{
              ov.node_id,
              h,
              ov.x,
              ov.y,
              ov.width,
              ov.height,
              SceneReader::is_modal(ov),
              (ov.flags & NVE_OVERLAY_FLAG_BACKDROP_SCRIM) != 0u,
              (ov.flags & NVE_OVERLAY_FLAG_LIGHT_DISMISS) != 0u,
              ov.layer,
              SceneReader::close_on_escape(ov),
              ov.backdrop_color,
          });
        }
      }
      if (full || top_layers_ != prev_top_layers_) {
        adapter.set_top_layers(std::span<const TopLayerEntry<Handle>>(top_layers_));
        prev_top_layers_ = top_layers_;
      }
    }
  }

  std::vector<Entry> entries_;
  ResourceUsers users_;
  std::vector<uint32_t> work_;
  std::vector<uint32_t> resource_work_;
  std::vector<uint32_t> cascade_;
  std::vector<uint32_t> relink_;
  std::vector<uint32_t> chain_;
  std::vector<std::span<const uint32_t>> flat_;
  std::vector<Handle*> kids_;
  std::vector<uint32_t> overlay_stack_;
  std::vector<NveOverlayItem> prev_overlays_;
  std::vector<TopLayerEntry<Handle>> top_layers_;
  std::vector<TopLayerEntry<Handle>> prev_top_layers_;
  uint64_t last_frame_ = 0u;
  uint32_t scene_epoch_ = 0u;
  uint32_t epoch_ = 0u;
  size_t updated_ = 0u;
  size_t moved_ = 0u;
  bool initialized_ = false;
  bool incremental_ = false;
};

}  // namespace nve::host
