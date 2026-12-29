#import "ReconcilerAdapter.h"

#include <nv/host/clock.hpp>

namespace apple = nv::apple;
namespace host = nv::host;
using apple::ComponentPlugin;
using apple::NodeKind;
using apple::detail::AppleView;
using apple::detail::NvAppleAdapter;
using apple::detail::ScopedDisableActions;
using host::SceneReader;
using host::SceneTables;

@interface NvAppleSceneReconciler ()
- (void)_invalidatePaintForNodeId:(uint32_t)nodeId;
@end

@implementation NvAppleSceneReconciler {
  NvAppleAdapter _adapter;
  nv::host::RetainedTree<NvAppleAdapter> _tree;
  nv::apple::ZoomTransitionHost _zoom;
  nv::apple::DockedSheetHost _dockedSheet;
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
    _adapter.zoom = &_zoom;
    _adapter.docked_sheet = &_dockedSheet;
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
- (NSUInteger)realizedViewCount { return _adapter.ids.size(); }
- (uint32_t)focusedNodeId { return _adapter.focused_node_id; }
- (void)setFocusedNodeId:(uint32_t)focusedNodeId { _adapter.focused_node_id = focusedNodeId; }
- (NSUInteger)preallocPoolCount { return _adapter.prealloc.count(); }
- (BOOL)needsIdlePrealloc { return _adapter.prealloc.needs_prealloc() ? YES : NO; }
- (nullable NvPlatformView *)contentContainerView { return _adapter.top_layer.content; }
- (nullable NvAppleOverlayContainerView *)overlayContainerView { return _adapter.top_layer.overlay; }
- (nv::host::TopLayerPolicy)topLayer { return _tree.top_layer(); }

- (void)syncNativePopoverAppearance { _adapter.top_layer.sync_popover_appearance(); }
- (void)setNativePopoverCallbacks:(nv::apple::NativePopoverCallbacks)callbacks {
  _adapter.top_layer.set_native_popover_callbacks(std::move(callbacks));
}

- (void)setZoomTransitionCallbacks:(nv::apple::ZoomTransitionCallbacks)callbacks {
  _zoom.set_callbacks(std::move(callbacks));
}

- (void)setDockedSheetCallbacks:(nv::apple::DockedSheetCallbacks)callbacks {
  _dockedSheet.set_callbacks(std::move(callbacks));
}

#if TARGET_OS_OSX
- (std::optional<nv::apple::NativePopoverHit>)findNativePopoverForWindow:(nullable NSWindow *)window {
  return _adapter.top_layer.find_popover_for_window(window);
}

- (BOOL)isNativePopoverWindow:(nullable NSWindow *)window {
  return _adapter.top_layer.contains_popover_window(window) ? YES : NO;
}

- (BOOL)isViewInNativePopover:(nullable NSView *)view {
  return _adapter.top_layer.is_view_in_popover(view) ? YES : NO;
}

- (nullable NSView *)focusedViewInNativePopovers {
  return _adapter.top_layer.focused_popover_view();
}
#endif

- (BOOL)shouldSuppressPopoverAnchorClickForNodeId:(uint32_t)nodeId {
  return _adapter.top_layer.should_suppress_anchor_click(nodeId, nv::host::steady_now_us()) ? YES : NO;
}

- (NvPlatformView *)nativeViewForNodeId:(uint32_t)nodeId {
  const AppleView *h = _tree.find(nodeId);
  return h != nullptr ? h->view : nil;
}

- (uint32_t)nodeIdForNativeView:(NvPlatformView *)view {
  const auto it = _adapter.ids.find((__bridge const void *)view);
  return it != _adapter.ids.end() ? it->second : 0u;
}

- (void)setNodeId:(uint32_t)nodeId externallyHosted:(BOOL)hosted {
  _adapter.set_externally_hosted(nodeId, hosted ? true : false);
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

- (BOOL)isPluginNodeId:(uint32_t)nodeId {
  const AppleView *h = _tree.find(nodeId);
  return h != nullptr && h->native_plugin != nullptr ? YES : NO;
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
  _adapter.cull.clear();
  _adapter.animations.clear();
  nv::apple::remove_layer_style([_adapter.views nvHostRootView].layer);
  _adapter.prealloc.drain(_adapter.views, false);
  _adapter.plugins.clear_all_plugins();
  _adapter.has_paint_epoch = false;
  _zoom.clear();
  _dockedSheet.clear();
  _adapter.external_hosts.clear();
  _adapter.promoted_nodes.clear();
  _adapter.promoted_by_host.clear();
  _adapter.stacking_candidates.clear();
  _adapter.prev_anim_sc_nodes.clear();
  _adapter.root_ordered_container = false;
  _adapter.root_ordered_known = false;
  [_adapter.restack removeAllObjects];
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
- (void)setReducedMotion:(BOOL)reduced { _adapter.plugins.set_reduced_motion(reduced); }
- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level { _adapter.prealloc.drain(_adapter.views, true); _adapter.plugins.notify_memory_pressure(level); }
- (void)forceResync { _adapter.force_resync_pending = true; _tree.force_resync(); }
- (void)registerTablePlugin:(std::shared_ptr<ComponentPlugin>)plugin { _adapter.register_plugin(std::move(plugin)); }
- (std::vector<uint64_t>)registeredTableKeys { return _adapter.registered_table_keys(); }
- (void)registerLazyTablePlugin:(apple::LazyPluginDescriptor)descriptor { _adapter.register_lazy_plugin(descriptor); }
- (NSUInteger)registeredPluginCount { return _adapter.plugins.registered_count(); }
- (NSUInteger)materializedPluginCount { return _adapter.plugins.materialized_count(); }

- (void)setResourceSpanProvider:(nv::apple::ResourceSpanProvider)provider {
  _adapter.span_resources = provider;
}

- (void)syncFromScene:(const SceneReader &)scene {
  if (_adapter.views == nil) return;
  const bool continuousFrame = _adapter.has_synced_frame_id &&
                               (scene.frame_id() == _adapter.last_synced_frame_id ||
                                scene.frame_id() == _adapter.last_synced_frame_id + 1u);
  const bool scrollOnlyNoop =
      continuousFrame && !_adapter.force_resync_pending &&
      _adapter.has_paint_epoch && _adapter.last_paint_epoch == scene.scene_epoch() &&
      scene.dirty_indices().empty() && scene.moved_indices().empty() &&
      scene.removed_ids().empty() && scene.dirty_resources().empty() &&
      scene.compositor_animations().empty() && _adapter.prev_anim_sc_nodes.empty() &&
      _adapter.pending_scroll_seeks.empty() && _adapter.cull_relink_parents.empty() &&
      _adapter.sticky_index.empty() &&
      apple::can_skip_cull_sync(_adapter.cull, scene, &_tables, &_tree, true, false);
  std::optional<ScopedDisableActions> disableActions;
  if (!scrollOnlyNoop) disableActions.emplace();
  _adapter.skip_stacking_sync = scrollOnlyNoop;
  _dockedSheet.prepare_unmount(scene);
  size_t updated = _tree.sync(scene, _tables, _adapter);
  if (_adapter.resync_subtag_needed) { _adapter.force_resync_pending = true; _tree.force_resync(); updated += _tree.sync(scene, _tables, _adapter); }
  _adapter.last_synced_frame_id = scene.frame_id();
  _adapter.has_synced_frame_id = true;
  if (!_adapter.sticky_index.empty()) {
    _adapter.sticky_index.refresh_all(
        scene,
        [&](uint32_t sc_id) noexcept -> std::pair<float, float> {
          if (const AppleView *sc = _tree.find(sc_id); sc != nullptr && sc->has_applied_scroll) {
            return {sc->last_applied_scroll_x, sc->last_applied_scroll_y};
          }
          const NvScrollOffset off = scene.scroll_offset(sc_id);
          return {off.x, off.y};
        },
        [&](uint32_t nid, const nv::host::StickyConstraint &c, float dx, float dy) {
          AppleView *h = _tree.find(nid);
          if (h == nullptr || h->culled || h->view == nil || _adapter.is_externally_hosted(nid)) return;
          h->sticky = c; h->sticky_dx = dx; h->sticky_dy = dy;
          const CGRect base = h->stacking_host_id != 0u ? h->promoted_base_frame : h->base_frame;
          (void)nv::apple::set_view_frame(h->view, CGRectOffset(base, dx, dy));
          nv::apple::sync_outline_layer_host(h->view.layer);
        });
  }
  _zoom.sync(scene, [_adapter.views nvHostRootView]);
  if (!scrollOnlyNoop || _dockedSheet.has_pending()) {
    _dockedSheet.sync(scene, [_adapter.views nvHostRootView]);
  }
  _lastReconciledDirtyCount = static_cast<uint32_t>(updated + _adapter.batch_extra_dirty.size());
  _lastReconciledMovedCount = static_cast<uint32_t>(_tree.moved());
  _lastReconciledRemovedCount = static_cast<uint32_t>(scene.removed_ids().size());
}

- (void)updateScrollViewportForNodeId:(uint32_t)nodeId offset:(CGPoint)offset scene:(const SceneReader &)scene {
  if (_adapter.views == nil || nodeId == 0u) return;
  AppleView *h = _tree.find(nodeId);
  if (h == nullptr || h->kind != NodeKind::Scroll || h->culled || h->view == nil) return;
  const ScopedDisableActions disableActions;
  struct ScopedAdapterScene {
    const SceneReader *&slot;
    const SceneReader *prev;
    ScopedAdapterScene(const SceneReader *&s, const SceneReader *next) noexcept : slot(s), prev(s) { slot = next; }
    ~ScopedAdapterScene() noexcept { slot = prev; }
  } sceneScope(_adapter.scene, &scene);
  _adapter.update_sticky_for_scroller(nodeId, static_cast<float>(offset.x), static_cast<float>(offset.y));
  _tables.bind(scene);
  std::vector<uint32_t> transitions;
  const bool changed = _adapter.cull.update_scroll_subtree(
      scene, _tables, _adapter.plugins, nodeId, nv::host::node_index(nodeId),
      static_cast<float>(offset.x), static_cast<float>(offset.y), _adapter.focused_node_id,
      [self](uint32_t nid) {
        const AppleView *v = self->_tree.find(nid);
        return v != nullptr && !v->culled && v->view != nil;
      },
      transitions);
  if (changed) {
    _adapter.any_stacking_dirty_in_sync = true;
    apple::reconcile_cull_transitions(_adapter, scene, _tables, transitions);
    nv::apple::detail::reconcile_stacking_promotions(_adapter);
    _adapter.flush_restack();
    _adapter.animations.sync(scene, [self](uint32_t nid) {
      AppleView *v = self->_tree.find(nid);
      return apple::anim_layer_for_view(v ? v->view : nil);
    });
  }
}

@end
