#pragma once
#import "Animation.h"
#import "StackingPromotion.h"
#import <nv/apple/scene_reconciler.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/component_host.h>
#import <nv/apple/paint_host_view.h>
#import <nv/apple/prealloc_pool.h>
#import <nv/apple/scene_nodes.h>
#import <nv/apple/scroll_cull.h>
#import <nv/apple/scroll_sync.h>
#import <nv/apple/table_plugin_registry.h>
#import <nv/apple/top_layer.h>
#include <nv/host/retained_tree.hpp>
#include <nv/host/sticky.hpp>
#include <algorithm>
#include <cmath>
#include <exception>
#include <memory>
#include <optional>
#include <span>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace nv::apple::detail {

namespace apple = nv::apple;
namespace host = nv::host;
using apple::ComponentPlugin; using apple::NativeViewComponent; using apple::NodeKind;
using apple::NodeView; using apple::PaintComponent; using apple::PluginKind;
using apple::RegisteredComponent; using apple::TablePluginContext;
using host::MountItem; using host::NodeData; using host::NodeGeometry;
using host::ResourceBinder; using host::SceneReader; using host::SceneTables;
using host::SyncItem; using host::TableReader; using host::UnmountItem;

inline CGRect cg_rect(const NvLayoutRect &r) { return CGRectMake(r.x, r.y, r.width, r.height); }

struct ScopedDisableActions {
  ScopedDisableActions() {
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
  }
  ~ScopedDisableActions() { [CATransaction commit]; }
};

struct AppleView {
  NvPlatformView *view = nil;
  NodeKind kind = NodeKind::Container;
  uint32_t node_id = 0u, scene_parent_id = 0u;
  int64_t paint_rank = 0; int32_t layout_order = 0;
  float border_radius = 0.0f;
  std::shared_ptr<NativeViewComponent> native_plugin;
  std::shared_ptr<PaintComponent> paint_plugin;
  bool batch_mounted = false, scroll_queued = false, has_applied_scroll = false;
  float last_applied_scroll_x = 0.0f, last_applied_scroll_y = 0.0f;
  uint32_t last_requested_scroll_seq = 0u;
  uint8_t last_subtag = 0u, stacking_barrier_bits = 0u;
  bool scroll_seek_pending = false, last_scroll_is_rtl = false, scroll_range_dirty = false;
  bool culled = false, ordered_container = false, ordered_container_known = false;
  float last_scroll_max_x = -1.0f;
  uint32_t sibling_order = 0u, stacking_host_id = 0u;
  nv::host::StickyConstraint sticky{}; float sticky_dx = 0.0f, sticky_dy = 0.0f, rtl_origin_shift = 0.0f;
  CGRect base_frame = CGRectZero, promoted_base_frame = CGRectZero;
};

/// `RetainedTree` adapter over the UIKit / AppKit view adapter with O(1) 128-slot component
/// dispatch (`PaintComponent` + `NativeViewComponent`), M2 batch reconciliation, and
/// scroll-container viewport culling.
struct NvAppleAdapter {
  using Handle = AppleView;

  __weak id<NvAppleComponentViewAdapter> views;
  __weak NvAppleComponentHost *host;
  __weak NvAppleSceneReconciler *reconciler;
  NvAppleResourceProvider resources;
  nv::apple::ResourceSpanProvider span_resources{};
  NvAppleInvalidateNode invalidate_node;
  nv::host::RetainedTree<NvAppleAdapter> *tree = nullptr;
  const SceneReader *scene = nullptr;
  const SceneTables *tables = nullptr;
  std::span<const uint32_t> dirty_resources;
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
  std::vector<uint32_t> cull_relink_parents;
  std::unordered_set<const void *> keep;
  std::vector<NvPlatformView *> stack;
  nv::apple::TopLayerHost top_layer;
  std::vector<NvPlatformView *> top_views;
  std::vector<uint32_t> extra_paint_dirty;
  std::unordered_set<uint32_t> prepared_paint_nodes;
  host::ResourceUsers extra_paint_res_users;
  nv::apple::PreallocPoolHost prealloc;
  nv::apple::CompositorAnimApplier animations;
  bool skip_cull_sync = false;
  nv::apple::ScrollCullPlanner cull;
  nv::host::StickyScrollIndex sticky_index;
  nv::apple::ZoomTransitionHost *zoom = nullptr;
  nv::apple::DockedSheetHost *docked_sheet = nullptr;
  std::unordered_map<uint32_t, uint32_t> external_hosts;
  std::unordered_set<uint32_t> promoted_nodes, stacking_candidates, prev_anim_sc_nodes;
  std::unordered_map<uint32_t, std::vector<uint32_t>> promoted_by_host;
  std::vector<uint32_t> stacking_candidates_scratch;
  bool any_stacking_dirty_in_sync = false, skip_stacking_sync = false, force_resync_pending = false, has_synced_frame_id = false;
  uint64_t last_synced_frame_id = 0u;
  bool root_ordered_container = false, root_ordered_known = false;
  uint32_t focused_node_id = 0u;

  bool is_externally_hosted(uint32_t node_id) const noexcept {
    return (zoom != nullptr && zoom->is_presenting(node_id)) ||
           (docked_sheet != nullptr && docked_sheet->is_presenting(node_id)) ||
           external_hosts.contains(node_id);
  }
  void set_externally_hosted(uint32_t node_id, bool hosted) {
    if (node_id == 0u) return;
    if (hosted) { ++external_hosts[node_id]; return; }
    if (const auto it = external_hosts.find(node_id); it != external_hosts.end()) {
      if (it->second <= 1u) external_hosts.erase(it); else --it->second;
    }
  }

  void ensure_containers() { top_layer.ensure([views nvHostRootView]); }
  void resolve_style_resources(NodeView &v, const NvTextParagraphView *para = nullptr) const {
    if (scene != nullptr) {
      v.style.scene_epoch = scene->scene_epoch();
      const auto is_dirty = [this](uint32_t rid) noexcept {
        return rid != 0u && std::ranges::find(dirty_resources, rid) != dirty_resources.end();
      };
      v.style.clip_path_dirty = is_dirty(v.style.clip_path_res);
      v.style.border_shape_dirty = is_dirty(v.style.border_shape_res); v.style.mask_image_dirty = is_dirty(v.style.mask_image_res);
    }
    if (span_resources) nv::apple::resolve_node_style_resources(v, span_resources, para);
    else nv::apple::resolve_node_style_resources(v, resources, para);
  }
  void note_parent_children_changed(uint32_t pid) {
    if (pid == 0u || tree == nullptr) return;
    if (AppleView *p = tree->find(pid)) {
      if (p->paint_plugin && p->paint_plugin->invalidates_on_children()) extra_paint_dirty.push_back(pid);
      if (p->native_plugin && p->native_plugin->invalidates_on_children() &&
          p->native_plugin->subtag(nv::host::node_index(pid)) != p->last_subtag) {
        resync_subtag_needed = true;
      }
    }
  }
  void note_logical_parent_children_changed(const AppleView &h) {
    if (h.scene_parent_id != 0u) { note_parent_children_changed(h.scene_parent_id); return; }
    if (h.view == nil || h.view.superview == nil) return;
    if (const auto it = ids.find((__bridge const void *)h.view.superview); it != ids.end()) note_parent_children_changed(it->second);
  }
  void register_plugin(std::shared_ptr<ComponentPlugin> plugin) { if (plugins.add(std::move(plugin)) && tree != nullptr) { force_resync_pending = true; tree->force_resync(); } }
  void register_lazy_plugin(apple::LazyPluginDescriptor desc) {
    if (plugins.add_lazy(desc) && tree != nullptr) { force_resync_pending = true; tree->force_resync(); }
  }
  [[nodiscard]] std::vector<uint64_t> registered_table_keys() const { return plugins.table_keys(); }

  void begin_sync(const SceneReader &s, bool incremental) {
    ensure_containers();
    scene = &s;
    dirty_resources = s.dirty_resources();
    current_sync_full = !incremental;
    force_resync_pending = false;
    if (!incremental) skip_stacking_sync = false;
    resync_subtag_needed = false;
    chrome_synced_nodes.clear(); batch_extra_dirty.clear(); extra_paint_dirty.clear();
    prepared_paint_nodes.clear(); cull_relink_parents.clear();
    const bool has_stacking = !promoted_nodes.empty() || !stacking_candidates.empty();
    any_stacking_dirty_in_sync = !incremental || (has_stacking && (!s.moved_indices().empty() || !s.removed_ids().empty()));
    if (++sync_epoch == 0u) { view_updated_stamp.assign(view_updated_stamp.size(), 0u); sync_epoch = 1u; }
    if (view_updated_stamp.size() < s.node_capacity()) view_updated_stamp.resize(s.node_capacity(), 0u);
    if (!has_paint_epoch || last_paint_epoch != s.scene_epoch()) {
      plugins.clear_paint_state(); last_paint_epoch = s.scene_epoch(); has_paint_epoch = true;
    }
    plugins.bind(s);
    skip_cull_sync = apple::can_skip_cull_sync(cull, s, tables, tree, incremental, !pending_scroll_seeks.empty());
    if (!skip_cull_sync && tables != nullptr && tree != nullptr) {
      cull.prepare(
          s, *tables, plugins, focused_node_id,
          [this, &s](uint32_t sid, uint32_t) { return apple::resolved_scroll_target_offset(s, sid, tree->find(sid)); },
          [this](uint32_t nid) { const AppleView *h = tree->find(nid); return h != nullptr && !h->culled && h->view != nil; });
    }
  }

  void update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy) { apple::update_sticky_for_scroller(tree, sticky_index, scroller_id, sx, sy, [this](uint32_t nid) { return is_externally_hosted(nid); }); }
  void flush_restack() { for (NvPlatformView *c in restack) restack_managed_container(*this, c); [restack removeAllObjects]; }
  void finish_sync() {
    if (current_sync_full && scene != nullptr) plugins.prune_paint_state(*scene);
    if (!extra_paint_dirty.empty() && scene != nullptr && tables != nullptr) {
      plugins.resync_paint_nodes(*scene, *tables, extra_paint_dirty, prepared_paint_nodes, extra_paint_res_users,
                                 resources, invalidate_node);
    }
    extra_paint_dirty.clear(); prepared_paint_nodes.clear(); current_sync_full = false;
    for (const uint32_t id : scroll_queue) {
      if (AppleView *h = tree->find(id)) {
        h->scroll_queued = false;
        apple::update_scroll_content_size_rebased(views, *h, scene, ids, [this](const AppleView &v) { return container_of(v); }, tree, [this](uint32_t cid) { return is_externally_hosted(cid); }, pending_scroll_seeks);
      }
    }
    scroll_queue.clear();
    apple::flush_scroll_offsets(views, scene, tree, pending_scroll_seeks, scrolled_nodes, [this](uint32_t sid, float ox, float oy) { update_sticky_for_scroller(sid, ox, oy); });
    if (scene != nullptr && tables != nullptr) {
      if (!cull_relink_parents.empty()) any_stacking_dirty_in_sync = true;
      for (const uint32_t pid : cull_relink_parents) relink_box_parent(*scene, *tables, pid);
      cull_relink_parents.clear();
      if (!skip_cull_sync) apple::reconcile_all_scroll_bands(*this, *scene, *tables);
    }
    if (!skip_stacking_sync) {
      reconcile_stacking_promotions(*this);
      flush_restack();
    }
    if (scene != nullptr && tree != nullptr) {
      animations.sync(*scene, [this](uint32_t nid) {
        AppleView *h = tree->find(nid); return apple::anim_layer_for_view(h ? h->view : nil);
      });
    }
    scene = nullptr; dirty_resources = {};
  }

  // MARK: M2 SlotTagAdapter / BatchMountAdapter / BatchChromeAdapter / TablePrepareAdapter / TableSyncAdapter

  [[nodiscard]] bool handles_slot_batch(uint8_t primary_slot) const noexcept { return plugins.has_slot(primary_slot); }

  [[nodiscard]] uint16_t subtag(const SceneReader &s, const SceneTables &t, uint32_t index) const noexcept {
    const NvNodeRow *row = s.row(index);
    if (row == nullptr) return 0u;
    if (const RegisteredComponent *rc = plugins.at_slot(row->primary_slot)) {
      if (rc->plugin->kind() == PluginKind::Paint) return static_cast<uint16_t>((rc->tag_id & 0x7Fu) << 8u);
      const uint8_t sub = static_cast<const NativeViewComponent *>(rc->plugin.get())->subtag(index);
      return static_cast<uint16_t>(((rc->tag_id & 0x7Fu) << 8u) | sub);
    }
    if (const RegisteredComponent *mod = plugins.match_view_bitset(row->table_set)) {
      const uint8_t sub = static_cast<const NativeViewComponent *>(mod->plugin.get())->subtag(index);
      return static_cast<uint16_t>(0x8000u | ((mod->tag_id & 0x7Fu) << 8u) | sub);
    }
    return apple::core_node_subtag(s, t, index);
  }

  void mount_batch(const SceneReader &s, const SceneTables &t, uint8_t primary_slot,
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
        sync_node_chrome(s, t, *m.handle, m.index, true);
      }
      return;
    }
    auto nv = std::static_pointer_cast<NativeViewComponent>(rc->plugin);
    const bool wants_view = nv->needs_view_data();
    for (MountItem<AppleView> &m : mounts) {
      apple::NodeChrome chrome = apple::read_node_chrome(s, t, m.index, wants_view, span_resources);
      resolve_style_resources(chrome.view);
      const TablePluginContext ctx{&s, nullptr, &chrome.view, host, resources, m.id, m.index, &t, span_resources};
      NvPlatformView *view = nv->create_view(ctx) ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
      ids[(__bridge const void *)view] = m.id;
      *m.handle = AppleView{
          .view = view, .node_id = m.id, .native_plugin = nv, .batch_mounted = true, .last_subtag = nv->subtag(m.index)};
      chrome_synced_nodes.insert(m.id);
      apple::apply_layout_direction(view, s.is_rtl(m.index));
      apply_plugin_chrome(*m.handle, chrome.view);
      apply_stacking_and_place(*m.handle, chrome.geometry);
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
        if ([h.view isKindOfClass:[NvApplePaintHostView class]]) [(NvApplePaintHostView *)h.view setPaintComponent:nullptr forNodeId:0u];
        if (notifyDestroy) [adapter nvWillDestroyNativeView:h.view forNodeId:u.id];
      }
      note_logical_parent_children_changed(h);
      nv::apple::reset_live_announcement_tracking(h.view);
      nv::apple::clear_node_accessibility_cache(h.view);
      animations.remove_node(u.id, h.view.layer);
      nv::apple::remove_layer_style(h.view.layer);
      ids.erase((__bridge const void *)h.view);
      forget_stacking_node(*this, u.id, &h);
      if (!promoted_nodes.empty() || !stacking_candidates.empty()) any_stacking_dirty_in_sync = true;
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
    if (h.native_plugin && h.native_plugin->uses_host_press_recognizer() && [views respondsToSelector:@selector(nvSyncPressRecognizerForPluginView:nodeId:interactive:)]) {
      const BOOL on = (v.interactive && !v.semantics.disabled && !v.style.pointer_events_none && v.style.visible) ? YES : NO;
      [views nvSyncPressRecognizerForPluginView:h.view nodeId:h.node_id interactive:on];
    }
  }

  void apply_stacking_and_place(AppleView &h, const NodeGeometry &g) {
    h.scene_parent_id = g.parent;
    sync_node_stacking_rank(*this, h, g.index);
    sync_ordered_container(*this, g.index, h.ordered_container, h.ordered_container_known);
    place(h, g);
  }

  void sync_node_chrome(const SceneReader &s, const SceneTables &t, AppleView &h, uint32_t index,
                        bool from_mount = false) {
    const bool want_view = h.native_plugin != nullptr && h.native_plugin->needs_view_data();
    apple::NodeChrome chrome = apple::read_node_chrome(s, t, index, want_view, span_resources);
    resolve_style_resources(chrome.view);
    const bool radius_changed = h.border_radius != chrome.view.style.border_radius;
    chrome_synced_nodes.insert(h.node_id);
    apple::apply_layout_direction(h.view, s.is_rtl(index));
    if (h.native_plugin != nullptr) {
      apply_plugin_chrome(h, chrome.view);
      apply_stacking_and_place(h, chrome.geometry);
      if (!from_mount && want_view) {
        h.native_plugin->update_view(h.view, TablePluginContext{&s, nullptr, &chrome.view, host, resources, h.node_id, index, &t, span_resources});
        if (index < view_updated_stamp.size()) view_updated_stamp[index] = sync_epoch;
      }
    } else {
      [views nvUpdateNativeView:h.view forNode:chrome.view];
      h.border_radius = chrome.view.style.border_shape_bytes.empty() ? chrome.view.style.border_radius : 0.0f;
      apply_stacking_and_place(h, chrome.geometry);
    }
    if (!from_mount && h.paint_plugin && (h.paint_plugin->watches_typography() || h.paint_plugin->invalidates_on_children())) extra_paint_dirty.push_back(h.node_id);
    note_parent_children_changed(chrome.geometry.parent);
    if (radius_changed && [h.view isKindOfClass:[NvApplePaintHostView class]]) {
      NvApplePaintHostView *pv = (NvApplePaintHostView *)h.view;
      if (pv.hasPaintPayload) [pv nvScheduleRedraw];
    }
  }

  [[nodiscard]] bool wants_table_prepare(uint8_t slot) const noexcept { return plugins.has_slot(slot); }

  void prepare_batch(const SceneReader &s, const SceneTables &t, const TableReader &table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, ResourceBinder &binder) {
    const uint8_t slot = static_cast<uint8_t>(table.slot());
    if (PaintComponent *pc = plugins.paint_at(slot)) {
      if (pc->watches_typography() || pc->invalidates_on_children()) {
        prepared_paint_nodes.insert(dirty_owners.begin(), dirty_owners.end());
        prepared_paint_nodes.insert(resource_dirty_owners.begin(), resource_dirty_owners.end());
      }
      pc->prepare_batch(s, t, table, dirty_owners, detached_owners, resource_dirty_owners,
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

  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept { return plugins.native_view_at(slot) != nullptr; }
  [[nodiscard]] bool has_visual_watchers() const noexcept { return false; }
  [[nodiscard]] bool has_interaction_watchers() const noexcept { return plugins.has_native_views(); }
  template <class Fn> void for_each_visual_watcher(const NvNodeRow &, Fn &&) const noexcept {}
  template <class Fn> void for_each_interaction_watcher(const NvNodeRow &row, Fn &&fn) const {
    if (plugins.native_view_at(row.primary_slot) != nullptr) fn(row.primary_slot);
  }

  void sync_batch(const SceneReader &s, const SceneTables &t, const TableReader &table,
                  std::span<const SyncItem<AppleView>> items, std::span<const uint32_t> detached_owners) {
    (void)detached_owners;
    NativeViewComponent *nv = plugins.native_view_at(static_cast<uint8_t>(table.slot()));
    if (nv == nullptr) return;
    const bool wants_view = nv->needs_view_data();
    for (const SyncItem<AppleView> &it : items) {
      if (it.handle == nullptr || it.handle->view == nil || it.handle->native_plugin.get() != nv) continue;
      if (it.index < view_updated_stamp.size() && view_updated_stamp[it.index] == sync_epoch) continue;
      const auto chrome = wants_view ? std::optional<apple::NodeChrome>(apple::read_node_chrome(s, t, it.index, true, span_resources)) : std::nullopt;
      nv->update_view(it.handle->view, TablePluginContext{&s, nullptr, chrome ? &chrome->view : nullptr, host, resources, it.id, it.index, &t, span_resources});
      if (it.index < view_updated_stamp.size()) view_updated_stamp[it.index] = sync_epoch;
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
        const TablePluginContext ctx{scene, &n, &v, host, resources, n.id, n.index, tables, span_resources};
        NvPlatformView *view = nv->create_view(ctx) ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
        ids[(__bridge const void *)view] = n.id;
        const uint8_t subtag = nv->subtag(n.index);
        return AppleView{.view = view, .node_id = n.id, .native_plugin = std::move(nv), .last_subtag = subtag};
      }
    }
    NodeView proto{};
    proto.node_id = n.id;
    proto.kind = nv::apple::node_kind(n);
    proto.style.user_select = n.text_style.user_select;
    if (cull.should_cull(n.index)) return AppleView{.view = nil, .kind = proto.kind, .node_id = n.id, .culled = true};
    NvPlatformView *view = prealloc.acquire_for_node(proto) ?: [views nvCreateNativeViewForNode:proto] ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
    ids[(__bridge const void *)view] = n.id;
    return AppleView{.view = view, .kind = proto.kind, .node_id = n.id};
  }

  void cull_view(uint32_t node_id, Handle &h) {
    if (h.culled || h.view == nil) { h.culled = true; return; }
    if (h.kind == NodeKind::Scroll || h.native_plugin != nullptr || h.paint_plugin != nullptr) {
      note_logical_parent_children_changed(h);
      forget_stacking_node(*this, node_id, &h);
      nv::apple::detach_view(h.view);
      if (!promoted_nodes.empty() || !stacking_candidates.empty()) any_stacking_dirty_in_sync = true;
      h.culled = true; return;
    }
    const NodeKind kind = h.kind; destroy_view_only(node_id, h);
    h = AppleView{.view = nil, .kind = kind, .node_id = node_id, .culled = true};
  }

  void realize_culled_view(const SceneReader &s, const SceneTables &t, uint32_t idx, Handle &h) {
    if (!h.culled) return;
    any_stacking_dirty_in_sync = true;
    if (h.view != nil && (h.native_plugin != nullptr || h.paint_plugin != nullptr)) {
      h.culled = false; sync_node_stacking_rank(*this, h, idx); return;
    }
    const NodeData n = host::read_node(s, t, idx, host::resolve_inherited_text_style(s, t.typography, idx));
    NodeView proto{}; proto.node_id = n.id; proto.kind = nv::apple::node_kind(n); proto.style.user_select = n.text_style.user_select;
    if (h.view == nil) {
      h.view = prealloc.acquire_for_node(proto) ?: [views nvCreateNativeViewForNode:proto] ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
      ids[(__bridge const void *)h.view] = n.id;
    }
    h.kind = proto.kind; h.culled = false;
    NodeView v = apple::node_view_with_semantics(s, t, n, span_resources); resolve_style_resources(v, n.paragraph ? &*n.paragraph : nullptr);
    [views nvUpdateNativeView:h.view forNode:v];
    h.border_radius = v.style.border_shape_bytes.empty() ? v.style.border_radius : 0.0f;
    apply_stacking_and_place(h, n);
    if (h.kind == NodeKind::Scroll) {
      apple::sync_scroll_view_after_update(
          views, h, s, ids, [this](const AppleView &cv) { return container_of(cv); }, tree,
          [this](uint32_t cid) { return is_externally_hosted(cid); }, pending_scroll_seeks);
    }
  }

  void relink_box_parent(const SceneReader &s, const SceneTables &t, uint32_t p_idx) {
    relink_box_parent_views(*this, s, t, p_idx);
  }

  void update(Handle &h, const NodeData &n) {
    if (h.native_plugin == nullptr) {
      const bool want_culled = cull.should_cull(n.index);
      if (h.culled && want_culled) { queue_parent_scroll(n.parent); return; }
      if (!h.culled && want_culled) { cull_view(n.id, h); queue_parent_scroll(n.parent); return; }
      if (h.culled && !want_culled) {
        if (h.view == nil) {
          NodeView proto{}; proto.node_id = n.id; proto.kind = h.kind; proto.style.user_select = n.text_style.user_select;
          h.view = prealloc.acquire_for_node(proto) ?: [views nvCreateNativeViewForNode:proto] ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
          ids[(__bridge const void *)h.view] = n.id;
        }
        h.culled = false;
        cull_relink_parents.push_back(n.index);
        if (n.parent != 0u) cull_relink_parents.push_back(host::node_index(n.parent));
      }
    }
    NodeView v = (scene != nullptr && tables != nullptr) ? apple::node_view_with_semantics(*scene, *tables, n, span_resources) : apple::node_view(n);
    resolve_style_resources(v, n.paragraph ? &*n.paragraph : nullptr);
    if (h.native_plugin != nullptr) {
      apply_plugin_chrome(h, v);
      apply_stacking_and_place(h, n);
      h.native_plugin->update_view(h.view, TablePluginContext{scene, &n, &v, host, resources, n.id, n.index, tables, span_resources});
      if (n.index < view_updated_stamp.size()) view_updated_stamp[n.index] = sync_epoch;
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
    apply_stacking_and_place(h, n);
    note_parent_children_changed(n.parent);
  }

  void move(Handle &h, const NodeGeometry &g) {
    if (!h.culled && h.view != nil) apply_stacking_and_place(h, g);
    else queue_parent_scroll(g.parent);
  }

  void update_root(const NodeData &n) {
    NvPlatformView *root = [views nvHostRootView];
#if TARGET_OS_OSX
    root.wantsLayer = YES;
#endif
    NodeView v = nv::apple::node_view(n);
    resolve_style_resources(v);
    nv::apple::apply_common_layer_style(root.layer, v.style, root.bounds.size);
    sync_ordered_container(*this, n.index, root_ordered_container, root_ordered_known);
  }

  void destroy_view_only(uint32_t node_id, Handle &h) {
    sticky_index.erase(node_id); forget_stacking_node(*this, node_id, &h);
    if (!promoted_nodes.empty() || !stacking_candidates.empty()) any_stacking_dirty_in_sync = true;
    const bool can_recycle = h.native_plugin == nullptr && h.paint_plugin == nullptr &&
                             (h.kind == NodeKind::Container || h.kind == NodeKind::Text);
    if (h.native_plugin != nullptr) {
      h.native_plugin->destroy_view(h.view, node_id);
    } else if ([views respondsToSelector:@selector(nvWillDestroyNativeView:forNodeId:)]) {
      [views nvWillDestroyNativeView:h.view forNodeId:node_id];
    }
    note_logical_parent_children_changed(h);
    nv::apple::reset_live_announcement_tracking(h.view);
    animations.remove_node(node_id, h.view.layer);
    nv::apple::remove_layer_style(h.view.layer);
    ids.erase((__bridge const void *)h.view);
    [h.view removeFromSuperview];
    if (can_recycle && nv::apple::prepare_view_for_recycle(h.kind, h.view)) (void)prealloc.recycle_view(h.kind, h.view);
    else nv::apple::clear_node_accessibility_cache(h.view);
  }

  void destroy(uint32_t node_id, Handle &h) {
    if (h.view != nil) destroy_view_only(node_id, h);
    h = AppleView{};
  }

  void set_children(const NodeGeometry &, Handle *parent, std::span<Handle *const> kids) {
    if (parent != nullptr && (parent->culled || parent->view == nil)) return;
    if (parent == nullptr) ensure_containers();
    NvPlatformView *container = parent != nullptr ? container_of(*parent) : (top_layer.content ?: [views nvHostRootView]);
    std::vector<const AppleView *> sorted;
    sorted.reserve(kids.size());
    uint32_t ord = 0u;
    for (AppleView *k : kids) {
      if (k != nullptr && !k->culled && k->view != nil && !is_externally_hosted(k->node_id)) { k->sibling_order = ord++; if (k->stacking_host_id == 0u) sorted.push_back(k); }
    }
    if (const uint32_t host_id = parent != nullptr ? parent->node_id : (scene != nullptr ? scene->node_id(host::kRootIndex) : 0u); host_id != 0u) {
      if (const auto pit = promoted_by_host.find(host_id); pit != promoted_by_host.end()) {
        for (const uint32_t pid : pit->second) {
          if (const AppleView *ph = tree->find(pid); ph != nullptr && !ph->culled && ph->view != nil && ph->stacking_host_id == host_id) sorted.push_back(ph);
        }
      }
    }
    if (!promoted_nodes.empty() || !stacking_candidates.empty()) any_stacking_dirty_in_sync = true;
    sort_stacked_views(sorted, scene, tables);
    keep.clear(); for (const AppleView *k : sorted) keep.insert((__bridge const void *)k->view);
    NSMutableArray<NvPlatformView *> *dropped = nil;
    for (NvPlatformView *kv in container.subviews) {
      if (const void *key = (__bridge const void *)kv; ids.count(key) != 0u && keep.count(key) == 0u) { if (dropped == nil) dropped = [NSMutableArray array]; [dropped addObject:kv]; }
    }
    for (NvPlatformView *kv in dropped) nv::apple::detach_view(kv);
    for (const AppleView *k : sorted) {
      if (k->view.superview == container) continue;
      attach_subview_for_stacking(*this, container, k->view); nv::apple::sync_sublayer_transform_on_attach(k->view); nv::apple::sync_outline_layer_host(k->view.layer);
    }
    order_stacked_views(*this, container, sorted);
    if (parent != nullptr) queue_scroll(*parent);
    if (parent && parent->paint_plugin && parent->paint_plugin->invalidates_on_children()) extra_paint_dirty.push_back(parent->node_id);
  }

  void set_top_layers(std::span<const nv::host::TopLayerEntry<AppleView>> entries) {
    ensure_containers();
    top_views.clear();
    for (const auto &e : entries) top_views.push_back(e.handle != nullptr ? e.handle->view : nil);
    top_layer.set(tree->top_layer(), top_views);
  }

  NvPlatformView *container_of(const AppleView &h) {
    if (h.native_plugin != nullptr) return h.native_plugin->child_container(h.view) ?: h.view;
    id<NvAppleComponentViewAdapter> adapter = views;
    if ([adapter respondsToSelector:@selector(nvChildContainerForParentView:)]) {
      return [adapter nvChildContainerForParentView:h.view] ?: h.view;
    }
    return h.view;
  }

  void place(AppleView &h, const NodeGeometry &g) {
    CGRect local = cg_rect(g.local);
    if (external_hosts.contains(h.node_id)) local = h.view.frame; else if (is_externally_hosted(h.node_id)) local.origin = h.view.frame.origin;
    const CGRect prev_base = h.base_frame;
    bool st = false; local = apple::sync_sticky_on_place(h, local, g.index, g.parent, is_externally_hosted(h.node_id), scene, tree, sticky_index, st);
    const bool frame_changed = !CGRectEqualToRect(prev_base, h.base_frame);
    if (h.stacking_host_id != 0u && !is_externally_hosted(h.node_id)) {
      h.promoted_base_frame = compute_relative_base_frame(*this, g.index, h.stacking_host_id, h.base_frame);
      local = h.sticky.active() ? CGRectOffset(h.promoted_base_frame, h.sticky_dx, h.sticky_dy) : h.promoted_base_frame;
    }
    if (frame_changed && !promoted_nodes.empty()) any_stacking_dirty_in_sync = true;
    if (st && h.view.superview != nil) [restack addObject:h.view.superview];
    const bool moved = nv::apple::set_view_frame(h.view, local);
    nv::apple::set_view_transform(h.view, g.transform);
    if (moved) { nv::apple::apply_corner_radius(h.view.layer, h.border_radius, local.size); nv::apple::sync_clip_path_mask(h.view.layer, local.size); nv::apple::sync_box_paint(h.view.layer, local.size); }
    nv::apple::sync_outline_layer_host(h.view.layer);
    if ([h.view conformsToProtocol:@protocol(NvContentBoxView)]) [(id<NvContentBoxView>)h.view setNvContentBox:cg_rect(g.content)];
    queue_scroll(h); queue_parent_scroll(g.parent);
  }
  void queue_parent_scroll(uint32_t parent_id) { if (parent_id != 0u) if (AppleView *p = tree->find(parent_id)) queue_scroll(*p); }
  void queue_scroll(AppleView &h) { if (h.kind == NodeKind::Scroll && !h.scroll_queued) { h.scroll_queued = true; scroll_queue.push_back(h.node_id); } }
};

}  // namespace nv::apple::detail
