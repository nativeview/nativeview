#import <nv/toggle/apple/plugin.h>

#if TARGET_OS_OSX || TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/node_press.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/toggle/nv_toggle_tables.generated.h>

#include <atomic>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>

#if TARGET_OS_OSX
/// Native `NSSwitch` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacSwitch : NSSwitch <NvNativePointerView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacSwitch

- (BOOL)nvOwnsNativePointer {
  return self.enabled;
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
  (void)event;
  return YES;
}

- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}

- (BOOL)resignFirstResponder {
  return nv::apple::notify_responder_focus([super resignFirstResponder], self.nvFocusHost, self.nvNodeId, NO);
}

@end
#endif

@interface NvAppleToggleTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL pressEnabled;
@property (nonatomic, assign) BOOL checked;
@property (nonatomic, assign) BOOL syncing;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId checked:(BOOL)checked;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleSwitchAction:(id)sender;
- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer;
#else
- (void)handleSwitchAction:(UISwitch *)sender;
- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer;
#endif
@end

@implementation NvAppleToggleTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId checked:(BOOL)checked {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _checked = checked;
    _pressEnabled = YES;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _pressEnabled = NO;
  _syncing = NO;
}

#if TARGET_OS_OSX
- (void)handleSwitchAction:(id)sender {
  if (self.syncing) return;
  NSSwitch *sw = [sender isKindOfClass:[NSSwitch class]] ? (NSSwitch *)sender : nil;
  const BOOL consumed = [self.host consumeRawPointerRelease];
  if (!consumed) {
    const CGPoint mid = sw != nil ? CGPointMake(NSMidX(sw.bounds), NSMidY(sw.bounds)) : CGPointZero;
    nv::apple::dispatch_control_press(self.host, self.nodeId, self.pressEnabled, mid);
  }
  if (sw != nil) {
    const NSControlStateValue desired = self.checked ? NSControlStateValueOn : NSControlStateValueOff;
    if (sw.state != desired) {
      self.syncing = YES;
      sw.state = desired;
      self.syncing = NO;
    }
  }
}

- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer {
  nv::apple::dispatch_recognizer_press(self.host, self.nodeId, self.pressEnabled, self.syncing, recognizer);
}
#else
- (void)handleSwitchAction:(UISwitch *)sender {
  if (self.syncing) return;
  const BOOL consumed = [self.host consumeRawPointerRelease];
  if (!consumed) {
    const CGPoint mid = sender != nil ? CGPointMake(CGRectGetMidX(sender.bounds), CGRectGetMidY(sender.bounds)) : CGPointZero;
    nv::apple::dispatch_control_press(self.host, self.nodeId, self.pressEnabled, mid);
  }
  if (sender != nil && sender.isOn != self.checked) {
    self.syncing = YES;
    [sender setOn:self.checked animated:NO];
    self.syncing = NO;
  }
}

- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer {
  nv::apple::dispatch_recognizer_press(self.host, self.nodeId, self.pressEnabled, self.syncing, recognizer);
}
#endif

@end

namespace nv::toggle::apple {

namespace {

void apply_toggle_accessibility(NvPlatformView *view,
                                const nv::apple::NodeSemantics *sem,
                                const ToggleProps &props) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Switch ||
                            sem->role == nv::apple::A11yRole::CheckBox;
#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityCheckBoxRole;
    view.accessibilitySubrole = NSAccessibilitySwitchSubrole;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = !props.disabled;
  if (!hidden && !explicit_value) {
    view.accessibilityValue = @(props.checked ? 1 : 0);
  }
#else
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    if (@available(iOS 17.0, *)) {
      view.accessibilityTraits |= UIAccessibilityTraitToggleButton;
    } else {
      view.accessibilityTraits |= UIAccessibilityTraitButton;
    }
  }
  if (!hidden) {
    UIAccessibilityTraits traits = view.accessibilityTraits;
    if (props.disabled) traits |= UIAccessibilityTraitNotEnabled;
    else traits &= ~UIAccessibilityTraitNotEnabled;
    view.accessibilityTraits = traits;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  if (!hidden && !explicit_value) {
    view.accessibilityValue = props.checked ? @"1" : @"0";
  }
#endif
}

class ToggleViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_TOGGLE_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    static std::atomic<bool> probed{false};
    static CGSize cached = CGSizeZero;
    CGSize native_size{};
    if (probed.load(std::memory_order_acquire)) {
      native_size = cached;
    } else if ([NSThread isMainThread]) {
      @autoreleasepool {
#if TARGET_OS_OSX
        const CGSize sz = [[[NSSwitch alloc] initWithFrame:NSZeroRect] fittingSize];
        cached = CGSizeMake(sz.width > 0.0 ? sz.width : 44.0, sz.height > 0.0 ? sz.height : 24.0);
#else
        const CGSize sz = [[[UISwitch alloc] initWithFrame:CGRectZero] sizeThatFits:CGSizeZero];
        cached = CGSizeMake(sz.width > 0.0 ? sz.width : 51.0, sz.height > 0.0 ? sz.height : 31.0);
#endif
      }
      probed.store(true, std::memory_order_release);
      native_size = cached;
    } else {
#if TARGET_OS_OSX
      native_size = CGSizeMake(44.0, 24.0);
#else
      native_size = CGSizeMake(51.0, 31.0);
#endif
    }
    return nv::host::leaf_measure_fixed_box(input, static_cast<float>(native_size.width),
                                            static_cast<float>(native_size.height), out_w, out_h);
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_TOGGLE_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    const nv::host::RowRef init_row = table_.at(ctx.node_index);
    const BOOL init_checked = (init_row.present() && init_row.boolean(NV_TABLE_TOGGLE_CHECKED)) ? YES : NO;
    NvAppleToggleTarget *target = [[NvAppleToggleTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id checked:init_checked];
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
    NvMacSwitch *sw = [[NvMacSwitch alloc] initWithFrame:NSZeroRect];
    sw.nvNodeId = ctx.node_id;
    sw.nvFocusHost = ctx.host;
    sw.target = target;
    sw.action = @selector(handleSwitchAction:);
    sw.wantsLayer = YES;
    return sw;
#else
    UISwitch *sw = [[UISwitch alloc] initWithFrame:CGRectZero];
    sw.tag = static_cast<NSInteger>(ctx.node_id);
    sw.userInteractionEnabled = YES;
    [sw addTarget:target action:@selector(handleSwitchAction:) forControlEvents:UIControlEventValueChanged];
    return sw;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    ToggleProps props{};
    props.label = row.str(NV_TABLE_TOGGLE_LABEL, *ctx.scene);
    props.checked = row.boolean(NV_TABLE_TOGGLE_CHECKED);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    props.disabled = row.boolean(NV_TABLE_TOGGLE_DISABLED) || core_disabled;
    if (const auto c = row.opt_color(NV_TABLE_TOGGLE_TINT)) props.tint = c->packed;

    NvAppleToggleTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.pressEnabled = !props.disabled;
      target.checked = props.checked;
    }

    const nv::apple::NodeSemantics *sem = ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr;

    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *container = (NvAppleContainerView *)view;
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
      container.nvFocusable = (sem == nullptr || sem->focusable) && !props.disabled;
#if !TARGET_OS_OSX
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      if (target != nil) {
        target.pressEnabled = !props.disabled;
#if TARGET_OS_OSX
        nv::apple::sync_node_press_recognizer(container, target, @selector(handleContainerClick:), !props.disabled);
#else
        nv::apple::sync_node_press_recognizer(container, target, @selector(handleContainerTap:), !props.disabled);
#endif
      }
      apply_toggle_accessibility(container, sem, props);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacSwitch class]]) {
      NvMacSwitch *sw = (NvMacSwitch *)view;
      sw.nvNodeId = ctx.node_id;
      sw.nvFocusHost = ctx.host;
      if (target != nil) target.syncing = YES;
      const NSControlStateValue next_state = props.checked ? NSControlStateValueOn : NSControlStateValueOff;
      if (sw.state != next_state) sw.state = next_state;
      if (target != nil) target.syncing = NO;
      sw.enabled = !props.disabled;
      sw.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_toggle_accessibility(sw, sem, props);
    }
#else
    if ([view isKindOfClass:[UISwitch class]]) {
      UISwitch *sw = (UISwitch *)view;
      sw.tag = static_cast<NSInteger>(ctx.node_id);
      if (target != nil) target.syncing = YES;
      if (sw.isOn != props.checked) [sw setOn:props.checked animated:NO];
      if (target != nil) target.syncing = NO;
      sw.enabled = !props.disabled;
      sw.onTintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      sw.userInteractionEnabled =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      apply_toggle_accessibility(sw, sem, props);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleToggleTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacSwitch class]]) {
        NvMacSwitch *sw = (NvMacSwitch *)view;
        sw.target = nil;
        sw.action = nullptr;
        sw.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
        nv::apple::remove_node_press_recognizers(view);
      }
#else
      if ([view isKindOfClass:[UISwitch class]]) {
        [(UISwitch *)view removeTarget:target
                                action:@selector(handleSwitchAction:)
                      forControlEvents:UIControlEventValueChanged];
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
        nv::apple::remove_node_press_recognizers(view);
      }
#endif
      [target invalidate];
      targets_.erase(it);
    }
  }

  bool focus_view(NvPlatformView *_Nonnull view) override { return nv::apple::focus_platform_view(view); }
  bool blur_view(NvPlatformView *_Nonnull view) override { return nv::apple::blur_platform_view(view); }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override { return nv::apple::is_platform_view_focused(view); }

  void clear() noexcept override {
    for (auto &[_, target] : targets_) [target invalidate];
    targets_.clear();
    scene_ = nullptr;
  }

 private:
  const nv::host::SceneReader *scene_ = nullptr;
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, NvAppleToggleTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_toggle_view_component() {
  return std::make_shared<ToggleViewComponent>();
}
bool measure_toggle_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return ToggleViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::toggle::apple
#else
namespace nv::toggle::apple {
std::shared_ptr<nv::apple::NativeViewComponent> make_toggle_view_component() { return nullptr; }
bool measure_toggle_leaf(const NvLeafMeasureInput &, float &, float &) noexcept { return false; }
}  // namespace nv::toggle::apple
#endif
