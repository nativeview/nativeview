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
    return container;
#else
    NvIOSContextMenuDelegate *delegate = [[NvIOSContextMenuDelegate alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    delegates_[ctx.node_id] = delegate;
    NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
    container.nvNodeId = ctx.node_id;
    container.nvFocusHost = ctx.host;
    container.tag = static_cast<NSInteger>(ctx.node_id);
    container.userInteractionEnabled = YES;
    UIContextMenuInteraction *interaction = [[UIContextMenuInteraction alloc] initWithDelegate:delegate];
    [container addInteraction:interaction];
    interactions_[ctx.node_id] = interaction;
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

#if TARGET_OS_OSX
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      NvMacContextMenuTarget *target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target->spec_ = std::move(spec);
      const bool defChanged = !(target->deferred_ == deferred);
      target->deferred_ = std::move(deferred);
      if (defChanged) [target applyDeferredResolutionsLive];
    }
    if ([view isKindOfClass:[NvMacContextMenuContainerView class]]) {
      NvMacContextMenuContainerView *c = (NvMacContextMenuContainerView *)view;
      c.nvNodeId = ctx.node_id;
      c.nvFocusHost = ctx.host;
    }
#else
    if (const auto it = delegates_.find(ctx.node_id); it != delegates_.end()) {
      NvIOSContextMenuDelegate *delegate = it->second;
      delegate.host = ctx.host;
      delegate.nodeId = ctx.node_id;
      delegate.interactive = interactive ? YES : NO;
      delegate->spec_ = std::move(spec);
      const bool defChanged = !(delegate->deferred_ == deferred);
      delegate->deferred_ = std::move(deferred);
      if (defChanged) [delegate resolvePendingDeferredElements];
    }
    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *c = (NvAppleContainerView *)view;
      c.nvNodeId = ctx.node_id;
      c.nvFocusHost = ctx.host;
      c.tag = static_cast<NSInteger>(ctx.node_id);
      c.userInteractionEnabled = YES;
    }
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
#else
    if (const auto iit = interactions_.find(node_id); iit != interactions_.end()) {
      [view removeInteraction:iit->second];
      interactions_.erase(iit);
    }
    if (const auto it = delegates_.find(node_id); it != delegates_.end()) {
      [it->second invalidate];
      delegates_.erase(it);
    }
#endif
  }

  void clear() noexcept override {
#if TARGET_OS_OSX
    for (auto &[_, t] : targets_) [t invalidate];
    targets_.clear();
#else
    for (auto &[_, interaction] : interactions_) {
      if (interaction.view != nil) [interaction.view removeInteraction:interaction];
    }
    interactions_.clear();
    for (auto &[_, d] : delegates_) [d invalidate];
    delegates_.clear();
#endif
  }

 private:
  nv::host::BoundTable table_;
#if TARGET_OS_OSX
  std::unordered_map<uint32_t, NvMacContextMenuTarget *> targets_;
#else
  std::unordered_map<uint32_t, NvIOSContextMenuDelegate *> delegates_;
  std::unordered_map<uint32_t, UIContextMenuInteraction *> interactions_;
#endif
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_context_menu_view_component() {
  return std::make_shared<ContextMenuViewComponent>();
}

}  // namespace nv::context_menu::apple
