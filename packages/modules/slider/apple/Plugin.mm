#import <nv/slider/apple/plugin.h>

#if TARGET_OS_OSX || TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/slider/nv_slider_policy.generated.h>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

#include <algorithm>
#include <atomic>
#include <bit>
#include <cmath>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>
#include <utility>

#if TARGET_OS_OSX
/// Native `NSSlider` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacSlider : NSSlider <NvContinuousDragView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacSlider

- (BOOL)nvOwnsContinuousDrag {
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
#else
@class NvAppleSliderTarget;

/// `UISlider` subclass forwarding VoiceOver `accessibilityIncrement`/`accessibilityDecrement`
/// commits explicitly so touch drags only commit once on touch-up (even on iOS 26 fluid sliders
/// where `UISlider.tracking` is `NO` during gesture-driven drags).
@interface NvIosSlider : UISlider <NvContinuousDragView>
@property (nonatomic, weak, nullable) NvAppleSliderTarget *nvTarget;
@end

/// Non-transformed host `UIView` wrapping a real `UISlider` so `SceneReconciler::place()` and
/// `CALayer` chrome/masks operate on an identity transform while vertical rotation and LTR
/// orientation stay isolated on the inner `UISlider`.
@interface NvIosSliderContainer : UIView <NvContinuousDragView>
@property (nonatomic, strong, readonly) NvIosSlider *slider;
@property (nonatomic, assign) BOOL nvVertical;
@end

@implementation NvIosSliderContainer

- (BOOL)nvOwnsContinuousDrag {
  return _slider.enabled;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _slider = [[NvIosSlider alloc] initWithFrame:self.bounds];
    _slider.continuous = YES;
    [self addSubview:_slider];
    self.isAccessibilityElement = NO;
    self.accessibilityElements = @[_slider];
  }
  return self;
}

- (void)setSemanticContentAttribute:(UISemanticContentAttribute)semanticContentAttribute {
  [super setSemanticContentAttribute:semanticContentAttribute];
  _slider.semanticContentAttribute =
      _nvVertical ? UISemanticContentAttributeForceLeftToRight : semanticContentAttribute;
  [_slider setNeedsLayout];
}

- (void)setNvVertical:(BOOL)nvVertical {
  if (_nvVertical == nvVertical) return;
  _nvVertical = nvVertical;
  _slider.semanticContentAttribute =
      nvVertical ? UISemanticContentAttributeForceLeftToRight : self.semanticContentAttribute;
  if (@available(iOS 17.0, tvOS 17.0, *)) {
    if (nvVertical) {
      _slider.traitOverrides.layoutDirection = UITraitEnvironmentLayoutDirectionLeftToRight;
    } else {
      [_slider.traitOverrides removeTrait:[UITraitLayoutDirection class]];
    }
  }
  [self setNeedsLayout];
  [self layoutIfNeeded];
}

- (void)layoutSubviews {
  [super layoutSubviews];
  if (_nvVertical) {
    _slider.transform = CGAffineTransformIdentity;
    _slider.bounds = CGRectMake(0.0, 0.0, self.bounds.size.height, self.bounds.size.width);
    _slider.center = CGPointMake(CGRectGetMidX(self.bounds), CGRectGetMidY(self.bounds));
    _slider.transform = CGAffineTransformMakeRotation(-M_PI_2);
  } else {
    if (!CGAffineTransformIsIdentity(_slider.transform)) {
      _slider.transform = CGAffineTransformIdentity;
    }
    _slider.frame = self.bounds;
  }
}

@end
#endif

@interface NvAppleSliderTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, assign) BOOL syncing;
@property (nonatomic, assign) float minVal;
@property (nonatomic, assign) float maxVal;
@property (nonatomic, assign) float stepVal;
@property (nonatomic, assign) float controlledValue;
#if !TARGET_OS_OSX
@property (nonatomic, assign) BOOL dragging;
#endif

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId value:(float)value;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleSliderAction:(id)sender;
#else
- (void)handleSliderTouchDown:(UISlider *)sender;
- (void)handleSliderChange:(UISlider *)sender;
- (void)handleSliderCommit:(UISlider *)sender;
- (void)handleSliderCancel:(UISlider *)sender;
- (void)handleSliderAccessibilityStep:(float)direction fromSlider:(UISlider *)sender;
#endif
@end

@implementation NvAppleSliderTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId value:(float)value {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _minVal = 0.0f;
    _maxVal = 100.0f;
    _stepVal = 0.0f;
    _controlledValue = value;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _syncing = NO;
#if !TARGET_OS_OSX
  _dragging = NO;
#endif
}

- (void)_dispatchEvent:(uint32_t)eventId value:(float)value {
  if (self.host == nil || self.nodeId == 0u || !self.interactive) return;
  const uint32_t bits = std::bit_cast<uint32_t>(value);
  [self.host dispatchTableEvent:eventId
                       forTable:NV_TABLE_SLIDER_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:&bits
                   payloadCount:1u
                          bytes:nil];
}

#if TARGET_OS_OSX
- (void)handleSliderAction:(id)sender {
  if (self.syncing || !self.interactive) return;
  NSSlider *slider = [sender isKindOfClass:[NSSlider class]] ? (NSSlider *)sender : nil;
  if (slider == nil) return;
  const float raw = static_cast<float>(slider.doubleValue);
  const float q = nv::slider::quantize_slider_value(raw, self.minVal, self.maxVal, self.stepVal);
  if (std::abs(slider.doubleValue - static_cast<double>(q)) > 1e-6) {
    self.syncing = YES;
    slider.doubleValue = static_cast<double>(q);
    self.syncing = NO;
  }
  [self _dispatchEvent:NV_SLIDER_EVENT_CHANGE value:q];
  NSEvent *ev = NSApp != nil ? NSApp.currentEvent : nil;
  const BOOL isLiveDrag =
      (ev != nil && (ev.type == NSEventTypeLeftMouseDown || ev.type == NSEventTypeLeftMouseDragged));
  if (!isLiveDrag) {
    [self _dispatchEvent:NV_SLIDER_EVENT_COMMIT value:q];
  }
  if (std::abs(slider.doubleValue - static_cast<double>(self.controlledValue)) > 1e-6) {
    self.syncing = YES;
    slider.doubleValue = static_cast<double>(self.controlledValue);
    self.syncing = NO;
  }
}
#else
- (void)_snapIosSliderIfNeeded:(UISlider *)sender {
  if (sender != nil && std::abs(sender.value - self.controlledValue) > 1e-6f) {
    self.syncing = YES;
    sender.value = self.controlledValue;
    self.syncing = NO;
  }
}

- (void)handleSliderTouchDown:(UISlider *)sender {
  (void)sender;
  self.dragging = YES;
}

- (void)handleSliderChange:(UISlider *)sender {
  if (self.syncing || !self.interactive || sender == nil) return;
  const float q = nv::slider::quantize_slider_value(sender.value, self.minVal, self.maxVal, self.stepVal);
  [self _dispatchEvent:NV_SLIDER_EVENT_CHANGE value:q];
}

- (void)handleSliderCommit:(UISlider *)sender {
  self.dragging = NO;
  if (self.syncing || sender == nil || self.nodeId == 0u) return;
  if (self.interactive) {
    const float q = nv::slider::quantize_slider_value(sender.value, self.minVal, self.maxVal, self.stepVal);
    [self _dispatchEvent:NV_SLIDER_EVENT_CHANGE value:q];
    [self _dispatchEvent:NV_SLIDER_EVENT_COMMIT value:q];
    if (self.nodeId == 0u) return;
  }
  [self _snapIosSliderIfNeeded:sender];
}

- (void)handleSliderCancel:(UISlider *)sender {
  self.dragging = NO;
  if (self.syncing || sender == nil || self.nodeId == 0u) return;
  [self _snapIosSliderIfNeeded:sender];
}

- (void)handleSliderAccessibilityStep:(float)direction fromSlider:(UISlider *)sender {
  if (self.syncing || !self.interactive || sender == nil || !sender.enabled || self.nodeId == 0u) return;
  const float span = self.maxVal - self.minVal;
  if (!(span > 0.0f)) return;
  const float delta = self.stepVal > 0.0f ? self.stepVal : (span * 0.1f);
  const float next =
      nv::slider::quantize_slider_value(self.controlledValue + direction * delta, self.minVal, self.maxVal, self.stepVal);
  if (std::abs(next - self.controlledValue) <= 1e-6f) return;
  [self _dispatchEvent:NV_SLIDER_EVENT_CHANGE value:next];
  [self _dispatchEvent:NV_SLIDER_EVENT_COMMIT value:next];
  if (self.nodeId == 0u) return;
  [self _snapIosSliderIfNeeded:sender];
}
#endif

@end

#if !TARGET_OS_OSX
@implementation NvIosSlider

- (BOOL)nvOwnsContinuousDrag {
  return self.enabled;
}

- (void)accessibilityIncrement {
  if (!self.enabled) return;
  [self.nvTarget handleSliderAccessibilityStep:1.0f fromSlider:self];
}

- (void)accessibilityDecrement {
  if (!self.enabled) return;
  [self.nvTarget handleSliderAccessibilityStep:-1.0f fromSlider:self];
}

@end
#endif

namespace nv::slider::apple {

namespace {

void apply_slider_accessibility(NvPlatformView *view,
                                const nv::apple::NodeSemantics *sem,
                                const SliderProps &props,
                                bool interactive,
                                float lo,
                                float hi,
                                float quantized) {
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
    view.accessibilityRole = NSAccessibilitySliderRole;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = interactive ? YES : NO;
  if (!hidden && !explicit_value) {
    view.accessibilityMinValue = @(static_cast<double>(has_value_min ? *sem->value_min : lo));
    view.accessibilityMaxValue = @(static_cast<double>(has_value_max ? *sem->value_max : hi));
    view.accessibilityValue = @(static_cast<double>(has_value_now ? *sem->value_now : quantized));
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
  if (!explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitAdjustable;
  }
  UIAccessibilityTraits traits = view.accessibilityTraits;
  if (!interactive) traits |= UIAccessibilityTraitNotEnabled;
  else traits &= ~UIAccessibilityTraitNotEnabled;
  view.accessibilityTraits = traits;
  if (explicit_label) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(sem->label);
  } else {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityHint = (sem != nullptr && !sem->hint.empty()) ? nv::apple::nsstring_or_nil_from_utf8(sem->hint) : nil;
  if (explicit_value) {
    view.accessibilityValue = nv::apple::nsstring_or_nil_from_utf8(sem->value) ?: @"";
  } else {
    view.accessibilityValue = [NSString stringWithFormat:@"%g", static_cast<double>(has_value_now ? *sem->value_now : quantized)];
  }
#endif
}

class SliderViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    const bool vertical = nv::host::leaf_row_bits(input, NV_TABLE_SLIDER_VERTICAL) != 0u;
    const float inset_x = nv::host::leaf_clamp_non_neg(input.padding_x) + nv::host::leaf_clamp_non_neg(input.border_width) * 2.0f;
    const float inset_y = nv::host::leaf_clamp_non_neg(input.padding_y) + nv::host::leaf_clamp_non_neg(input.border_width) * 2.0f;
    float thickness = static_cast<float>(NV_SLIDER_THICKNESS_PX);
#if !TARGET_OS_OSX
    static std::atomic<float> s_ios_thickness{0.0f};
    const float cached = s_ios_thickness.load(std::memory_order_relaxed);
    if (cached > 0.0f) {
      thickness = cached;
    } else if ([NSThread isMainThread]) {
      UISlider *probe = [[UISlider alloc] initWithFrame:CGRectZero];
      const CGFloat h = probe.intrinsicContentSize.height;
      if (h > 0.0) thickness = std::max(thickness, static_cast<float>(std::ceil(h)));
      s_ios_thickness.store(thickness, std::memory_order_relaxed);
    }
#endif
    const float base_w = vertical ? thickness : static_cast<float>(NV_SLIDER_DEFAULT_LENGTH_PX);
    const float base_h = vertical ? static_cast<float>(NV_SLIDER_DEFAULT_LENGTH_PX) : thickness;
    const float cw = std::max(0.0f, base_w - inset_x);
    const float ch = std::max(0.0f, base_h - inset_y);
    const float thumb_w = std::max(0.0f, static_cast<float>(NV_SLIDER_THUMB_DIAMETER_PX) - inset_x);
    const float thumb_h = std::max(0.0f, static_cast<float>(NV_SLIDER_THUMB_DIAMETER_PX) - inset_y);
    float iw = cw;
    float ih = ch;
    if (!vertical) {
      if (input.avail_width_kind == NV_AVAIL_SPACE_DEFINITE) iw = std::min(cw, nv::host::leaf_clamp_non_neg(input.avail_width));
      else if (input.avail_width_kind == NV_AVAIL_SPACE_MIN_CONTENT) iw = thumb_w;
    } else {
      if (input.avail_height_kind == NV_AVAIL_SPACE_DEFINITE) ih = std::min(ch, nv::host::leaf_clamp_non_neg(input.avail_height));
      else if (input.avail_height_kind == NV_AVAIL_SPACE_MIN_CONTENT) ih = thumb_h;
    }
    out_w = nv::host::leaf_has_known(input.known_width) ? nv::host::leaf_clamp_non_neg(input.known_width) : iw;
    out_h = nv::host::leaf_has_known(input.known_height) ? nv::host::leaf_clamp_non_neg(input.known_height) : ih;
    return true;
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_SLIDER_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    const nv::host::RowRef init_row = table_.at(ctx.node_index);
    float init_val = 0.0f;
    if (init_row.present()) {
      init_val = nv::slider::quantize_slider_value(init_row.f32(NV_TABLE_SLIDER_VALUE), init_row.f32(NV_TABLE_SLIDER_MIN),
                                                   init_row.f32(NV_TABLE_SLIDER_MAX), init_row.f32(NV_TABLE_SLIDER_STEP));
    }
    NvAppleSliderTarget *target = [[NvAppleSliderTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id value:init_val];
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
    NvMacSlider *slider = [[NvMacSlider alloc] initWithFrame:NSZeroRect];
    slider.nvNodeId = ctx.node_id;
    slider.nvFocusHost = ctx.host;
    slider.continuous = YES;
    slider.target = target;
    slider.action = @selector(handleSliderAction:);
    slider.wantsLayer = YES;
    return slider;
#else
    NvIosSliderContainer *wrap = [[NvIosSliderContainer alloc] initWithFrame:CGRectZero];
    wrap.tag = static_cast<NSInteger>(ctx.node_id);
    wrap.userInteractionEnabled = YES;
    NvIosSlider *slider = wrap.slider;
    slider.nvTarget = target;
    slider.tag = static_cast<NSInteger>(ctx.node_id);
    [slider addTarget:target action:@selector(handleSliderTouchDown:) forControlEvents:UIControlEventTouchDown];
    [slider addTarget:target action:@selector(handleSliderChange:) forControlEvents:UIControlEventValueChanged];
    [slider addTarget:target
                  action:@selector(handleSliderCommit:)
        forControlEvents:(UIControlEventTouchUpInside | UIControlEventTouchUpOutside)];
    [slider addTarget:target action:@selector(handleSliderCancel:) forControlEvents:UIControlEventTouchCancel];
    return wrap;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    SliderProps props{};
    props.value = row.f32(NV_TABLE_SLIDER_VALUE);
    props.min = row.f32(NV_TABLE_SLIDER_MIN);
    props.max = row.f32(NV_TABLE_SLIDER_MAX);
    props.step = row.f32(NV_TABLE_SLIDER_STEP);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    props.disabled = row.boolean(NV_TABLE_SLIDER_DISABLED) || core_disabled || subtree_disabled;
    props.vertical = row.boolean(NV_TABLE_SLIDER_VERTICAL);
    props.label = row.str(NV_TABLE_SLIDER_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_SLIDER_TINT)) props.tint = c->packed;

    const auto [lo, hi] = nv::slider::normalize_slider_bounds(props.min, props.max);
    const bool interactive = !props.disabled && hi > lo;
    const float q = nv::slider::quantize_slider_value(props.value, lo, hi, props.step);

    NvAppleSliderTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target.minVal = lo;
      target.maxVal = hi;
      target.stepVal = props.step;
      target.controlledValue = q;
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
      apply_slider_accessibility(container, sem, props, interactive, lo, hi, q);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacSlider class]]) {
      NvMacSlider *slider = (NvMacSlider *)view;
      slider.nvNodeId = ctx.node_id;
      slider.nvFocusHost = ctx.host;
      if (target != nil) target.syncing = YES;
      slider.vertical = props.vertical ? YES : NO;
      slider.minValue = static_cast<double>(lo);
      slider.maxValue = static_cast<double>(hi > lo ? hi : lo + 1.0f);
      slider.doubleValue = static_cast<double>(q);
      if (target != nil) target.syncing = NO;
      slider.continuous = YES;
      slider.enabled = interactive ? YES : NO;
      slider.trackFillColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      slider.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_slider_accessibility(slider, sem, props, interactive, lo, hi, q);
    }
#else
    if ([view isKindOfClass:[NvIosSliderContainer class]]) {
      NvIosSliderContainer *wrap = (NvIosSliderContainer *)view;
      wrap.tag = static_cast<NSInteger>(ctx.node_id);
      UISlider *slider = wrap.slider;
      slider.tag = static_cast<NSInteger>(ctx.node_id);
      if (target != nil) {
        target.syncing = YES;
        if (!interactive) target.dragging = NO;
      }
      wrap.nvVertical = props.vertical ? YES : NO;
      const float maxV = hi > lo ? hi : lo + 1.0f;
      if (std::abs(slider.minimumValue - lo) > 1e-6f) slider.minimumValue = lo;
      if (std::abs(slider.maximumValue - maxV) > 1e-6f) slider.maximumValue = maxV;
      if (!(target != nil && target.dragging) && !slider.tracking && std::abs(slider.value - q) > 1e-6f) {
        slider.value = q;
      }
      if (target != nil) target.syncing = NO;
      slider.enabled = interactive ? YES : NO;
      slider.minimumTrackTintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      const BOOL hit =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      wrap.userInteractionEnabled = hit;
      slider.userInteractionEnabled = hit;
      // Keep the wrapper transparent to accessibility and clear stale attributes written onto it.
      wrap.isAccessibilityElement = NO;
      wrap.accessibilityLabel = nil;
      wrap.accessibilityHint = nil;
      wrap.accessibilityValue = nil;
      wrap.accessibilityTraits = UIAccessibilityTraitNone;
      wrap.accessibilityContainerType = UIAccessibilityContainerTypeNone;
      wrap.accessibilityElementsHidden = (sem != nullptr && sem->hidden) ? YES : NO;
      wrap.accessibilityElements = (sem != nullptr && sem->hidden) ? @[] : @[slider];
      apply_slider_accessibility(slider, sem, props, interactive, lo, hi, q);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleSliderTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacSlider class]]) {
        NvMacSlider *slider = (NvMacSlider *)view;
        slider.target = nil;
        slider.action = nullptr;
        slider.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#else
      if ([view isKindOfClass:[NvIosSliderContainer class]]) {
        NvIosSlider *slider = ((NvIosSliderContainer *)view).slider;
        slider.nvTarget = nil;
        [slider removeTarget:target action:nil forControlEvents:UIControlEventAllEvents];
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
    if ([view isKindOfClass:[NvIosSliderContainer class]]) view = ((NvIosSliderContainer *)view).slider;
#endif
    return nv::apple::focus_platform_view(view);
  }
  bool blur_view(NvPlatformView *_Nonnull view) override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosSliderContainer class]]) view = ((NvIosSliderContainer *)view).slider;
#endif
    return nv::apple::blur_platform_view(view);
  }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosSliderContainer class]]) view = ((NvIosSliderContainer *)view).slider;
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
  std::unordered_map<uint32_t, NvAppleSliderTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_slider_view_component() {
  return std::make_shared<SliderViewComponent>();
}
bool measure_slider_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return SliderViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::slider::apple
#else
namespace nv::slider::apple {
std::shared_ptr<nv::apple::NativeViewComponent> make_slider_view_component() { return nullptr; }
bool measure_slider_leaf(const NvLeafMeasureInput &, float &, float &) noexcept { return false; }
}  // namespace nv::slider::apple
#endif
