#import <nv/stepper/apple/plugin.h>

#if TARGET_OS_OSX || TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import "Internal.h"

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/stepper/nv_stepper_policy.generated.h>
#include <nv/stepper/nv_stepper_tables.generated.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>

#if TARGET_OS_OSX
/// Native `NSStepper` subclass preserving native pointer ownership, first-click activation,
/// and runtime focus forwarding.
@interface NvMacStepper : NSStepper <NvNativePointerView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacStepper

- (BOOL)nvOwnsNativePointer { return self.enabled && self.superview != nil && !self.hidden; }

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
/// Native `UIStepper` subclass owning primary pointer taps directly when enabled so
/// `NvIosScrollView` and `EventBridge` never double-fire core `PointerDown`.
@interface NvIosStepper : UIStepper <NvNativePointerView>
@end

@implementation NvIosStepper
- (BOOL)nvOwnsNativePointer {
  return self.enabled && self.userInteractionEnabled && self.superview != nil && !self.hidden;
}
@end

/// Wrapper `UIView` anchoring a `UIStepper` to its intrinsic pill size at the leading edge so
/// stretched flex containers never distort the native segmented stepper control.
@interface NvIosStepperContainer : UIView <NvNativePointerView>
@property (nonatomic, strong, readonly) NvIosStepper *stepper;
@property (nonatomic, assign) BOOL nvRtl;
@end

@implementation NvIosStepperContainer

- (BOOL)nvOwnsNativePointer {
  return self.userInteractionEnabled && self.superview != nil && !self.hidden && _stepper.enabled &&
         _stepper.userInteractionEnabled && _stepper.superview != nil && !_stepper.hidden;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _stepper = [[NvIosStepper alloc] initWithFrame:CGRectZero];
    _stepper.continuous = YES;
    _stepper.autorepeat = YES;
    [self addSubview:_stepper];
    self.isAccessibilityElement = NO;
    self.accessibilityElements = @[_stepper];
  }
  return self;
}

- (void)layoutSubviews {
  [super layoutSubviews];
  const CGRect b = self.bounds;
  if (CGRectIsEmpty(b)) return;
  const CGSize fit = [_stepper sizeThatFits:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
  const CGFloat w = std::min(b.size.width, fit.width > 0.0 ? std::ceil(fit.width) : b.size.width);
  const CGFloat h = std::min(b.size.height, fit.height > 0.0 ? std::ceil(fit.height) : b.size.height);
  const CGFloat x = _nvRtl ? (b.size.width - w) : 0.0;
  const CGFloat y = std::floor((b.size.height - h) * 0.5);
  _stepper.frame = CGRectMake(x, y, w, h);
}

@end
#endif

@interface NvAppleStepperTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, assign) BOOL syncing;
@property (nonatomic, assign) float minVal;
@property (nonatomic, assign) float maxVal;
@property (nonatomic, assign) float stepVal;
@property (nonatomic, assign) BOOL wrapsVal;
@property (nonatomic, assign) float controlledValue;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId value:(float)value;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleStepperAction:(id)sender;
#else
- (void)handleStepperAction:(UIStepper *)sender;
#endif
@end

@implementation NvAppleStepperTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId value:(float)value {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _minVal = 0.0f;
    _maxVal = 100.0f;
    _stepVal = 1.0f;
    _wrapsVal = NO;
    _controlledValue = value;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _syncing = NO;
}

- (void)_dispatchEvent:(uint32_t)eventId value:(float)value {
  if (self.host == nil || self.nodeId == 0u || !self.interactive) return;
  const uint32_t bits = nv::stepper::apple::encode_stepper_value(value);
  [self.host dispatchTableEvent:eventId
                       forTable:NV_TABLE_STEPPER_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:&bits
                   payloadCount:1u
                          bytes:nil];
}

#if TARGET_OS_OSX
- (void)handleStepperAction:(id)sender {
  __strong NvAppleStepperTarget *strongSelf = self;
  if (strongSelf.syncing || !strongSelf.interactive) return;
  NSStepper *stepper = [sender isKindOfClass:[NSStepper class]] ? (NSStepper *)sender : nil;
  if (stepper == nil) return;
  const double raw = stepper.doubleValue;
  strongSelf.syncing = YES;
  stepper.doubleValue = 0.0;
  strongSelf.syncing = NO;
  const int32_t delta = raw > 0.5 ? 1 : (raw < -0.5 ? -1 : 0);
  if (delta == 0) return;
  const auto next = nv::stepper::apple::step_stepper_value(
      strongSelf.controlledValue, strongSelf.minVal, strongSelf.maxVal, strongSelf.stepVal,
      strongSelf.wrapsVal ? true : false, delta);
  if (next.has_value()) {
    [strongSelf _dispatchEvent:NV_STEPPER_EVENT_CHANGE value:*next];
    if (strongSelf.nodeId == 0u) return;
    [strongSelf _dispatchEvent:NV_STEPPER_EVENT_COMMIT value:*next];
  }
}
#else
- (void)handleStepperAction:(UIStepper *)sender {
  __strong NvAppleStepperTarget *strongSelf = self;
  if (strongSelf.syncing || !strongSelf.interactive || sender == nil) return;
  const double raw = sender.value;
  strongSelf.syncing = YES;
  sender.value = 0.0;
  strongSelf.syncing = NO;
  const int32_t delta = raw > 0.5 ? 1 : (raw < -0.5 ? -1 : 0);
  if (delta == 0) return;
  const auto next = nv::stepper::apple::step_stepper_value(
      strongSelf.controlledValue, strongSelf.minVal, strongSelf.maxVal, strongSelf.stepVal,
      strongSelf.wrapsVal ? true : false, delta);
  if (next.has_value()) {
    [strongSelf _dispatchEvent:NV_STEPPER_EVENT_CHANGE value:*next];
    if (strongSelf.nodeId == 0u) return;
    [strongSelf _dispatchEvent:NV_STEPPER_EVENT_COMMIT value:*next];
  }
}
#endif

@end

namespace nv::stepper::apple {

namespace {

void apply_stepper_accessibility(NvPlatformView *view,
                                 const nv::apple::NodeSemantics *sem,
                                 const StepperProps &props,
                                 bool interactive,
                                 float lo,
                                 float hi,
                                 float clamped) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool has_value_now = sem != nullptr && sem->value_now.has_value() && std::isfinite(*sem->value_now);
  const bool has_value_min = sem != nullptr && sem->value_min.has_value() && std::isfinite(*sem->value_min);
  const bool has_value_max = sem != nullptr && sem->value_max.has_value() && std::isfinite(*sem->value_max);
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Slider;

#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityIncrementorRole;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = interactive ? YES : NO;
  if (!hidden && !explicit_value) {
    view.accessibilityMinValue = @(static_cast<double>(has_value_min ? *sem->value_min : lo));
    view.accessibilityMaxValue = @(static_cast<double>(has_value_max ? *sem->value_max : hi));
    view.accessibilityValue = @(static_cast<double>(has_value_now ? *sem->value_now : clamped));
  }
#else
  (void)lo;
  (void)hi;
  (void)has_value_min;
  (void)has_value_max;
  view.accessibilityElementsHidden = hidden ? YES : NO;
  if (hidden) {
    view.isAccessibilityElement = NO;
    view.accessibilityLabel = nil;
    view.accessibilityHint = nil;
    view.accessibilityValue = nil;
    return;
  }
  // `UIStepper` exposes its native decrement/increment buttons to VoiceOver; only mark composite
  // `NvAppleContainerView`s as leaf accessibility elements.
  if (![view isKindOfClass:[UIStepper class]]) {
    if (!explicit_role && default_role) {
      view.isAccessibilityElement = YES;
      view.accessibilityTraits |= UIAccessibilityTraitAdjustable;
    }
    UIAccessibilityTraits traits = view.accessibilityTraits;
    if (!interactive) traits |= UIAccessibilityTraitNotEnabled;
    else traits &= ~UIAccessibilityTraitNotEnabled;
    view.accessibilityTraits = traits;
  } else {
    view.isAccessibilityElement = NO;
  }
  if (explicit_label) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(sem->label);
  } else {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityHint =
      (sem != nullptr && !sem->hint.empty()) ? nv::apple::nsstring_or_nil_from_utf8(sem->hint) : nil;
  if (explicit_value) {
    view.accessibilityValue = nv::apple::nsstring_or_nil_from_utf8(sem->value) ?: @"";
  } else {
    view.accessibilityValue =
        [NSString stringWithFormat:@"%g", static_cast<double>(has_value_now ? *sem->value_now : clamped)];
  }
#endif
}

class StepperViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_STEPPER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    const float policy_w = static_cast<float>(NV_STEPPER_DEFAULT_WIDTH_PX);
    const float policy_h = static_cast<float>(NV_STEPPER_DEFAULT_HEIGHT_PX);
    const float policy_min_w = static_cast<float>(NV_STEPPER_MIN_WIDTH_PX);
    float w = policy_w;
    float h = policy_h;
#if TARGET_OS_OSX
    static std::atomic<bool> probed{false};
    static CGSize cached = CGSizeZero;
    if (probed.load(std::memory_order_acquire)) {
      w = static_cast<float>(cached.width);
      h = static_cast<float>(cached.height);
    } else if ([NSThread isMainThread]) {
      @autoreleasepool {
        NSStepper *probe = [[NSStepper alloc] initWithFrame:NSZeroRect];
        const CGSize sz = probe.fittingSize;
        cached = CGSizeMake(sz.width > 0.0 ? std::ceil(sz.width) : policy_w,
                            sz.height > 0.0 ? std::ceil(sz.height) : policy_h);
      }
      probed.store(true, std::memory_order_release);
      w = static_cast<float>(cached.width);
      h = static_cast<float>(cached.height);
    }
    return nv::host::leaf_measure_clamped_box(input, w, h, std::min(w, policy_min_w), out_w, out_h);
#else
    static std::atomic<float> s_last_w{0.0f};
    static std::atomic<float> s_last_h{0.0f};
    if ([NSThread isMainThread]) {
      @autoreleasepool {
        static NSString *s_cat = nil;
        static CGSize s_size = CGSizeZero;
        NSString *curCat = UIApplication.sharedApplication.preferredContentSizeCategory;
        if (s_size.width <= 0.0 || (curCat != s_cat && ![curCat isEqualToString:s_cat])) {
          UIStepper *probe = [[UIStepper alloc] initWithFrame:CGRectZero];
          const CGSize sz = [probe sizeThatFits:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
          s_size = CGSizeMake(std::max(static_cast<CGFloat>(policy_w), std::ceil(sz.width)),
                              std::max(static_cast<CGFloat>(policy_h), std::ceil(sz.height)));
          s_cat = [curCat copy];
          s_last_w.store(static_cast<float>(s_size.width), std::memory_order_relaxed);
          s_last_h.store(static_cast<float>(s_size.height), std::memory_order_relaxed);
        }
        w = static_cast<float>(s_size.width);
        h = static_cast<float>(s_size.height);
      }
    } else {
      const float lw = s_last_w.load(std::memory_order_relaxed);
      const float lh = s_last_h.load(std::memory_order_relaxed);
      if (lw > 0.0f && lh > 0.0f) {
        w = lw;
        h = lh;
      }
    }
    return nv::host::leaf_measure_clamped_box(input, w, h, policy_min_w, out_w, out_h);
#endif
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_STEPPER_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    const nv::host::RowRef init_row = table_.at(ctx.node_index);
    float init_val = 0.0f;
    if (init_row.present()) {
      init_val = clamp_stepper_value(init_row.f32(NV_TABLE_STEPPER_VALUE), init_row.f32(NV_TABLE_STEPPER_MIN),
                                     init_row.f32(NV_TABLE_STEPPER_MAX));
    }
    NvAppleStepperTarget *target =
        [[NvAppleStepperTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id value:init_val];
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
    NvMacStepper *stepper = [[NvMacStepper alloc] initWithFrame:NSZeroRect];
    stepper.nvNodeId = ctx.node_id;
    stepper.nvFocusHost = ctx.host;
    stepper.autorepeat = YES;
    stepper.target = target;
    stepper.action = @selector(handleStepperAction:);
    stepper.wantsLayer = YES;
    return stepper;
#else
    NvIosStepperContainer *wrap = [[NvIosStepperContainer alloc] initWithFrame:CGRectZero];
    wrap.tag = static_cast<NSInteger>(ctx.node_id);
    wrap.userInteractionEnabled = YES;
    NvIosStepper *stepper = wrap.stepper;
    stepper.tag = static_cast<NSInteger>(ctx.node_id);
    [stepper addTarget:target action:@selector(handleStepperAction:) forControlEvents:UIControlEventValueChanged];
    return wrap;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    StepperProps props{};
    props.value = row.f32(NV_TABLE_STEPPER_VALUE);
    props.min = row.f32(NV_TABLE_STEPPER_MIN);
    props.max = row.f32(NV_TABLE_STEPPER_MAX);
    props.step = row.f32(NV_TABLE_STEPPER_STEP);
    props.wraps = row.boolean(NV_TABLE_STEPPER_WRAPS);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = ctx.tables != nullptr
        ? nv::host::is_subtree_disabled(*ctx.scene, ctx.tables->interaction, ctx.node_index)
        : nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    const bool is_rtl = ctx.scene->layout_direction(ctx.node_index) == NV_LAYOUT_DIR_RTL;
    props.disabled = row.boolean(NV_TABLE_STEPPER_DISABLED) || core_disabled || subtree_disabled;
    props.label = row.str(NV_TABLE_STEPPER_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_STEPPER_TINT)) props.tint = c->packed;

    const auto [lo, hi] = normalize_stepper_bounds(props.min, props.max);
    const float st = normalize_stepper_step(props.step);
    const float clamped = clamp_stepper_value(props.value, lo, hi);
    const bool interactive = !props.disabled && hi > lo;
    const bool can_dec = can_decrement(clamped, lo, hi, props.wraps, !interactive);
    const bool can_inc = can_increment(clamped, lo, hi, props.wraps, !interactive);

    NvAppleStepperTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target.minVal = lo;
      target.maxVal = hi;
      target.stepVal = st;
      target.wrapsVal = props.wraps ? YES : NO;
      target.controlledValue = clamped;
    }

    const nv::apple::NodeSemantics *sem = ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr;

    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *container = (NvAppleContainerView *)view;
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
      container.nvFocusable = (sem == nullptr || sem->focusable) && interactive;
#if !TARGET_OS_OSX
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      apply_stepper_accessibility(container, sem, props, interactive, lo, hi, clamped);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacStepper class]]) {
      NvMacStepper *stepper = (NvMacStepper *)view;
      stepper.nvNodeId = ctx.node_id;
      stepper.nvFocusHost = ctx.host;
      // Virtual step-delta capture (`[-1, 0, +1]` around `0`): preserves native boundary arrow
      // state while routing every step through Rust-identical grid-aligned `f64` math.
      const double vMin = can_dec ? -1.0 : 0.0;
      const double vMax = can_inc ? 1.0 : 0.0;
      if (stepper.minValue != vMin || stepper.maxValue != vMax || stepper.increment != 1.0 ||
          stepper.valueWraps != NO || stepper.doubleValue != 0.0) {
        if (target != nil) target.syncing = YES;
        stepper.minValue = vMin;
        stepper.maxValue = vMax;
        stepper.increment = 1.0;
        stepper.valueWraps = NO;
        stepper.doubleValue = 0.0;
        if (target != nil) target.syncing = NO;
      }
      stepper.enabled = interactive ? YES : NO;
      stepper.userInterfaceLayoutDirection = is_rtl ? NSUserInterfaceLayoutDirectionRightToLeft
                                                    : NSUserInterfaceLayoutDirectionLeftToRight;
      stepper.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_stepper_accessibility(stepper, sem, props, interactive, lo, hi, clamped);
    }
#else
    if ([view isKindOfClass:[NvIosStepperContainer class]]) {
      NvIosStepperContainer *wrap = (NvIosStepperContainer *)view;
      wrap.tag = static_cast<NSInteger>(ctx.node_id);
      const BOOL nextRtl = is_rtl ? YES : NO;
      const BOOL needsLayout = (wrap.nvRtl != nextRtl);
      wrap.nvRtl = nextRtl;
      NvIosStepper *stepper = wrap.stepper;
      stepper.tag = static_cast<NSInteger>(ctx.node_id);
      // Virtual step-delta capture: when interactive (`hi > lo`), at least one of `can_dec`/`can_inc`
      // is true so `vMin < vMax` always holds; when non-interactive, use guaranteed sentinel `(0, 1)`
      // so UIKit never raises `NSInvalidArgumentException` even for `|min| >= 2^53`.
      const double vMin = interactive ? (can_dec ? -1.0 : 0.0) : 0.0;
      const double vMax = interactive ? (can_inc ? 1.0 : 0.0) : 1.0;
      if (stepper.minimumValue != vMin || stepper.maximumValue != vMax || stepper.stepValue != 1.0 ||
          stepper.wraps != NO || stepper.value != 0.0) {
        if (target != nil) target.syncing = YES;
        if (vMin >= stepper.maximumValue) {
          stepper.maximumValue = vMax;
          stepper.minimumValue = vMin;
        } else {
          stepper.minimumValue = vMin;
          stepper.maximumValue = vMax;
        }
        stepper.stepValue = 1.0;
        stepper.wraps = NO;
        stepper.value = 0.0;
        if (target != nil) target.syncing = NO;
      }
      stepper.enabled = interactive ? YES : NO;
      stepper.semanticContentAttribute = is_rtl ? UISemanticContentAttributeForceRightToLeft
                                                : UISemanticContentAttributeForceLeftToRight;
      stepper.tintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      const BOOL hit =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      wrap.userInteractionEnabled = hit;
      stepper.userInteractionEnabled = hit;
      wrap.isAccessibilityElement = NO;
      wrap.accessibilityLabel = nil;
      wrap.accessibilityHint = nil;
      wrap.accessibilityValue = nil;
      wrap.accessibilityTraits = UIAccessibilityTraitNone;
      wrap.accessibilityContainerType = UIAccessibilityContainerTypeNone;
      wrap.accessibilityElementsHidden = (sem != nullptr && sem->hidden) ? YES : NO;
      wrap.accessibilityElements = (sem != nullptr && sem->hidden) ? @[] : @[stepper];
      apply_stepper_accessibility(stepper, sem, props, interactive, lo, hi, clamped);
      if (needsLayout) [wrap setNeedsLayout];
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleStepperTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacStepper class]]) {
        NvMacStepper *stepper = (NvMacStepper *)view;
        stepper.target = nil;
        stepper.action = nullptr;
        stepper.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#else
      if ([view isKindOfClass:[NvIosStepperContainer class]]) {
        [((NvIosStepperContainer *)view).stepper removeTarget:target
                                                       action:nil
                                             forControlEvents:UIControlEventAllEvents];
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#endif
      [target invalidate];
      targets_.erase(it);
    }
  }

  bool focus_view(NvPlatformView *_Nonnull view) override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosStepperContainer class]]) view = ((NvIosStepperContainer *)view).stepper;
#endif
    return nv::apple::focus_platform_view(view);
  }
  bool blur_view(NvPlatformView *_Nonnull view) override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosStepperContainer class]]) view = ((NvIosStepperContainer *)view).stepper;
#endif
    return nv::apple::blur_platform_view(view);
  }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosStepperContainer class]]) view = ((NvIosStepperContainer *)view).stepper;
#endif
    return nv::apple::is_platform_view_focused(view);
  }

  void clear() noexcept override {
    for (auto &[_, target] : targets_) [target invalidate];
    targets_.clear();
    scene_ = nullptr;
  }

 private:
  const nv::host::SceneReader *scene_ = nullptr;
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, NvAppleStepperTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_stepper_view_component() {
  return std::make_shared<StepperViewComponent>();
}
bool measure_stepper_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return StepperViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::stepper::apple
#else
namespace nv::stepper::apple {
std::shared_ptr<nv::apple::NativeViewComponent> make_stepper_view_component() { return nullptr; }
bool measure_stepper_leaf(const NvLeafMeasureInput &, float &, float &) noexcept { return false; }
}  // namespace nv::stepper::apple
#endif
