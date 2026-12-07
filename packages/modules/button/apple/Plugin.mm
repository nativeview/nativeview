#import "Internal.h"

#import <nv/apple/component_view_base.h>
#import <nv/apple/node_press.h>

#include <nv/button/nv_button_tables.generated.h>
#include <nv/host/bound_table.hpp>

#include <cstdint>
#include <memory>
#include <unordered_map>

@interface NvAppleButtonTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL pressEnabled;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleButtonAction:(id)sender;
- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer;
#else
- (void)handleButtonAction:(UIButton *)sender;
- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer;
#endif
@end

@implementation NvAppleButtonTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _pressEnabled = YES;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _pressEnabled = NO;
}

- (void)_dispatchPressAtPoint:(CGPoint)point {
  NvAppleComponentHost *host = self.host;
  if (host == nil || self.nodeId == 0u || !self.pressEnabled) return;
  [host dispatchPressOnNodeId:self.nodeId x:static_cast<float>(point.x) y:static_cast<float>(point.y)];
}

#if TARGET_OS_OSX
- (void)handleButtonAction:(id)sender {
  NSView *view = [sender isKindOfClass:[NSView class]] ? (NSView *)sender : nil;
  const CGPoint mid = view != nil ? CGPointMake(NSMidX(view.bounds), NSMidY(view.bounds)) : CGPointZero;
  [self _dispatchPressAtPoint:mid];
}

- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer {
  if (recognizer.view == nil) return;
  const NSPoint pt = [recognizer locationInView:recognizer.view];
  [self _dispatchPressAtPoint:CGPointMake(pt.x, pt.y)];
}
#else
- (void)handleButtonAction:(UIButton *)sender {
  const CGPoint mid = sender != nil ? CGPointMake(CGRectGetMidX(sender.bounds), CGRectGetMidY(sender.bounds)) : CGPointZero;
  [self _dispatchPressAtPoint:mid];
}

- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer {
  if (recognizer.view == nil) return;
  [self _dispatchPressAtPoint:[recognizer locationInView:recognizer.view]];
}
#endif

@end

namespace nv::button::apple {

namespace {

bool has_visual_children(const nv::host::SceneReader &scene, uint32_t node_index) noexcept {
  const NvNodeRow *row = scene.row(node_index);
  if (row == nullptr || row->child_len == 0u) return false;
  const auto kids = scene.children(row->child_off, row->child_len);
  if (!kids) return false;
  for (const uint32_t raw_child : *kids) {
    const uint32_t cidx = nv::host::node_index(raw_child);
    if (!scene.is_live(cidx) || scene.node_id(cidx) != raw_child) continue;
    if (nv::host::is_display_none(scene, cidx)) continue;
    return true;
  }
  return false;
}

void remove_container_press_recognizers(NvPlatformView *view) {
  if (view == nil) return;
#if TARGET_OS_OSX
  for (NSGestureRecognizer *gr in [view.gestureRecognizers copy]) {
    if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [view removeGestureRecognizer:gr];
  }
#else
  for (UIGestureRecognizer *gr in [view.gestureRecognizers copy]) {
    if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [view removeGestureRecognizer:gr];
  }
#endif
}

void sync_container_press_recognizer(NvPlatformView *view, NvAppleButtonTarget *target, bool enabled) {
  target.pressEnabled = enabled ? YES : NO;
  if (enabled) {
    if (!nv::apple::takes_node_presses(view)) {
#if TARGET_OS_OSX
      [view addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:target
                                                                             action:@selector(handleContainerClick:)]];
#else
      [view addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:target
                                                                             action:@selector(handleContainerTap:)]];
#endif
    }
  } else if (nv::apple::takes_node_presses(view)) {
    remove_container_press_recognizers(view);
  }
}

bool focus_platform_view(NvPlatformView *view) {
#if TARGET_OS_OSX
  NSWindow *window = view.window;
  return window != nil && [window makeFirstResponder:view];
#else
  return [view becomeFirstResponder];
#endif
}

bool is_platform_view_focused(NvPlatformView *view) {
#if TARGET_OS_OSX
  return view.window != nil && view.window.firstResponder == view;
#else
  return [view isFirstResponder];
#endif
}

bool blur_platform_view(NvPlatformView *view) {
#if TARGET_OS_OSX
  if (!is_platform_view_focused(view)) return false;
  NSWindow *window = view.window;
  return window != nil && [window makeFirstResponder:nil];
#else
  return [view resignFirstResponder];
#endif
}

class ButtonViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  bool needs_view_data() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_BUTTON_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleButtonTarget *target = [[NvAppleButtonTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    targets_[ctx.node_id] = target;

    if (composite) {
      NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
#if TARGET_OS_OSX
      container.wantsLayer = YES;
#else
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      return container;
    }

#if TARGET_OS_OSX
    NvMacButton *button = [[NvMacButton alloc] initWithFrame:NSZeroRect];
    button.nvNodeId = ctx.node_id;
    button.nvFocusHost = ctx.host;
    button.target = target;
    button.action = @selector(handleButtonAction:);
    button.wantsLayer = YES;
    return button;
#else
    UIButton *button = [UIButton buttonWithType:UIButtonTypeSystem];
    button.frame = CGRectZero;
    button.tag = static_cast<NSInteger>(ctx.node_id);
    button.userInteractionEnabled = YES;
    [button addTarget:target action:@selector(handleButtonAction:) forControlEvents:UIControlEventPrimaryActionTriggered];
    return button;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    ButtonProps props{};
    props.label = row.str(NV_TABLE_BUTTON_LABEL, *ctx.scene);
    props.variant = static_cast<uint8_t>(row.bits(NV_TABLE_BUTTON_VARIANT));
    props.size = static_cast<uint8_t>(row.bits(NV_TABLE_BUTTON_SIZE));
    props.role = static_cast<uint8_t>(row.bits(NV_TABLE_BUTTON_ROLE));
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    props.disabled = row.boolean(NV_TABLE_BUTTON_DISABLED) || core_disabled;
    props.loading = row.boolean(NV_TABLE_BUTTON_LOADING);
    if (const auto c = row.opt_color(NV_TABLE_BUTTON_TINT)) props.tint = c->packed;

    NvAppleButtonTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.pressEnabled = !props.effectively_disabled();
    }

    const nv::apple::NodeStyle *style = ctx.view_data != nullptr ? &ctx.view_data->style : nullptr;
    const nv::apple::NodeSemantics *sem = ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr;

    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *container = (NvAppleContainerView *)view;
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
      container.nvFocusable = !props.effectively_disabled();
#if !TARGET_OS_OSX
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      if (target != nil) sync_container_press_recognizer(container, target, !props.effectively_disabled());
      apply_button_accessibility(container, sem, props.label, props.effectively_disabled(), props.loading);
      return;
    }

    const TypographyExplicitFlags typo_flags = read_typography_explicit(ctx);
#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacButton class]]) {
      NvMacButton *button = (NvMacButton *)view;
      button.nvNodeId = ctx.node_id;
      button.nvFocusHost = ctx.host;
      apply_mac_button(button, props, style, typo_flags, sem);
    }
#else
    if ([view isKindOfClass:[UIButton class]]) {
      UIButton *button = (UIButton *)view;
      button.tag = static_cast<NSInteger>(ctx.node_id);
      apply_ios_button(button, props, style, typo_flags, sem);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleButtonTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacButton class]]) {
        NvMacButton *btn = (NvMacButton *)view;
        btn.target = nil;
        btn.action = nullptr;
        btn.nvFocusHost = nil;
        btn.nvLoading = NO;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
        remove_container_press_recognizers(view);
      }
#else
      if ([view isKindOfClass:[UIButton class]]) {
        [(UIButton *)view removeTarget:target
                                action:@selector(handleButtonAction:)
                      forControlEvents:UIControlEventPrimaryActionTriggered];
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
        remove_container_press_recognizers(view);
      }
#endif
      [target invalidate];
      targets_.erase(it);
    }
  }

  bool focus_view(NvPlatformView *_Nonnull view) override { return focus_platform_view(view); }
  bool blur_view(NvPlatformView *_Nonnull view) override { return blur_platform_view(view); }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override { return is_platform_view_focused(view); }

  void clear() noexcept override {
    for (auto &[_, target] : targets_) [target invalidate];
    targets_.clear();
    scene_ = nullptr;
  }

 private:
  const nv::host::SceneReader *scene_ = nullptr;
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, NvAppleButtonTarget *> targets_;
};

class PressableViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_PRESSABLE_KEY; }
  bool needs_view_data() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_PRESSABLE_DESC);
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    NvAppleButtonTarget *target = [[NvAppleButtonTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    targets_[ctx.node_id] = target;
    NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
    container.nvNodeId = ctx.node_id;
    container.nvFocusHost = ctx.host;
#if TARGET_OS_OSX
    container.wantsLayer = YES;
#else
    container.tag = static_cast<NSInteger>(ctx.node_id);
    container.userInteractionEnabled = YES;
#endif
    return container;
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr || ![view isKindOfClass:[NvAppleContainerView class]]) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    PressableProps props{};
    props.role = static_cast<uint8_t>(row.bits(NV_TABLE_PRESSABLE_ROLE));
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    props.disabled = row.boolean(NV_TABLE_PRESSABLE_DISABLED) || core_disabled;
    props.loading = row.boolean(NV_TABLE_PRESSABLE_LOADING);

    NvAppleContainerView *container = (NvAppleContainerView *)view;
    container.nvNodeId = ctx.node_id;
    container.nvFocusHost = ctx.host;
    container.nvFocusable = !props.effectively_disabled();
#if !TARGET_OS_OSX
    container.tag = static_cast<NSInteger>(ctx.node_id);
    container.userInteractionEnabled = YES;
#endif
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      it->second.host = ctx.host;
      it->second.nodeId = ctx.node_id;
      sync_container_press_recognizer(container, it->second, !props.effectively_disabled());
    }
    const nv::apple::NodeSemantics *sem = ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr;
    apply_button_accessibility(container, sem, {}, props.effectively_disabled(), props.loading);
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      ((NvAppleContainerView *)view).nvFocusHost = nil;
    }
    remove_container_press_recognizers(view);
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      [it->second invalidate];
      targets_.erase(it);
    }
  }

  bool focus_view(NvPlatformView *_Nonnull view) override { return focus_platform_view(view); }
  bool blur_view(NvPlatformView *_Nonnull view) override { return blur_platform_view(view); }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override { return is_platform_view_focused(view); }

  void clear() noexcept override {
    for (auto &[_, target] : targets_) [target invalidate];
    targets_.clear();
  }

 private:
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, NvAppleButtonTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_button_view_component() {
  return std::make_shared<ButtonViewComponent>();
}

std::shared_ptr<nv::apple::NativeViewComponent> make_pressable_view_component() {
  return std::make_shared<PressableViewComponent>();
}

}  // namespace nv::button::apple
