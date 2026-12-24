#import <nv/context_menu/apple/plugin.h>

#import "Internal.hpp"

#include <nv/host/bound_table.hpp>

#include <memory>
#include <unordered_map>

namespace nv::context_menu::apple {

namespace {

class ContextMenuViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_CONTEXT_MENU_KEY; }
  bool needs_view_data() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_CONTEXT_MENU_DESC);
  }

  uint32_t resource_id(uint32_t node_index) const noexcept override {
    const nv::host::RowRef row = table_.at(node_index);
    return row.present() ? row.bits(NV_TABLE_CONTEXT_MENU_SPEC) : 0u;
  }

  void bind_resources(uint32_t node_id, uint32_t node_index, nv::host::ResourceBinder &binder) const override {
    const nv::host::RowRef row = table_.at(node_index);
    if (!row.present()) {
      binder.clear(node_id);
      return;
    }
    uint32_t ids[2];
    size_t count = 0u;
    if (const uint32_t spec_res = row.bits(NV_TABLE_CONTEXT_MENU_SPEC); spec_res != 0u) ids[count++] = spec_res;
    if (const uint32_t def_res = row.bits(NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION); def_res != 0u) {
      ids[count++] = def_res;
    }
    if (count == 0u) binder.clear(node_id);
    else binder.set(node_id, std::span<const uint32_t>(ids, count));
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
#if TARGET_OS_OSX
    NvMacContextMenuTarget *target = [[NvMacContextMenuTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    targets_[ctx.node_id] = target;
    NvMacContextMenuContainerView *container = [[NvMacContextMenuContainerView alloc] initWithFrame:NSZeroRect];
    container.nvNodeId = ctx.node_id;
    container.nvFocusHost = ctx.host;
    container.nvContextMenuTarget = target;
    container.wantsLayer = YES;
    target.anchorView = container;
    return container;
#elif TARGET_OS_TV
    NvTvContextMenuTarget *target = [[NvTvContextMenuTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    targets_[ctx.node_id] = target;
    NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
    container.nvNodeId = ctx.node_id;
    container.nvFocusHost = ctx.host;
    container.tag = static_cast<NSInteger>(ctx.node_id);
    container.userInteractionEnabled = YES;
    target.anchorView = container;
    UILongPressGestureRecognizer *longPress =
        [[UILongPressGestureRecognizer alloc] initWithTarget:target action:@selector(handleLongPress:)];
    longPress.minimumPressDuration = static_cast<NSTimeInterval>(NV_CONTEXT_MENU_LONG_PRESS_MS) / 1000.0;
    longPress.allowedPressTypes = @[@(UIPressTypeSelect)];
    [container addGestureRecognizer:longPress];
    recognizers_[ctx.node_id] = longPress;
    return container;
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
    NvIOSContextMenuDelegate *delegate = [[NvIOSContextMenuDelegate alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    delegates_[ctx.node_id] = delegate;
    NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
    container.nvNodeId = ctx.node_id;
    container.nvFocusHost = ctx.host;
    container.tag = static_cast<NSInteger>(ctx.node_id);
    container.userInteractionEnabled = YES;
    UIContextMenuInteraction *interaction = [[UIContextMenuInteraction alloc] initWithDelegate:delegate];
    delegate.interaction = interaction;
    [container addInteraction:interaction];
    interactions_[ctx.node_id] = interaction;
    [container addGestureRecognizer:delegate.touchScrubber];
    return container;
#else
    NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
    container.nvNodeId = ctx.node_id;
    container.nvFocusHost = ctx.host;
    return container;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = ctx.tables != nullptr
        ? nv::host::is_subtree_disabled(*ctx.scene, ctx.tables->interaction, ctx.node_index)
        : nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    const bool interactive = !(row.boolean(NV_TABLE_CONTEXT_MENU_DISABLED) || core_disabled || subtree_disabled);

    MenuSpec spec{};
    const uint32_t spec_res = row.bits(NV_TABLE_CONTEXT_MENU_SPEC);
    if (spec_res != 0u && ctx.resources != nil) {
      (void)decode_nsdata_spec(ctx.resources(spec_res, NV_TABLE_CONTEXT_MENU_SPEC_RESOURCE_KIND), spec);
    }
    DeferredPayload deferred{};
    const uint32_t def_res = row.bits(NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION);
    if (def_res != 0u && ctx.resources != nil) {
      (void)decode_nsdata_deferred(
          ctx.resources(def_res, NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION_RESOURCE_KIND), deferred);
    }

    const uint32_t dismiss_rev = row.opt_u32(NV_TABLE_CONTEXT_MENU_DISMISS_REVISION).value_or(0u);

#if TARGET_OS_OSX
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      NvMacContextMenuTarget *target = it->second;
      target.host = ctx.host;
      target.anchorView = view;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target->spec_ = std::move(spec);
      const bool defChanged = !(target->deferred_ == deferred);
      target->deferred_ = std::move(deferred);
      if (defChanged) [target applyDeferredResolutionsLive];
      [target syncMountedAccessoryBounds];
      [target syncDismissRevision:dismiss_rev];
      if (!interactive) [target dismissActiveMenu];
    }
    if ([view isKindOfClass:[NvMacContextMenuContainerView class]]) {
      NvMacContextMenuContainerView *c = (NvMacContextMenuContainerView *)view;
      c.nvNodeId = ctx.node_id;
      c.nvFocusHost = ctx.host;
    }
#elif TARGET_OS_TV
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      NvTvContextMenuTarget *target = it->second;
      target.host = ctx.host;
      target.anchorView = view;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target->spec_ = std::move(spec);
      const bool defChanged = !(target->deferred_ == deferred);
      target->deferred_ = std::move(deferred);
      if (defChanged) [target resolvePendingDeferredElements];
      [target syncDismissRevision:dismiss_rev];
    }
    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *c = (NvAppleContainerView *)view;
      c.nvNodeId = ctx.node_id;
      c.nvFocusHost = ctx.host;
      c.tag = static_cast<NSInteger>(ctx.node_id);
      c.userInteractionEnabled = YES;
    }
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
    if (const auto it = delegates_.find(ctx.node_id); it != delegates_.end()) {
      NvIOSContextMenuDelegate *delegate = it->second;
      delegate.host = ctx.host;
      delegate.touchScrubber.nvHost = ctx.host;
      delegate.nodeId = ctx.node_id;
      delegate.interactive = interactive ? YES : NO;
      delegate->spec_ = std::move(spec);
      const bool defChanged = !(delegate->deferred_ == deferred);
      delegate->deferred_ = std::move(deferred);
      if (defChanged) [delegate resolvePendingDeferredElements];
      [delegate syncMountedSurfaceBounds];
      [delegate syncDismissRevision:dismiss_rev];
      if (!interactive) [delegate dismissActiveMenu];
    }
    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *c = (NvAppleContainerView *)view;
      c.nvNodeId = ctx.node_id;
      c.nvFocusHost = ctx.host;
      c.tag = static_cast<NSInteger>(ctx.node_id);
      c.userInteractionEnabled = YES;
    }
#else
    (void)view;
    (void)interactive;
    (void)spec;
    (void)deferred;
    (void)dismiss_rev;
#endif
  }

  NvPlatformView *_Nullable child_container(NvPlatformView *_Nonnull view) const override { return view; }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacContextMenuContainerView class]]) {
      NvMacContextMenuContainerView *c = (NvMacContextMenuContainerView *)view;
      c.nvContextMenuTarget = nil;
      c.nvFocusHost = nil;
    }
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      [it->second invalidate];
      targets_.erase(it);
    }
#elif TARGET_OS_TV
    if (const auto rit = recognizers_.find(node_id); rit != recognizers_.end()) {
      [view removeGestureRecognizer:rit->second];
      recognizers_.erase(rit);
    }
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      [it->second invalidate];
      targets_.erase(it);
    }
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
    if (const auto it = delegates_.find(node_id); it != delegates_.end()) {
      [it->second invalidate];
      delegates_.erase(it);
    }
    if (const auto iit = interactions_.find(node_id); iit != interactions_.end()) {
      [view removeInteraction:iit->second];
      interactions_.erase(iit);
    }
#else
    (void)view;
    (void)node_id;
#endif
  }

  void clear() noexcept override {
#if TARGET_OS_OSX
    for (auto &[_, t] : targets_) [t invalidate];
    targets_.clear();
#elif TARGET_OS_TV
    for (auto &[_, rec] : recognizers_) {
      if (rec.view != nil) [rec.view removeGestureRecognizer:rec];
    }
    recognizers_.clear();
    for (auto &[_, t] : targets_) [t invalidate];
    targets_.clear();
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
    for (auto &[_, d] : delegates_) [d invalidate];
    delegates_.clear();
    for (auto &[_, interaction] : interactions_) {
      if (interaction.view != nil) [interaction.view removeInteraction:interaction];
    }
    interactions_.clear();
#endif
  }

 private:
  nv::host::BoundTable table_;
#if TARGET_OS_OSX
  std::unordered_map<uint32_t, NvMacContextMenuTarget *> targets_;
#elif TARGET_OS_TV
  std::unordered_map<uint32_t, NvTvContextMenuTarget *> targets_;
  std::unordered_map<uint32_t, UILongPressGestureRecognizer *> recognizers_;
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
  std::unordered_map<uint32_t, NvIOSContextMenuDelegate *> delegates_;
  std::unordered_map<uint32_t, UIContextMenuInteraction *> interactions_;
#endif
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_context_menu_view_component() {
  return std::make_shared<ContextMenuViewComponent>();
}

}  // namespace nv::context_menu::apple
