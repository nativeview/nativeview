#import <nv/slider/apple/plugin.h>

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/host/bound_table.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/slider/nv_slider_tables.generated.h>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace {

std::pair<float, float> normalize_slider_bounds(float min_v, float max_v) noexcept {
  if (!std::isfinite(min_v) || !std::isfinite(max_v)) return {0.0f, 0.0f};
  const float lo = std::min(min_v, max_v);
  const float hi = std::max(min_v, max_v);
  return {lo == 0.0f ? 0.0f : lo, hi == 0.0f ? 0.0f : hi};
}

float quantize_slider_value(float value, float min_v, float max_v, float step_v) noexcept {
  const auto [lo, hi] = normalize_slider_bounds(min_v, max_v);
  if (!std::isfinite(value) || hi <= lo) return lo;
  const float clamped = std::clamp(value, lo, hi);
  if (!std::isfinite(step_v) || step_v <= 0.0f || clamped >= hi) {
    return clamped == 0.0f ? 0.0f : clamped;
  }
  const double lo64 = static_cast<double>(lo);
  const double hi64 = static_cast<double>(hi);
  const double step64 = static_cast<double>(step_v);
  const double span64 = hi64 - lo64;
  if (!std::isfinite(span64) || step64 < span64 * 1e-7) {
    return clamped == 0.0f ? 0.0f : clamped;
  }
  const double steps = std::round((static_cast<double>(clamped) - lo64) / step64);
  const float snapped = static_cast<float>(std::clamp(lo64 + steps * step64, lo64, hi64));
  return snapped == 0.0f ? 0.0f : snapped;
}

}  // namespace

#if TARGET_OS_OSX
/// Native `NSSlider` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacSlider : NSSlider
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacSlider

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
/// Native `UISlider` subclass safely handling `-M_PI_2` vertical rotation alongside `setFrame:`.
@interface NvIosSlider : UISlider
@property (nonatomic, assign) BOOL nvVertical;
@end

@implementation NvIosSlider

- (void)setNvVertical:(BOOL)nvVertical {
  if (_nvVertical == nvVertical) return;
  const CGRect outer = self.frame;
  _nvVertical = nvVertical;
  [self setFrame:outer];
}

- (void)setFrame:(CGRect)frame {
  if (_nvVertical) {
    self.transform = CGAffineTransformIdentity;
    [super setFrame:CGRectMake(0.0, 0.0, frame.size.height, frame.size.width)];
    self.center = CGPointMake(CGRectGetMidX(frame), CGRectGetMidY(frame));
    self.transform = CGAffineTransformMakeRotation(-M_PI_2);
  } else {
    if (!CGAffineTransformIsIdentity(self.transform)) {
      self.transform = CGAffineTransformIdentity;
    }
    [super setFrame:frame];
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

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleSliderAction:(id)sender;
#else
- (void)handleSliderChange:(UISlider *)sender;
- (void)handleSliderCommit:(UISlider *)sender;
#endif
@end

@implementation NvAppleSliderTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _minVal = 0.0f;
    _maxVal = 100.0f;
    _stepVal = 0.0f;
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
  const float q = quantize_slider_value(raw, self.minVal, self.maxVal, self.stepVal);
  if (std::abs(slider.doubleValue - static_cast<double>(q)) > 1e-6) {
    self.syncing = YES;
    slider.doubleValue = static_cast<double>(q);
    self.syncing = NO;
  }
  [self _dispatchEvent:NV_SLIDER_EVENT_CHANGE value:q];
  NSEvent *ev = NSApp != nil ? NSApp.currentEvent : nil;
  const BOOL isCommit = (ev == nil || ev.type == NSEventTypeLeftMouseUp ||
                         ev.type == NSEventTypeKeyUp || ev.type == NSEventTypeKeyDown);
  if (isCommit) {
    [self _dispatchEvent:NV_SLIDER_EVENT_COMMIT value:q];
  }
}
#else
- (float)_quantizeIosSlider:(UISlider *)sender {
  const float q = quantize_slider_value(sender.value, self.minVal, self.maxVal, self.stepVal);
  if (std::abs(sender.value - q) > 1e-6f) {
    self.syncing = YES;
    sender.value = q;
    self.syncing = NO;
  }
  return q;
}

- (void)handleSliderChange:(UISlider *)sender {
  if (self.syncing || !self.interactive || sender == nil) return;
  const float q = [self _quantizeIosSlider:sender];
  [self _dispatchEvent:NV_SLIDER_EVENT_CHANGE value:q];
}

- (void)handleSliderCommit:(UISlider *)sender {
  if (self.syncing || !self.interactive || sender == nil) return;
  const float q = [self _quantizeIosSlider:sender];
  [self _dispatchEvent:NV_SLIDER_EVENT_COMMIT value:q];
}
#endif

@end

namespace nv::slider::apple {

namespace {

void apply_slider_accessibility(NvPlatformView *view,
                                const nv::apple::NodeSemantics *sem,
                                const SliderProps &props,
                                float lo,
                                float hi,
                                float quantized) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool has_value_now = sem != nullptr && sem->value_now.has_value();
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
  view.accessibilityEnabled = !props.disabled;
  if (!hidden && !explicit_value && !has_value_now) {
    view.accessibilityMinValue = @(static_cast<double>(lo));
    view.accessibilityMaxValue = @(static_cast<double>(hi));
    view.accessibilityValue = @(static_cast<double>(quantized));
  }
#else
  (void)lo;
  (void)hi;
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitAdjustable;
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
  if (!hidden && !explicit_value && !has_value_now) {
    view.accessibilityValue = [NSString stringWithFormat:@"%g", static_cast<double>(quantized)];
  }
#endif
}

class SliderViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_SLIDER_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleSliderTarget *target = [[NvAppleSliderTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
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
    NvIosSlider *slider = [[NvIosSlider alloc] initWithFrame:CGRectZero];
    slider.tag = static_cast<NSInteger>(ctx.node_id);
    slider.continuous = YES;
    slider.userInteractionEnabled = YES;
    [slider addTarget:target action:@selector(handleSliderChange:) forControlEvents:UIControlEventValueChanged];
    [slider addTarget:target
                  action:@selector(handleSliderCommit:)
        forControlEvents:(UIControlEventTouchUpInside | UIControlEventTouchUpOutside | UIControlEventTouchCancel)];
    return slider;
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
    props.disabled = row.boolean(NV_TABLE_SLIDER_DISABLED) || core_disabled;
    props.vertical = row.boolean(NV_TABLE_SLIDER_VERTICAL);
    props.label = row.str(NV_TABLE_SLIDER_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_SLIDER_TINT)) props.tint = c->packed;

    const auto [lo, hi] = normalize_slider_bounds(props.min, props.max);
    const float q = quantize_slider_value(props.value, lo, hi, props.step);

    NvAppleSliderTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = !props.disabled;
      target.minVal = lo;
      target.maxVal = hi;
      target.stepVal = props.step;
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
      apply_slider_accessibility(container, sem, props, lo, hi, q);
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
      slider.maxValue = static_cast<double>(hi);
      slider.doubleValue = static_cast<double>(q);
      if (target != nil) target.syncing = NO;
      slider.continuous = YES;
      slider.enabled = !props.disabled;
      slider.trackFillColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      slider.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_slider_accessibility(slider, sem, props, lo, hi, q);
    }
#else
    if ([view isKindOfClass:[NvIosSlider class]]) {
      NvIosSlider *slider = (NvIosSlider *)view;
      slider.tag = static_cast<NSInteger>(ctx.node_id);
      if (target != nil) target.syncing = YES;
      slider.nvVertical = props.vertical ? YES : NO;
      slider.minimumValue = lo;
      slider.maximumValue = hi;
      slider.value = q;
      if (target != nil) target.syncing = NO;
      slider.enabled = !props.disabled;
      slider.minimumTrackTintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      slider.userInteractionEnabled =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      apply_slider_accessibility(slider, sem, props, lo, hi, q);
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
      if ([view isKindOfClass:[UISlider class]]) {
        [(UISlider *)view removeTarget:target action:nil forControlEvents:UIControlEventAllEvents];
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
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
  std::unordered_map<uint32_t, NvAppleSliderTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_slider_view_component() {
  return std::make_shared<SliderViewComponent>();
}

}  // namespace nv::slider::apple
