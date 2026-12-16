#import "Animation.h"
#import <nv/apple/scene_reconciler.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/component_host.h>
#import <nv/apple/paint_host_view.h>
#import <nv/apple/prealloc_pool.h>
#import <nv/apple/scene_nodes.h>
#import <nv/apple/scroll_sync.h>
#import <nv/apple/table_plugin_registry.h>
#import <nv/apple/top_layer.h>

#include <nv/host/retained_tree.hpp>

#include <algorithm>
#include <cmath>
#include <exception>
#include <memory>
#include <span>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace apple = nv::apple;
namespace host = nv::host;
using apple::PluginKind; using apple::ComponentPlugin; using apple::NativeViewComponent;
using apple::NodeKind; using apple::NodeView; using apple::PaintComponent;
using apple::RegisteredComponent; using apple::TablePluginContext;
using host::MountItem; using host::NodeData; using host::NodeGeometry; using host::ResourceBinder;
using host::SceneReader; using host::SceneTables; using host::SyncItem;
using host::TableReader; using host::UnmountItem;

@interface NvAppleSceneReconciler ()
- (void)_invalidatePaintForNodeId:(uint32_t)nodeId;
@end

namespace {

CGRect cg_rect(const NvLayoutRect &r) { return CGRectMake(r.x, r.y, r.width, r.height); }
struct ScopedDisableActions {
  ScopedDisableActions() { [CATransaction begin]; [CATransaction setDisableActions:YES]; }
  ~ScopedDisableActions() { [CATransaction commit]; }
};

struct AppleView {
  NvPlatformView *view = nil;
  NodeKind kind = NodeKind::Container;
  uint32_t node_id = 0u;
  int32_t z_index = 0;
  float border_radius = 0.0f;
  std::shared_ptr<NativeViewComponent> native_plugin;
  std::shared_ptr<PaintComponent> paint_plugin;
  bool batch_mounted = false;
  bool scroll_queued = false;
  bool has_applied_scroll = false;
  float last_applied_scroll_x = 0.0f;
  float last_applied_scroll_y = 0.0f;
  uint32_t last_requested_scroll_seq = 0u;
  uint8_t last_subtag = 0u;
  bool scroll_seek_pending = false;
};

/// `RetainedTree` adapter over the UIKit / AppKit view adapter with O(1) 128-slot component
/// dispatch (`PaintComponent` + `NativeViewComponent`) and M2 batch reconciliation.
struct NvAppleAdapter {
  using Handle = AppleView;

  __weak id<NvAppleComponentViewAdapter> views;
  __weak NvAppleComponentHost *host;
  __weak NvAppleSceneReconciler *reconciler;
  NvAppleResourceProvider resources;
  NvAppleInvalidateNode invalidate_node;
  nv::host::RetainedTree<NvAppleAdapter> *tree = nullptr;
  const SceneReader *scene = nullptr;
  const SceneTables *tables = nullptr;
  nv::apple::TablePluginRegistry plugins;
  uint32_t last_paint_epoch = 0u;
  bool has_paint_epoch = false;
  bool current_sync_full = false;
  bool resync_subtag_needed = false;
  std::unordered_map<const void *, uint32_t> ids;
  std::unordered_set<uint32_t> chrome_synced_nodes;
  std::unordered_set<uint32_t> batch_extra_dirty;
  std::vector<uint32_t> view_updated_stamp;
  uint32_t sync_epoch = 0u;
  NSMutableSet<NvPlatformView *> *restack = [NSMutableSet set];
  std::vector<uint32_t> scroll_queue;
  std::vector<uint32_t> scrolled_nodes;
  std::vector<uint32_t> pending_scroll_seeks;
  std::unordered_set<const void *> keep;
  std::vector<NvPlatformView *> stack;
  nv::apple::TopLayerHost top_layer;
  std::vector<NvPlatformView *> top_views;
  std::vector<uint32_t> extra_paint_dirty;
  std::unordered_set<uint32_t> prepared_paint_nodes;
  host::ResourceUsers extra_paint_res_users;
  nv::apple::PreallocPoolHost prealloc;
  nv::apple::CompositorAnimApplier animations;

  void ensure_containers() { top_layer.ensure([views nvHostRootView]); }
  void resolve_style_resources(NodeView &v, const NvTextParagraphView *para = nullptr) const {
    nv::apple::resolve_node_style_resources(v, resources, para);
  }
  void note_parent_children_changed(uint32_t pid) {
    if (pid == 0u || tree == nullptr) return;
    if (AppleView *p = tree->find(pid)) {
      if (p->paint_plugin && p->paint_plugin->invalidates_on_children()) extra_paint_dirty.push_back(pid);
      if (p->native_plugin && p->native_plugin->invalidates_on_children() &&
          p->native_plugin->subtag(nv::host::node_index(pid)) != p->last_subtag) resync_subtag_needed = true;
    }
  }
  void note_superview_children_changed(NvPlatformView *v) {
    if (v == nil || v.superview == nil) return;
    if (const auto it = ids.find((__bridge const void *)v.superview); it != ids.end()) note_parent_children_changed(it->second);
  }

  void register_plugin(std::shared_ptr<ComponentPlugin> plugin) {
    if (plugins.add(std::move(plugin)) && tree != nullptr) tree->force_resync();
  }
  void register_lazy_plugin(apple::LazyPluginDescriptor desc) {
    if (plugins.add_lazy(desc) && tree != nullptr) tree->force_resync();
  }

  void begin_sync(const SceneReader &s, bool incremental) {
    ensure_containers();
    scene = &s;
    current_sync_full = !incremental;
    resync_subtag_needed = false;
    chrome_synced_nodes.clear(); batch_extra_dirty.clear(); extra_paint_dirty.clear(); prepared_paint_nodes.clear();
    if (++sync_epoch == 0u) { view_updated_stamp.assign(view_updated_stamp.size(), 0u); sync_epoch = 1u; }
    if (view_updated_stamp.size() < s.node_capacity()) view_updated_stamp.resize(s.node_capacity(), 0u);
    if (!has_paint_epoch || last_paint_epoch != s.scene_epoch()) {
      plugins.clear_paint_state();
      last_paint_epoch = s.scene_epoch();
      has_paint_epoch = true;
    }
    plugins.bind(s);
  }

  void finish_sync() {
    if (current_sync_full && scene != nullptr) plugins.prune_paint_state(*scene);
    if (!extra_paint_dirty.empty() && scene != nullptr && tables != nullptr) {
      plugins.resync_paint_nodes(*scene, *tables, extra_paint_dirty, prepared_paint_nodes, extra_paint_res_users, resources, invalidate_node);
    }
    extra_paint_dirty.clear(); prepared_paint_nodes.clear(); current_sync_full = false;
    for (NvPlatformView *container in restack) restack_managed(container);
    [restack removeAllObjects];
    for (const uint32_t id : scroll_queue) {
      if (AppleView *h = tree->find(id)) {
        h->scroll_queued = false;
        apple::update_scroll_content_size(views, *h, ids, [this](const AppleView &v) { return container_of(v); });
      }
    }
    scroll_queue.clear();
    apple::flush_scroll_offsets(views, scene, tree, pending_scroll_seeks, scrolled_nodes);
    if (scene != nullptr && tree != nullptr) {
      animations.sync(*scene, [this](uint32_t nid) { AppleView *h = tree->find(nid); return apple::anim_layer_for_view(h ? h->view : nil); });
    }
    scene = nullptr;
  }

  // MARK: M2 SlotTagAdapter / BatchMountAdapter / BatchChromeAdapter / TablePrepareAdapter / TableSyncAdapter

  [[nodiscard]] bool handles_slot_batch(uint8_t primary_slot) const noexcept {
    return plugins.has_slot(primary_slot);
  }

  [[nodiscard]] uint16_t subtag(const SceneReader &s, const SceneTables &tables, uint32_t index) const noexcept {
    const NvNodeRow *row = s.row(index);
    if (row == nullptr) return 0u;
    if (const RegisteredComponent *rc = plugins.at_slot(row->primary_slot)) {
      if (rc->plugin->kind() == PluginKind::Paint) {
        return static_cast<uint16_t>((rc->tag_id & 0x7Fu) << 8u);
      }
      const uint8_t sub = static_cast<const NativeViewComponent *>(rc->plugin.get())->subtag(index);
      return static_cast<uint16_t>(((rc->tag_id & 0x7Fu) << 8u) | sub);
    }
    if (const RegisteredComponent *mod = plugins.match_view_bitset(row->table_set)) {
      const uint8_t sub = static_cast<const NativeViewComponent *>(mod->plugin.get())->subtag(index);
      return static_cast<uint16_t>(0x8000u | ((mod->tag_id & 0x7Fu) << 8u) | sub);
    }
    return apple::core_node_subtag(s, tables, index);
  }

  void mount_batch(const SceneReader &s, const SceneTables &tables, uint8_t primary_slot,
                   std::span<MountItem<AppleView>> mounts) {
    const RegisteredComponent *rc = plugins.at_slot(primary_slot);
    if (rc == nullptr) {
      for (MountItem<AppleView> &m : mounts) {
        AppleView h{.view = [[NvPlatformView alloc] initWithFrame:CGRectZero], .node_id = m.id, .batch_mounted = true};
        ids[(__bridge const void *)h.view] = m.id;
        *m.handle = std::move(h);
      }
      return;
    }
    if (rc->plugin->kind() == PluginKind::Paint) {
      auto pc = std::static_pointer_cast<PaintComponent>(rc->plugin);
      for (MountItem<AppleView> &m : mounts) {
        NvApplePaintHostView *hostView = [[NvApplePaintHostView alloc] initWithFrame:CGRectZero];
        [hostView setPaintComponent:pc forNodeId:m.id];
        ids[(__bridge const void *)hostView] = m.id;
        *m.handle = AppleView{.view = hostView, .node_id = m.id, .paint_plugin = pc, .batch_mounted = true};
        sync_node_chrome(s, tables, *m.handle, m.index, true);
      }
      return;
    }
    auto nv = std::static_pointer_cast<NativeViewComponent>(rc->plugin);
    const bool wants_view = nv->needs_view_data();
    for (MountItem<AppleView> &m : mounts) {
      apple::NodeChrome chrome = apple::read_node_chrome(s, tables, m.index, wants_view);
      resolve_style_resources(chrome.view);
      const TablePluginContext ctx{&s, nullptr, &chrome.view, host, resources, m.id, m.index, &tables};
      NvPlatformView *view = nv->create_view(ctx) ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
      ids[(__bridge const void *)view] = m.id;
      *m.handle = AppleView{
          .view = view, .node_id = m.id, .native_plugin = nv, .batch_mounted = true, .last_subtag = nv->subtag(m.index)};
      chrome_synced_nodes.insert(m.id);
      apply_plugin_chrome(*m.handle, chrome.view);
      apply_z_and_place(*m.handle, chrome.view.style.z_index, chrome.geometry);
    }
  }

  void unmount_batch(uint8_t primary_slot, std::span<UnmountItem<AppleView>> unmounts) {
    (void)primary_slot;
    id<NvAppleComponentViewAdapter> adapter = views;
    const BOOL notifyDestroy = [adapter respondsToSelector:@selector(nvWillDestroyNativeView:forNodeId:)];
    for (UnmountItem<AppleView> &u : unmounts) {
      AppleView &h = u.handle;
      if (h.native_plugin != nullptr) {
        h.native_plugin->destroy_view(h.view, u.id);
      } else {
        if ([h.view isKindOfClass:[NvApplePaintHostView class]]) {
          [(NvApplePaintHostView *)h.view setPaintComponent:nullptr forNodeId:0u];
        }
        if (notifyDestroy) [adapter nvWillDestroyNativeView:h.view forNodeId:u.id];
      }
      note_superview_children_changed(h.view);
      nv::apple::reset_live_announcement_tracking(h.view);
      nv::apple::clear_node_accessibility_cache(h.view);
      animations.remove_node(u.id, h.view.layer);
      nv::apple::remove_layer_style(h.view.layer);
      ids.erase((__bridge const void *)h.view);
      [h.view removeFromSuperview];
      h = AppleView{};
    }
  }

  void apply_plugin_chrome(AppleView &h, const NodeView &v) {
#if TARGET_OS_OSX
    h.view.wantsLayer = YES;
#endif
    h.view.hidden = v.style.display_none ? YES : NO;
    if ([h.view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *c = (NvAppleContainerView *)h.view;
      c.nvVisibilityHidden = !v.style.visible;
      c.nvPointerEventsNone = v.style.pointer_events_none;
      c.nvHasClipPath = !v.style.clip_path_bytes.empty() ? YES : NO;
      c.nvHasBoxShape = !v.style.border_shape_bytes.empty() ? YES : NO;
    }
    h.border_radius = v.style.border_shape_bytes.empty() ? v.style.border_radius : 0.0f;
    apple::apply_common_layer_style(h.view.layer, v.style, v.frame.size, true);
    apple::apply_node_accessibility(h.view, v.kind, v.semantics);
  }

  void apply_z_and_place(AppleView &h, int32_t z, const NodeGeometry &g) {
    const bool restacked = h.z_index != z;
    h.z_index = z;
    place(h, g);
    if (restacked && h.view.superview != nil) [restack addObject:h.view.superview];
  }

  void sync_node_chrome(const SceneReader &s, const SceneTables &tables, AppleView &h, uint32_t index,
                        bool from_mount = false) {
    const bool want_view = h.native_plugin != nullptr && h.native_plugin->needs_view_data();
    apple::NodeChrome chrome = apple::read_node_chrome(s, tables, index, want_view);
    resolve_style_resources(chrome.view);
    const bool radius_changed = h.border_radius != chrome.view.style.border_radius;
    chrome_synced_nodes.insert(h.node_id);
    if (h.native_plugin != nullptr) {
      apply_plugin_chrome(h, chrome.view);
      apply_z_and_place(h, chrome.view.style.z_index, chrome.geometry);
      if (!from_mount && want_view) {
        h.native_plugin->update_view(h.view, TablePluginContext{&s, nullptr, &chrome.view, host, resources, h.node_id, index, &tables});
        if (index < view_updated_stamp.size()) view_updated_stamp[index] = sync_epoch;
      }
    } else {
      [views nvUpdateNativeView:h.view forNode:chrome.view];
      h.border_radius = chrome.view.style.border_shape_bytes.empty() ? chrome.view.style.border_radius : 0.0f;
      apply_z_and_place(h, chrome.view.style.z_index, chrome.geometry);
    }
    if (!from_mount && h.paint_plugin && (h.paint_plugin->watches_typography() || h.paint_plugin->invalidates_on_children())) extra_paint_dirty.push_back(h.node_id);
    note_parent_children_changed(chrome.geometry.parent);
    if (radius_changed && [h.view isKindOfClass:[NvApplePaintHostView class]]) {
      NvApplePaintHostView *pv = (NvApplePaintHostView *)h.view;
      if (pv.hasPaintPayload) [pv nvScheduleRedraw];
    }
  }

  [[nodiscard]] bool wants_table_prepare(uint8_t slot) const noexcept {
    return plugins.has_slot(slot);
  }

  void prepare_batch(const SceneReader &s, const SceneTables &tables, const TableReader &table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, ResourceBinder &binder) {
    const uint8_t slot = static_cast<uint8_t>(table.slot());
    if (PaintComponent *pc = plugins.paint_at(slot)) {
      if (pc->watches_typography() || pc->invalidates_on_children()) {
        prepared_paint_nodes.insert(dirty_owners.begin(), dirty_owners.end());
        prepared_paint_nodes.insert(resource_dirty_owners.begin(), resource_dirty_owners.end());
      }
      pc->prepare_batch(s, tables, table, dirty_owners, detached_owners, resource_dirty_owners,
                        binder, resources, invalidate_node, current_sync_full);
      return;
    }
    if (NativeViewComponent *nv = plugins.native_view_at(slot)) {
      for (const uint32_t nid : dirty_owners) {
        nv->bind_resources(nid, nv::host::node_index(nid), binder);
        if (!chrome_synced_nodes.contains(nid)) batch_extra_dirty.insert(nid);
      }
      for (const uint32_t nid : resource_dirty_owners) {
        if (!chrome_synced_nodes.contains(nid)) batch_extra_dirty.insert(nid);
      }
    }
  }

  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept {
    return plugins.native_view_at(slot) != nullptr;
  }

  [[nodiscard]] bool has_visual_watchers() const noexcept { return false; }
  [[nodiscard]] bool has_interaction_watchers() const noexcept { return plugins.has_native_views(); }
  template <class Fn> void for_each_visual_watcher(const NvNodeRow &, Fn &&) const noexcept {}
  template <class Fn> void for_each_interaction_watcher(const NvNodeRow &row, Fn &&fn) const { if (plugins.native_view_at(row.primary_slot) != nullptr) fn(row.primary_slot); }

  void sync_batch(const SceneReader &s, const SceneTables &tables, const TableReader &table,
                  std::span<const SyncItem<AppleView>> items, std::span<const uint32_t> detached_owners) {
    (void)detached_owners;
    NativeViewComponent *nv = plugins.native_view_at(static_cast<uint8_t>(table.slot()));
    if (nv == nullptr) return;
    const bool wants_view = nv->needs_view_data();
    for (const SyncItem<AppleView> &it : items) {
      if (it.handle == nullptr || !it.handle->batch_mounted || it.handle->native_plugin.get() != nv) continue;
      if (it.index < view_updated_stamp.size() && view_updated_stamp[it.index] == sync_epoch) continue;
      const auto chrome = wants_view ? std::optional<apple::NodeChrome>(apple::read_node_chrome(s, tables, it.index, true)) : std::nullopt;
      nv->update_view(it.handle->view, TablePluginContext{&s, nullptr, chrome ? &chrome->view : nullptr, host, resources, it.id, it.index, &tables});
    }
  }

  // MARK: Core node & priority-0 modifier (`nv.blur_surface`) callbacks

  uint32_t module_resource(const NodeData &n) const noexcept {
    const NvNodeRow *row = scene != nullptr ? scene->row(n.index) : nullptr;
    if (row == nullptr) return 0u;
    if (const RegisteredComponent *mod = plugins.match_view_bitset(row->table_set)) {
      return static_cast<const NativeViewComponent *>(mod->plugin.get())->resource_id(n.index);
    }
    return 0u;
  }

  Handle create(const NodeData &n) {
    const NvNodeRow *row = scene != nullptr ? scene->row(n.index) : nullptr;
    if (row != nullptr) {
      if (const RegisteredComponent *mod = plugins.match_view_bitset(row->table_set)) {
        auto nv = std::static_pointer_cast<NativeViewComponent>(mod->plugin);
        const NodeView v = nv::apple::node_view(n);
        const TablePluginContext ctx{scene, &n, &v, host, resources, n.id, n.index, tables};
        NvPlatformView *view = nv->create_view(ctx) ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
        ids[(__bridge const void *)view] = n.id;
        return AppleView{.view = view, .node_id = n.id, .native_plugin = std::move(nv), .last_subtag = nv->subtag(n.index)};
      }
    }
    NodeView proto{};
    proto.node_id = n.id;
    proto.kind = nv::apple::node_kind(n);
    proto.style.user_select = n.text_style.user_select;
    NvPlatformView *view = prealloc.acquire_for_node(proto) ?: [views nvCreateNativeViewForNode:proto] ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
    ids[(__bridge const void *)view] = n.id;
    return AppleView{.view = view, .kind = proto.kind, .node_id = n.id};
  }

  void update(Handle &h, const NodeData &n) {
    NodeView v = apple::node_view(n);
    resolve_style_resources(v, n.paragraph ? &*n.paragraph : nullptr);
    if (h.native_plugin != nullptr) {
      apply_plugin_chrome(h, v);
      apply_z_and_place(h, v.style.z_index, n);
      const TablePluginContext ctx{scene, &n, &v, host, resources, n.id, n.index, tables};
      h.native_plugin->update_view(h.view, ctx);
      note_parent_children_changed(n.parent);
      return;
    }
    if (h.kind == NodeKind::Scroll) {
      if (v.scroll_requested_seq == 0u) {
        h.last_requested_scroll_seq = 0u;
      } else if (v.scroll_requested_seq != h.last_requested_scroll_seq) {
        h.last_requested_scroll_seq = v.scroll_requested_seq;
        h.scroll_seek_pending = true;
        pending_scroll_seeks.push_back(h.node_id);
      }
    }
    [views nvUpdateNativeView:h.view forNode:v];
    h.border_radius = v.style.border_shape_bytes.empty() ? v.style.border_radius : 0.0f;
    apply_z_and_place(h, v.style.z_index, n);
    note_parent_children_changed(n.parent);
  }

  void move(Handle &h, const NodeGeometry &g) { place(h, g); }

  void update_root(const NodeData &n) {
    NvPlatformView *root = [views nvHostRootView];
#if TARGET_OS_OSX
    root.wantsLayer = YES;
#endif
    NodeView v = nv::apple::node_view(n);
    resolve_style_resources(v);
    nv::apple::apply_common_layer_style(root.layer, v.style, root.bounds.size);
  }

  void destroy(uint32_t node_id, Handle &h) {
    const bool can_recycle = h.native_plugin == nullptr && h.paint_plugin == nullptr &&
                             (h.kind == NodeKind::Container || h.kind == NodeKind::Text);
    if (h.native_plugin != nullptr) {
      h.native_plugin->destroy_view(h.view, node_id);
    } else {
      id<NvAppleComponentViewAdapter> adapter = views;
      if ([adapter respondsToSelector:@selector(nvWillDestroyNativeView:forNodeId:)]) {
        [adapter nvWillDestroyNativeView:h.view forNodeId:node_id];
      }
    }
    note_superview_children_changed(h.view);
    nv::apple::reset_live_announcement_tracking(h.view);
    nv::apple::remove_layer_style(h.view.layer);
    ids.erase((__bridge const void *)h.view);
    [h.view removeFromSuperview];
    if (can_recycle && nv::apple::prepare_view_for_recycle(h.kind, h.view)) {
      (void)prealloc.recycle_view(h.kind, h.view);
    } else {
      nv::apple::clear_node_accessibility_cache(h.view);
    }
    h = AppleView{};
  }

  void set_children(const NodeGeometry &, Handle *parent, std::span<Handle *const> kids) {
    if (parent == nullptr) ensure_containers();
    NvPlatformView *container =
        parent != nullptr ? container_of(*parent) : (top_layer.content ?: [views nvHostRootView]);
    std::vector<const AppleView *> sorted(kids.begin(), kids.end());
    std::stable_sort(sorted.begin(), sorted.end(),
                     [](const AppleView *a, const AppleView *b) { return a->z_index < b->z_index; });
    keep.clear();
    for (const AppleView *k : sorted) keep.insert((__bridge const void *)k->view);
    NSMutableArray<NvPlatformView *> *dropped = nil;
    for (NvPlatformView *kv in container.subviews) {
      const void *key = (__bridge const void *)kv;
      if (ids.count(key) == 0u || keep.count(key) != 0u) continue;
      if (dropped == nil) dropped = [NSMutableArray array];
      [dropped addObject:kv];
    }
    for (NvPlatformView *kv in dropped) nv::apple::detach_view(kv);
    for (const AppleView *k : sorted) {
      if (k->view.superview == container) continue;
      [container addSubview:k->view];
      nv::apple::sync_outline_layer_host(k->view.layer);
    }
    order(container, sorted);
    if (parent != nullptr) queue_scroll(*parent);
    if (parent && parent->paint_plugin && parent->paint_plugin->invalidates_on_children()) extra_paint_dirty.push_back(parent->node_id);
  }

  void set_top_layers(std::span<const nv::host::TopLayerEntry<AppleView>> entries) {
    ensure_containers();
    top_views.clear();
    for (const auto &e : entries) top_views.push_back(e.handle != nullptr ? e.handle->view : nil);
    top_layer.set(tree->top_layer(), top_views);
  }

 private:
  NvPlatformView *container_of(const AppleView &h) {
    if (h.native_plugin != nullptr) return h.native_plugin->child_container(h.view) ?: h.view;
    id<NvAppleComponentViewAdapter> adapter = views;
    if ([adapter respondsToSelector:@selector(nvChildContainerForParentView:)]) {
      return [adapter nvChildContainerForParentView:h.view] ?: h.view;
    }
    return h.view;
  }

  void place(AppleView &h, const NodeGeometry &g) {
    const CGRect local = cg_rect(g.local);
    const bool moved = nv::apple::set_view_frame(h.view, local);
    nv::apple::set_view_transform(h.view, g.transform);
    if (moved) {
      nv::apple::apply_corner_radius(h.view.layer, h.border_radius, local.size);
      nv::apple::sync_clip_path_mask(h.view.layer, local.size);
      nv::apple::sync_box_paint(h.view.layer, local.size);
    }
    nv::apple::sync_outline_layer_host(h.view.layer);
    if ([h.view conformsToProtocol:@protocol(NvContentBoxView)]) {
      [(id<NvContentBoxView>)h.view setNvContentBox:cg_rect(g.content)];
    }
    queue_scroll(h);
    if (g.parent != 0u) {
      if (AppleView *parent = tree->find(g.parent)) queue_scroll(*parent);
    }
  }

  void queue_scroll(AppleView &h) {
    if (h.kind != NodeKind::Scroll || h.scroll_queued) return;
    h.scroll_queued = true;
    scroll_queue.push_back(h.node_id);
  }

  void restack_managed(NvPlatformView *container) {
    std::vector<const AppleView *> sorted;
    for (NvPlatformView *kv in container.subviews) {
      const auto it = ids.find((__bridge const void *)kv);
      if (it == ids.end()) continue;
      if (const AppleView *h = tree->find(it->second)) sorted.push_back(h);
    }
    std::stable_sort(sorted.begin(), sorted.end(),
                     [](const AppleView *a, const AppleView *b) { return a->z_index < b->z_index; });
    order(container, sorted);
  }

  void order(NvPlatformView *container, const std::vector<const AppleView *> &sorted) {
    stack.clear();
    for (const AppleView *h : sorted) stack.push_back(h->view);
    nv::apple::stack_views(container, stack, [this](NvPlatformView *v) { return ids.count((__bridge const void *)v) != 0u; });
    if ([container isKindOfClass:[NvApplePaintHostView class]]) {
      [(NvApplePaintHostView *)container nvPromoteForegroundOverlay];
    }
  }
};

}  // namespace

@implementation NvAppleSceneReconciler {
  NvAppleAdapter _adapter;
  nv::host::RetainedTree<NvAppleAdapter> _tree;
  SceneTables _tables;
}

- (instancetype)initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter resources:(NvAppleResourceProvider)resources {
  if ((self = [super init])) {
    _adapter.views = adapter;
    _adapter.reconciler = self;
    _adapter.resources = [resources copy];
    __weak NvAppleSceneReconciler *weakSelf = self;
    _adapter.invalidate_node = ^(uint32_t nodeId) {
      if (NSThread.isMainThread) [weakSelf _invalidatePaintForNodeId:nodeId];
      else dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf _invalidatePaintForNodeId:nodeId]; });
    };
    _adapter.tree = &_tree;
    _adapter.tables = &_tables;
  }
  return self;
}

- (void)_invalidatePaintForNodeId:(uint32_t)nodeId {
  if (AppleView *h = _tree.find(nodeId); h != nullptr && [h->view isKindOfClass:[NvApplePaintHostView class]]) {
    [(NvApplePaintHostView *)h->view nvScheduleRedraw];
  }
}

- (nullable NvAppleComponentHost *)componentHost { return _adapter.host; }
- (void)setComponentHost:(nullable NvAppleComponentHost *)componentHost { _adapter.host = componentHost; }
- (NSUInteger)mountedViewCount { return _tree.size(); }
- (NSUInteger)preallocPoolCount { return _adapter.prealloc.count(); }
- (BOOL)needsIdlePrealloc { return _adapter.prealloc.needs_prealloc() ? YES : NO; }
- (nullable NvPlatformView *)contentContainerView { return _adapter.top_layer.content; }
- (nullable NvAppleOverlayContainerView *)overlayContainerView { return _adapter.top_layer.overlay; }
- (nv::host::TopLayerPolicy)topLayer { return _tree.top_layer(); }

- (NvPlatformView *)nativeViewForNodeId:(uint32_t)nodeId {
  const AppleView *h = _tree.find(nodeId);
  return h != nullptr ? h->view : nil;
}

- (uint32_t)nodeIdForNativeView:(NvPlatformView *)view {
  const auto it = _adapter.ids.find((__bridge const void *)view);
  return it != _adapter.ids.end() ? it->second : 0u;
}

- (void)recordNativeScrollOffset:(CGPoint)offset forNodeId:(uint32_t)nodeId {
  if (AppleView *h = _tree.find(nodeId)) {
    h->has_applied_scroll = true;
    h->last_applied_scroll_x = static_cast<float>(offset.x);
    h->last_applied_scroll_y = static_cast<float>(offset.y);
  }
}

- (BOOL)focusNodeId:(uint32_t)nodeId {
  AppleView *h = _tree.find(nodeId);
  return (h != nullptr && h->view != nil && h->native_plugin != nullptr && h->native_plugin->focus_view(h->view)) ? YES : NO;
}

- (BOOL)blurNodeId:(uint32_t)nodeId {
  AppleView *h = _tree.find(nodeId);
  return (h != nullptr && h->view != nil && h->native_plugin != nullptr && h->native_plugin->blur_view(h->view)) ? YES : NO;
}

- (uint32_t)focusedPluginNodeId {
  for (const auto &[rawView, nodeId] : _adapter.ids) {
    (void)rawView;
    const AppleView *h = _tree.find(nodeId);
    if (h != nullptr && h->view != nil && h->native_plugin != nullptr && h->native_plugin->is_view_focused(h->view)) return nodeId;
  }
  return 0u;
}

- (void)dealloc { _adapter.prealloc.drain(_adapter.views, false); }

- (void)clearNativeNodeViews {
  _tree.clear(_adapter);
  _adapter.animations.clear();
  nv::apple::remove_layer_style([_adapter.views nvHostRootView].layer);
  _adapter.prealloc.drain(_adapter.views, false);
  _adapter.plugins.clear_all_plugins();
  _adapter.has_paint_epoch = false;
  _adapter.top_layer.clear();
}

- (uint32_t)preallocateIdleViewsWithBudgetNs:(uint64_t)frameBudgetNs
                            lastFrameStartNs:(uint64_t)lastFrameStartNs
                              lastFrameEndNs:(uint64_t)lastFrameEndNs
                               factoryFailed:(nullable BOOL *)outFactoryFailed {
  const auto res = _adapter.prealloc.run_idle_slice(_adapter.views, frameBudgetNs, lastFrameStartNs, lastFrameEndNs);
  if (outFactoryFailed != nullptr) *outFactoryFailed = res.factory_failed ? YES : NO;
  return res.allocated;
}
- (NSUInteger)drainPreallocPool { return _adapter.prealloc.drain(_adapter.views, false); }
- (void)resumePreallocAfterMemoryPressure { _adapter.prealloc.resume(); }
- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level { _adapter.prealloc.drain(_adapter.views, true); _adapter.plugins.notify_memory_pressure(level); }
- (void)forceResync { _tree.force_resync(); }
- (void)registerTablePlugin:(std::shared_ptr<ComponentPlugin>)plugin { _adapter.register_plugin(std::move(plugin)); }
- (void)registerLazyTablePlugin:(apple::LazyPluginDescriptor)descriptor { _adapter.register_lazy_plugin(descriptor); }
- (NSUInteger)registeredPluginCount { return _adapter.plugins.registered_count(); }
- (NSUInteger)materializedPluginCount { return _adapter.plugins.materialized_count(); }

- (void)syncFromScene:(const SceneReader &)scene {
  if (_adapter.views == nil) return;
  const ScopedDisableActions disableActions;
  size_t updated = _tree.sync(scene, _tables, _adapter);
  if (_adapter.resync_subtag_needed) { _tree.force_resync(); updated += _tree.sync(scene, _tables, _adapter); }
  _lastReconciledDirtyCount = static_cast<uint32_t>(updated + _adapter.batch_extra_dirty.size());
  _lastReconciledMovedCount = static_cast<uint32_t>(_tree.moved());
  _lastReconciledRemovedCount = static_cast<uint32_t>(scene.removed_ids().size());
}

@end
