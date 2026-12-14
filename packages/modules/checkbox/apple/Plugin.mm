#import <nv/checkbox/apple/plugin.h>

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/node_press.h>

#include <nv/checkbox/nv_checkbox_policy.generated.h>
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>

#if TARGET_OS_OSX
static NSControlStateValue nv_checkbox_ns_state(uint8_t raw_state) noexcept {
  switch (raw_state) {
    case NV_CHECKBOX_STATE_CHECKED: return NSControlStateValueOn;
    case NV_CHECKBOX_STATE_INDETERMINATE: return NSControlStateValueMixed;
    default: return NSControlStateValueOff;
  }
}

/// Native `NSButton` (`NSButtonTypeSwitch`) subclass preserving first-click activation and focus forwarding.
@interface NvMacCheckbox : NSButton
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacCheckbox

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
#else
static NSString *nv_checkbox_symbol_name(uint8_t raw_state) noexcept {
  switch (raw_state) {
    case NV_CHECKBOX_STATE_CHECKED: return @"checkmark.square.fill";
    case NV_CHECKBOX_STATE_INDETERMINATE: return @"minus.square.fill";
    default: return @"square";
  }
}
#endif

@interface NvAppleCheckboxTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL pressEnabled;
@property (nonatomic, assign) uint8_t checkboxState;
@property (nonatomic, assign) BOOL syncing;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId state:(uint8_t)state;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleCheckboxAction:(id)sender;
- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer;
#else
- (void)handleCheckboxAction:(UIButton *)sender;
- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer;
#endif
@end

@implementation NvAppleCheckboxTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId state:(uint8_t)state {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _checkboxState = state;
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
- (void)handleCheckboxAction:(id)sender {
  if (self.syncing) return;
  NSButton *btn = [sender isKindOfClass:[NSButton class]] ? (NSButton *)sender : nil;
  const BOOL consumed = [self.host consumeRawPointerRelease];
  if (!consumed) {
    const CGPoint mid = btn != nil ? CGPointMake(NSMidX(btn.bounds), NSMidY(btn.bounds)) : CGPointZero;
    nv::apple::dispatch_control_press(self.host, self.nodeId, self.pressEnabled, mid);
  }
  if (btn != nil) {
    const NSControlStateValue desired = nv_checkbox_ns_state(self.checkboxState);
    if (btn.state != desired) {
      self.syncing = YES;
      btn.state = desired;
      self.syncing = NO;
    }
  }
}

- (void)handleContainerClick:(NvAppleNodePressRecognizer *)recognizer {
  nv::apple::dispatch_recognizer_press(self.host, self.nodeId, self.pressEnabled, self.syncing, recognizer);
}
#else
- (void)handleCheckboxAction:(UIButton *)sender {
  if (self.syncing || [self.host consumeRawPointerRelease]) return;
  const CGPoint mid = sender != nil ? CGPointMake(CGRectGetMidX(sender.bounds), CGRectGetMidY(sender.bounds)) : CGPointZero;
  nv::apple::dispatch_control_press(self.host, self.nodeId, self.pressEnabled, mid);
}

- (void)handleContainerTap:(NvAppleNodePressRecognizer *)recognizer {
  nv::apple::dispatch_recognizer_press(self.host, self.nodeId, self.pressEnabled, self.syncing, recognizer);
}
#endif

@end

namespace nv::checkbox::apple {

namespace {

void apply_checkbox_accessibility(NvPlatformView *view,
                                  const nv::apple::NodeSemantics *sem,
                                  const CheckboxProps &props) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::CheckBox;
#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityCheckBoxRole;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = !props.disabled;
  if (!hidden && !explicit_value) {
    const int val = props.state == NV_CHECKBOX_STATE_INDETERMINATE
                        ? 2
                        : (props.state == NV_CHECKBOX_STATE_CHECKED ? 1 : 0);
    view.accessibilityValue = @(val);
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
    if (props.state == NV_CHECKBOX_STATE_CHECKED) traits |= UIAccessibilityTraitSelected;
    else traits &= ~UIAccessibilityTraitSelected;
    view.accessibilityTraits = traits;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  if (!hidden && !explicit_value) {
    view.accessibilityValue = props.state == NV_CHECKBOX_STATE_INDETERMINATE
                                  ? @"mixed"
                                  : (props.state == NV_CHECKBOX_STATE_CHECKED ? @"1" : @"0");
  }
#endif
}

class CheckboxViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_CHECKBOX_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
#if TARGET_OS_OSX
    const float sz = static_cast<float>(NV_CHECKBOX_BOX_SIZE_PX);
#else
    const float sz = std::max(static_cast<float>(NV_CHECKBOX_BOX_SIZE_PX), 24.0f);
#endif
    return nv::host::leaf_measure_fixed_box(input, sz, sz, out_w, out_h);
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_CHECKBOX_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    const nv::host::RowRef init_row = table_.at(ctx.node_index);
    const uint8_t init_state =
        init_row.present() ? static_cast<uint8_t>(init_row.bits(NV_TABLE_CHECKBOX_STATE)) : NV_CHECKBOX_STATE_UNCHECKED;
    NvAppleCheckboxTarget *target =
        [[NvAppleCheckboxTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id state:init_state];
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
    NvMacCheckbox *btn = [[NvMacCheckbox alloc] initWithFrame:NSZeroRect];
    [btn setButtonType:NSButtonTypeSwitch];
    btn.allowsMixedState = YES;
    btn.title = @"";
    btn.nvNodeId = ctx.node_id;
    btn.nvFocusHost = ctx.host;
    btn.target = target;
    btn.action = @selector(handleCheckboxAction:);
    btn.wantsLayer = YES;
    return btn;
#else
    UIButton *btn = [UIButton buttonWithType:UIButtonTypeSystem];
    btn.frame = CGRectZero;
    btn.tag = static_cast<NSInteger>(ctx.node_id);
    btn.userInteractionEnabled = YES;
    [btn setImage:[UIImage systemImageNamed:nv_checkbox_symbol_name(init_state)] forState:UIControlStateNormal];
    [btn addTarget:target action:@selector(handleCheckboxAction:) forControlEvents:UIControlEventPrimaryActionTriggered];
    return btn;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    CheckboxProps props{};
    props.label = row.str(NV_TABLE_CHECKBOX_LABEL, *ctx.scene);
    props.state = static_cast<uint8_t>(row.bits(NV_TABLE_CHECKBOX_STATE));
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    props.disabled = row.boolean(NV_TABLE_CHECKBOX_DISABLED) || core_disabled || subtree_disabled;
    if (const auto c = row.opt_color(NV_TABLE_CHECKBOX_TINT)) props.tint = c->packed;

    NvAppleCheckboxTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.pressEnabled = !props.disabled;
      target.checkboxState = props.state;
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
#if TARGET_OS_OSX
        nv::apple::sync_node_press_recognizer(container, target, @selector(handleContainerClick:), !props.disabled);
#else
        nv::apple::sync_node_press_recognizer(container, target, @selector(handleContainerTap:), !props.disabled);
#endif
      }
      apply_checkbox_accessibility(container, sem, props);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacCheckbox class]]) {
      NvMacCheckbox *btn = (NvMacCheckbox *)view;
      btn.nvNodeId = ctx.node_id;
      btn.nvFocusHost = ctx.host;
      btn.allowsMixedState = YES;
      if (btn.title.length != 0u) btn.title = @"";
      if (target != nil) target.syncing = YES;
      const NSControlStateValue next_state = nv_checkbox_ns_state(props.state);
      if (btn.state != next_state) btn.state = next_state;
      if (target != nil) target.syncing = NO;
      btn.enabled = !props.disabled;
      btn.contentTintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      btn.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_checkbox_accessibility(btn, sem, props);
    }
#else
    if ([view isKindOfClass:[UIButton class]]) {
      UIButton *btn = (UIButton *)view;
      btn.tag = static_cast<NSInteger>(ctx.node_id);
      if (target != nil) target.syncing = YES;
      UIImageSymbolConfiguration *symCfg =
          [UIImageSymbolConfiguration configurationWithPointSize:20.0 weight:UIImageSymbolWeightMedium];
      [btn setImage:[UIImage systemImageNamed:nv_checkbox_symbol_name(props.state) withConfiguration:symCfg]
           forState:UIControlStateNormal];
      if (target != nil) target.syncing = NO;
      btn.enabled = !props.disabled;
      if (props.tint.has_value()) {
        btn.tintColor = nv::apple::color_from_rgba(*props.tint);
      } else {
        btn.tintColor = props.state == NV_CHECKBOX_STATE_UNCHECKED ? [UIColor secondaryLabelColor] : nil;
      }
      btn.userInteractionEnabled =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      apply_checkbox_accessibility(btn, sem, props);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleCheckboxTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacCheckbox class]]) {
        NvMacCheckbox *btn = (NvMacCheckbox *)view;
        btn.target = nil;
        btn.action = nullptr;
        btn.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
        nv::apple::remove_node_press_recognizers(view);
      }
#else
      if ([view isKindOfClass:[UIButton class]]) {
        [(UIButton *)view removeTarget:target
                                action:@selector(handleCheckboxAction:)
                      forControlEvents:UIControlEventPrimaryActionTriggered];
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
  std::unordered_map<uint32_t, NvAppleCheckboxTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_checkbox_view_component() {
  return std::make_shared<CheckboxViewComponent>();
}

bool measure_checkbox_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return CheckboxViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::checkbox::apple
