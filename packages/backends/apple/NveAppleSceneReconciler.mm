#import "NveAppleSceneReconciler.h"
#import "NveAppleComponentHost.h"
#import "NveAppleImageCache.h"
#import "NveApplePaintHostView.h"
#import "NveAppleSceneNodes.h"
#import "NveAppleScrollSync.h"
#import "NveAppleTablePluginRegistry.h"
#import "NveAppleTopLayer.h"

#include <nve/host/core_resources.hpp>
#include <nve/host/retained_tree.hpp>

#include <algorithm>
#include <cmath>
#include <exception>
#include <memory>
#include <span>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace apple = nve::apple;
namespace host = nve::host;
using apple::ComponentKind; using apple::ComponentPlugin; using apple::NativeViewComponent;
using apple::NodeKind; using apple::NodeView; using apple::PaintComponent;
using apple::RegisteredComponent; using apple::TablePluginContext;
using host::MountItem; using host::NodeData; using host::NodeGeometry; using host::ResourceBinder;
using host::SceneReader; using host::SceneTables; using host::SyncItem;
using host::TableReader; using host::UnmountItem;

@interface NveAppleSceneReconciler ()
- (BOOL)_deliverImage:(nullable NvePlatformImage *)image forNodeId:(uint32_t)nodeId
                 view:(NvePlatformView *)view epoch:(uint32_t)epoch
             resource:(uint32_t)resource seq:(uint64_t)seq;
- (void)_invalidatePaintForNodeId:(uint32_t)nodeId;
@end

namespace {

constexpr size_t kInlineImageCacheLimit = 256u;
CGRect cg_rect(const NveLayoutRect &r) { return CGRectMake(r.x, r.y, r.width, r.height); }

struct AppleView {
  NvePlatformView *view = nil;
  NodeKind kind = NodeKind::Container;
  uint32_t node_id = 0u;
  int32_t z_index = 0;
  id image = nil;
  uint32_t image_resource = 0u;
  uint32_t image_epoch = 0u;
  uint64_t image_request_seq = 0u;
  apple::ImageResizeMode image_fit = apple::ImageResizeMode::Cover;
  float image_border_radius = 0.0f;
  float border_radius = 0.0f;
  std::shared_ptr<NativeViewComponent> native_plugin;
  std::shared_ptr<PaintComponent> paint_plugin;
  bool batch_mounted = false;
  bool scroll_queued = false;
  bool has_applied_scroll = false;
  float last_applied_scroll_x = 0.0f;
  float last_applied_scroll_y = 0.0f;
  uint32_t last_requested_scroll_seq = 0u;
  bool scroll_seek_pending = false;
};

/// `RetainedTree` adapter over the UIKit / AppKit view adapter with O(1) 128-slot component
/// dispatch (`PaintComponent` + `NativeViewComponent`) and M2 batch reconciliation.
struct NveAppleAdapter {
  using Handle = AppleView;

  __weak id<NveAppleComponentViewAdapter> views;
  __weak NveAppleComponentHost *host;
  __weak NveAppleSceneReconciler *reconciler;
  NveAppleResourceProvider resources;
  NveAppleInvalidateNode invalidate_node;
  nve::host::RetainedTree<NveAppleAdapter> *tree = nullptr;
  const SceneReader *scene = nullptr;
  const SceneTables *tables = nullptr;
  nve::apple::TablePluginRegistry plugins;
  uint32_t last_paint_epoch = 0u;
  bool has_paint_epoch = false;
  bool current_sync_full = false;
  std::unordered_map<const void *, uint32_t> ids;
  std::unordered_map<uint32_t, id> inline_images;
  std::shared_ptr<nve::apple::AppleImageCache> encoded_images =
      std::make_shared<nve::apple::AppleImageCache>(64u, 32u * 1024u * 1024u);
  NSMutableSet<NvePlatformView *> *restack = [NSMutableSet set];
  std::vector<uint32_t> scroll_queue;
  std::vector<uint32_t> scrolled_nodes;
  std::vector<uint32_t> pending_scroll_seeks;
  std::unordered_set<const void *> keep;
  std::vector<NvePlatformView *> stack;
  nve::apple::TopLayerHost top_layer;
  std::vector<NvePlatformView *> top_views;
  std::vector<uint32_t> extra_paint_dirty;
  std::unordered_set<uint32_t> prepared_paint_nodes;
  host::ResourceUsers extra_paint_res_users;

  void ensure_containers() { top_layer.ensure([views nveHostRootView]); }
  void note_parent_children_changed(uint32_t pid) {
    if (pid == 0u || tree == nullptr) return;
    if (AppleView *p = tree->find(pid); p && p->paint_plugin && p->paint_plugin->invalidates_on_children()) extra_paint_dirty.push_back(pid);
  }
  void note_superview_children_changed(NvePlatformView *v) {
    if (v == nil || v.superview == nil) return;
    if (const auto it = ids.find((__bridge const void *)v.superview); it != ids.end()) note_parent_children_changed(it->second);
  }

  void register_plugin(std::shared_ptr<ComponentPlugin> plugin) {
    if (plugins.add(std::move(plugin)) && tree != nullptr) tree->force_resync();
  }

  void begin_sync(const SceneReader &s, bool incremental) {
    ensure_containers();
    scene = &s;
    current_sync_full = !incremental;
    extra_paint_dirty.clear();
    prepared_paint_nodes.clear();
    if (!has_paint_epoch || last_paint_epoch != s.scene_epoch()) {
      plugins.clear_paint_state();
      last_paint_epoch = s.scene_epoch();
      has_paint_epoch = true;
    }
    plugins.bind(s);
    if (!incremental) {
      inline_images.clear();
      return;
    }
    for (const uint32_t id : s.dirty_resources()) inline_images.erase(id);
  }

  void finish_sync() {
    if (current_sync_full && scene != nullptr) plugins.prune_paint_state(*scene);
    if (!extra_paint_dirty.empty() && scene != nullptr && tables != nullptr) {
      plugins.resync_paint_nodes(*scene, *tables, extra_paint_dirty, prepared_paint_nodes, extra_paint_res_users, resources, invalidate_node);
    }
    extra_paint_dirty.clear(); prepared_paint_nodes.clear(); current_sync_full = false;
    for (NvePlatformView *container in restack) restack_managed(container);
    [restack removeAllObjects];
    for (const uint32_t id : scroll_queue) {
      if (AppleView *h = tree->find(id)) {
        h->scroll_queued = false;
        apple::update_scroll_content_size(views, *h, ids, [this](const AppleView &v) { return container_of(v); });
      }
    }
    scroll_queue.clear();
    apple::flush_scroll_offsets(views, scene, tree, pending_scroll_seeks, scrolled_nodes);
    scene = nullptr;
  }

  // MARK: M2 SlotTagAdapter / BatchMountAdapter / BatchChromeAdapter / TablePrepareAdapter / TableSyncAdapter

  [[nodiscard]] bool handles_slot_batch(uint8_t primary_slot) const noexcept {
    return plugins.has_slot(primary_slot);
  }

  [[nodiscard]] uint16_t subtag(const SceneReader &s, const SceneTables &tables, uint32_t index) const noexcept {
    const NveNodeRow *row = s.row(index);
    if (row == nullptr) return 0u;
    if (const RegisteredComponent *rc = plugins.at_slot(row->primary_slot)) {
      if (rc->plugin->kind() == ComponentKind::Paint) {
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
        AppleView h;
        h.view = [[NvePlatformView alloc] initWithFrame:CGRectZero];
        h.node_id = m.id;
        h.batch_mounted = true;
        ids[(__bridge const void *)h.view] = m.id;
        *m.handle = std::move(h);
      }
      return;
    }
    if (rc->plugin->kind() == ComponentKind::Paint) {
      auto pc = std::static_pointer_cast<PaintComponent>(rc->plugin);
      for (MountItem<AppleView> &m : mounts) {
        NveApplePaintHostView *hostView = [[NveApplePaintHostView alloc] initWithFrame:CGRectZero];
        [hostView setPaintComponent:pc forNodeId:m.id];
        AppleView h;
        h.view = hostView;
        h.kind = NodeKind::Container;
        h.node_id = m.id;
        h.paint_plugin = pc;
        h.batch_mounted = true;
        ids[(__bridge const void *)hostView] = m.id;
        *m.handle = std::move(h);
        sync_node_chrome(s, tables, *m.handle, m.index, true);
      }
      return;
    }
    auto nv = std::static_pointer_cast<NativeViewComponent>(rc->plugin);
    for (MountItem<AppleView> &m : mounts) {
      const apple::NodeChrome chrome = apple::read_node_chrome(s, tables, m.index);
      const TablePluginContext ctx{&s, nullptr, &chrome.view, host, resources, m.id, m.index};
      AppleView h;
      h.view = nv->create_view(ctx) ?: [[NvePlatformView alloc] initWithFrame:CGRectZero];
      h.kind = NodeKind::Container;
      h.node_id = m.id;
      h.native_plugin = nv;
      h.batch_mounted = true;
      ids[(__bridge const void *)h.view] = m.id;
      *m.handle = std::move(h);
      apply_plugin_chrome(*m.handle, chrome.view);
      apply_z_and_place(*m.handle, chrome.view.style.z_index, chrome.geometry);
    }
  }

  void unmount_batch(uint8_t primary_slot, std::span<UnmountItem<AppleView>> unmounts) {
    (void)primary_slot;
    id<NveAppleComponentViewAdapter> adapter = views;
    const BOOL notifyDestroy = [adapter respondsToSelector:@selector(nveWillDestroyNativeView:forNodeId:)];
    for (UnmountItem<AppleView> &u : unmounts) {
      AppleView &h = u.handle;
      if (h.native_plugin != nullptr) {
        h.native_plugin->destroy_view(h.view, u.id);
      } else {
        if ([h.view isKindOfClass:[NveApplePaintHostView class]]) {
          [(NveApplePaintHostView *)h.view setPaintComponent:nullptr forNodeId:0u];
        }
        if (notifyDestroy) [adapter nveWillDestroyNativeView:h.view forNodeId:u.id];
      }
      note_superview_children_changed(h.view);
      ids.erase((__bridge const void *)h.view);
      [h.view removeFromSuperview];
      h = AppleView{};
    }
  }

  void apply_plugin_chrome(AppleView &h, const NodeView &v) {
#if TARGET_OS_OSX
    h.view.wantsLayer = YES;
#endif
    h.border_radius = v.style.border_radius;
    apple::apply_common_layer_style(h.view.layer, v.style, v.frame.size);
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
    const apple::NodeChrome chrome = apple::read_node_chrome(s, tables, index);
    const bool radius_changed = h.border_radius != chrome.view.style.border_radius;
    if (h.native_plugin != nullptr) {
      apply_plugin_chrome(h, chrome.view);
    } else {
      [views nveUpdateNativeView:h.view forNode:chrome.view image:nil];
      h.border_radius = chrome.view.style.border_radius;
    }
    apply_z_and_place(h, chrome.view.style.z_index, chrome.geometry);
    if (!from_mount && h.paint_plugin && (h.paint_plugin->watches_typography() || h.paint_plugin->invalidates_on_children())) extra_paint_dirty.push_back(h.node_id);
    note_parent_children_changed(chrome.geometry.parent);
    if (radius_changed && [h.view isKindOfClass:[NveApplePaintHostView class]]) {
      NveApplePaintHostView *pv = (NveApplePaintHostView *)h.view;
      if (pv.hasPaintPayload) [pv nveScheduleRedraw];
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
        binder.set_one(nid, nv->resource_id(nve::host::node_index(nid)));
      }
    }
  }

  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept {
    return plugins.native_view_at(slot) != nullptr;
  }

  void sync_batch(const SceneReader &s, const SceneTables &tables, const TableReader &table,
                  std::span<const SyncItem<AppleView>> items, std::span<const uint32_t> detached_owners) {
    (void)detached_owners;
    NativeViewComponent *nv = plugins.native_view_at(static_cast<uint8_t>(table.slot()));
    if (nv == nullptr) return;
    const bool wants_view = nv->needs_view_data();
    for (const SyncItem<AppleView> &it : items) {
      if (it.handle == nullptr || !it.handle->batch_mounted || it.handle->native_plugin.get() != nv) continue;
      if (wants_view) {
        const apple::NodeChrome chrome = apple::read_node_chrome(s, tables, it.index);
        const TablePluginContext ctx{&s, nullptr, &chrome.view, host, resources, it.id, it.index};
        nv->update_view(it.handle->view, ctx);
      } else {
        const TablePluginContext ctx{&s, nullptr, nullptr, host, resources, it.id, it.index};
        nv->update_view(it.handle->view, ctx);
      }
    }
  }

  // MARK: Core node & priority-0 modifier (`nve.blur_surface`) callbacks

  uint32_t module_resource(const NodeData &n) const noexcept {
    const NveNodeRow *row = scene != nullptr ? scene->row(n.index) : nullptr;
    if (row == nullptr) return 0u;
    if (const RegisteredComponent *mod = plugins.match_view_bitset(row->table_set)) {
      return static_cast<const NativeViewComponent *>(mod->plugin.get())->resource_id(n.index);
    }
    return 0u;
  }

  Handle create(const NodeData &n) {
    const NveNodeRow *row = scene != nullptr ? scene->row(n.index) : nullptr;
    if (row != nullptr) {
      if (const RegisteredComponent *mod = plugins.match_view_bitset(row->table_set)) {
        auto nv = std::static_pointer_cast<NativeViewComponent>(mod->plugin);
        const NodeView v = nve::apple::node_view(n);
        const TablePluginContext ctx{scene, &n, &v, host, resources, n.id, n.index};
        AppleView h;
        h.view = nv->create_view(ctx) ?: [[NvePlatformView alloc] initWithFrame:CGRectZero];
        h.kind = NodeKind::Container;
        h.node_id = n.id;
        h.native_plugin = std::move(nv);
        ids[(__bridge const void *)h.view] = n.id;
        return h;
      }
    }
    const NodeView v = nve::apple::node_view(n);
    AppleView h;
    h.view = [views nveCreateNativeViewForNode:v] ?: [[NvePlatformView alloc] initWithFrame:CGRectZero];
    h.kind = v.kind;
    h.node_id = n.id;
    ids[(__bridge const void *)h.view] = n.id;
    return h;
  }

  void update(Handle &h, const NodeData &n) {
    const NodeView v = apple::node_view(n);
    if (h.native_plugin != nullptr) {
      apply_plugin_chrome(h, v);
      const TablePluginContext ctx{scene, &n, &v, host, resources, n.id, n.index};
      h.native_plugin->update_view(h.view, ctx);
      apply_z_and_place(h, v.style.z_index, n);
      return;
    }
    if (v.image_resource == 0u) {
      h.image = nil;
      h.image_request_seq += 1u;
    } else if (h.image == nil || !tree->resource_unchanged(*scene, v.image_resource, h.image_resource)) {
      h.image_fit = v.image_fit;
      h.image_border_radius = v.style.border_radius;
      h.image_epoch = scene->scene_epoch();
      h.image_resource = v.image_resource;
      h.image = image_for(h, v);
    }
    h.image_resource = v.image_resource;
    if (h.kind == NodeKind::Scroll) {
      if (v.scroll_requested_seq == 0u) {
        h.last_requested_scroll_seq = 0u;
      } else if (v.scroll_requested_seq != h.last_requested_scroll_seq) {
        h.last_requested_scroll_seq = v.scroll_requested_seq;
        h.scroll_seek_pending = true;
        pending_scroll_seeks.push_back(h.node_id);
      }
    }
    [views nveUpdateNativeView:h.view forNode:v image:h.image];
    h.border_radius = v.style.border_radius;
    apply_z_and_place(h, v.style.z_index, n);
    note_parent_children_changed(n.parent);
  }

  void move(Handle &h, const NodeGeometry &g) { place(h, g); }

  void update_root(const NodeData &n) {
    NvePlatformView *root = [views nveHostRootView];
#if TARGET_OS_OSX
    root.wantsLayer = YES;
#endif
    nve::apple::apply_common_layer_style(root.layer, nve::apple::node_view(n).style, root.bounds.size);
  }

  void destroy(uint32_t node_id, Handle &h) {
    if (h.native_plugin != nullptr) {
      h.native_plugin->destroy_view(h.view, node_id);
    } else {
      id<NveAppleComponentViewAdapter> adapter = views;
      if ([adapter respondsToSelector:@selector(nveWillDestroyNativeView:forNodeId:)]) {
        [adapter nveWillDestroyNativeView:h.view forNodeId:node_id];
      }
    }
    note_superview_children_changed(h.view);
    h.image_request_seq += 1u;
    ids.erase((__bridge const void *)h.view);
    [h.view removeFromSuperview];
    h = AppleView{};
  }

  void set_children(const NodeGeometry &, Handle *parent, std::span<Handle *const> kids) {
    if (parent == nullptr) ensure_containers();
    NvePlatformView *container =
        parent != nullptr ? container_of(*parent) : (top_layer.content ?: [views nveHostRootView]);
    std::vector<const AppleView *> sorted(kids.begin(), kids.end());
    std::stable_sort(sorted.begin(), sorted.end(),
                     [](const AppleView *a, const AppleView *b) { return a->z_index < b->z_index; });
    keep.clear();
    for (const AppleView *k : sorted) keep.insert((__bridge const void *)k->view);
    NSMutableArray<NvePlatformView *> *dropped = nil;
    for (NvePlatformView *kv in container.subviews) {
      const void *key = (__bridge const void *)kv;
      if (ids.count(key) == 0u || keep.count(key) != 0u) continue;
      if (dropped == nil) dropped = [NSMutableArray array];
      [dropped addObject:kv];
    }
    for (NvePlatformView *kv in dropped) [kv removeFromSuperview];
    for (const AppleView *k : sorted) {
      if (k->view.superview != container) [container addSubview:k->view];
    }
    order(container, sorted);
    if (parent != nullptr) queue_scroll(*parent);
    if (parent && parent->paint_plugin && parent->paint_plugin->invalidates_on_children()) extra_paint_dirty.push_back(parent->node_id);
  }

  void set_top_layers(std::span<const nve::host::TopLayerEntry<AppleView>> entries) {
    ensure_containers();
    top_views.clear();
    for (const auto &e : entries) top_views.push_back(e.handle != nullptr ? e.handle->view : nil);
    top_layer.set(tree->top_layer(), top_views);
  }

 private:
  id image_for(AppleView &h, const NodeView &v) {
    const uint32_t resource = v.image_resource;
    if (const auto hit = inline_images.find(resource); hit != inline_images.end()) return hit->second;
    if (!resources) return nil;
    NSData *bytes = resources(resource, nve::host::kImageSrcKind.value);
    if (bytes == nil || bytes.length == 0u) return nil;
    const std::span<const uint8_t> raw(static_cast<const uint8_t *>(bytes.bytes), bytes.length);
    const std::optional<nve::host::ImageSource> src = nve::host::decode_image_src(raw);
    if (!src) return nil;

    const CGFloat scale = nve::apple::backing_scale(h.view);
    const CGSize targetPx = CGSizeMake(
        std::max<CGFloat>(0.0, v.frame.size.width * scale),
        std::max<CGFloat>(0.0, v.frame.size.height * scale));
    const uint64_t reqSeq = ++h.image_request_seq;
    const uint32_t reqNodeId = h.node_id;
    const uint32_t reqEpoch = h.image_epoch;
    __weak NveAppleSceneReconciler *weakRec = reconciler;
    __weak NvePlatformView *weakView = h.view;
    nve::apple::ImageSink sink = ^BOOL(NvePlatformImage *image) {
      NveAppleSceneReconciler *strongRec = weakRec;
      NvePlatformView *strongView = weakView;
      return strongRec != nil && strongView != nil &&
             [strongRec _deliverImage:image forNodeId:reqNodeId view:strongView epoch:reqEpoch resource:resource seq:reqSeq];
    };
    auto request = std::make_shared<nve::apple::ImageRequest>();
    request->target_px = targetPx;
    request->fit = v.image_fit;
    if (src->is_url()) {
      request->url = src->url;
      return nve::apple::issue_image_request(std::move(request), sink);
    }
    if (src->encoded.empty()) return nil;
    NSData *encData = [NSData dataWithBytes:src->encoded.data() length:src->encoded.size()];
    if (nve::apple::is_tiny_encoded(encData)) {
      id image = nve::apple::decode_image_data_scaled(encData, targetPx, v.image_fit);
      if (image != nil) {
        if (inline_images.size() >= kInlineImageCacheLimit) inline_images.clear();
        inline_images.emplace(resource, image);
      }
      return image;
    }
    request->encoded = encData;
    request->encoded_key = nve::apple::encoded_bytes_cache_key(src->encoded);
    request->encoded_cache = encoded_images;
    return nve::apple::issue_image_request(std::move(request), sink);
  }

  NvePlatformView *container_of(const AppleView &h) {
    if (h.native_plugin != nullptr) {
      return h.native_plugin->child_container(h.view) ?: h.view;
    }
    id<NveAppleComponentViewAdapter> adapter = views;
    if ([adapter respondsToSelector:@selector(nveChildContainerForParentView:)]) {
      return [adapter nveChildContainerForParentView:h.view] ?: h.view;
    }
    return h.view;
  }

  void place(AppleView &h, const NodeGeometry &g) {
    const CGRect local = cg_rect(g.local);
    if (!CGRectEqualToRect(h.view.frame, local)) {
      h.view.frame = local;
      nve::apple::apply_corner_radius(h.view.layer, h.border_radius, local.size);
    }
    if (h.kind == NodeKind::TextInput && [h.view conformsToProtocol:@protocol(NveContentBoxView)]) {
      [(id<NveContentBoxView>)h.view setNveContentBox:cg_rect(g.content)];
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

  void restack_managed(NvePlatformView *container) {
    std::vector<const AppleView *> sorted;
    for (NvePlatformView *kv in container.subviews) {
      const auto it = ids.find((__bridge const void *)kv);
      if (it == ids.end()) continue;
      if (const AppleView *h = tree->find(it->second)) sorted.push_back(h);
    }
    std::stable_sort(sorted.begin(), sorted.end(),
                     [](const AppleView *a, const AppleView *b) { return a->z_index < b->z_index; });
    order(container, sorted);
  }

  void order(NvePlatformView *container, const std::vector<const AppleView *> &sorted) {
    stack.clear();
    for (const AppleView *h : sorted) stack.push_back(h->view);
    nve::apple::stack_views(container, stack, [this](NvePlatformView *v) { return ids.count((__bridge const void *)v) != 0u; });
    if ([container isKindOfClass:[NveApplePaintHostView class]]) {
      [(NveApplePaintHostView *)container nvePromoteForegroundOverlay];
    }
  }
};

}  // namespace

@implementation NveAppleSceneReconciler {
  NveAppleAdapter _adapter;
  nve::host::RetainedTree<NveAppleAdapter> _tree;
  SceneTables _tables;
}

- (instancetype)initWithAdapter:(id<NveAppleComponentViewAdapter>)adapter resources:(NveAppleResourceProvider)resources {
  if ((self = [super init])) {
    _adapter.views = adapter;
    _adapter.reconciler = self;
    _adapter.resources = [resources copy];
    __weak NveAppleSceneReconciler *weakSelf = self;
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
  if (AppleView *h = _tree.find(nodeId); h != nullptr && [h->view isKindOfClass:[NveApplePaintHostView class]]) {
    [(NveApplePaintHostView *)h->view nveScheduleRedraw];
  }
}

- (BOOL)_deliverImage:(nullable NvePlatformImage *)image forNodeId:(uint32_t)nodeId
                 view:(NvePlatformView *)view epoch:(uint32_t)epoch
             resource:(uint32_t)resource seq:(uint64_t)seq {
  AppleView *h = _tree.find(nodeId);
  if (h == nullptr || h->view != view || h->image_epoch != epoch ||
      h->image_resource != resource || h->image_request_seq != seq) return NO;
  if (image == nil) return YES;
  h->image = image;
  if ([h->view isKindOfClass:[NvePlatformImageView class]]) {
    NvePlatformImageView *iv = (NvePlatformImageView *)h->view;
    iv.image = image;
    apple::apply_image_resize_mode(iv, h->image_fit, h->image_border_radius);
  }
  return YES;
}

- (nullable NveAppleComponentHost *)componentHost { return _adapter.host; }
- (void)setComponentHost:(nullable NveAppleComponentHost *)componentHost { _adapter.host = componentHost; }
- (NSUInteger)mountedViewCount { return _tree.size(); }
- (nullable NvePlatformView *)contentContainerView { return _adapter.top_layer.content; }
- (nullable NveAppleOverlayContainerView *)overlayContainerView { return _adapter.top_layer.overlay; }
- (nve::host::TopLayerPolicy)topLayer { return _tree.top_layer(); }

- (NvePlatformView *)nativeViewForNodeId:(uint32_t)nodeId {
  const AppleView *h = _tree.find(nodeId);
  return h != nullptr ? h->view : nil;
}

- (uint32_t)nodeIdForNativeView:(NvePlatformView *)view {
  const auto it = _adapter.ids.find((__bridge const void *)view);
  return it != _adapter.ids.end() ? it->second : 0u;
}

- (void)clearNativeNodeViews {
  _tree.clear(_adapter);
  _adapter.plugins.clear_paint_state();
  _adapter.has_paint_epoch = false;
  _adapter.top_layer.clear();
  _adapter.inline_images.clear();
  _adapter.encoded_images->clear();
}

- (void)clearInlineImages {
  _adapter.inline_images.clear();
  _adapter.encoded_images->clear();
}

- (void)forceResync { _tree.force_resync(); }

- (void)registerTablePlugin:(std::shared_ptr<ComponentPlugin>)plugin {
  _adapter.register_plugin(std::move(plugin));
}

- (void)syncFromScene:(const SceneReader &)scene {
  if (_adapter.views == nil) return;
  const size_t updated = _tree.sync(scene, _tables, _adapter);
  _lastReconciledDirtyCount = static_cast<uint32_t>(updated);
  _lastReconciledMovedCount = static_cast<uint32_t>(_tree.moved());
  _lastReconciledRemovedCount = static_cast<uint32_t>(scene.removed_ids().size());
}

@end
