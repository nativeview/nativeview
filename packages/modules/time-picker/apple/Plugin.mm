#import <nv/time_picker/apple/plugin.h>

#if TARGET_OS_OSX || TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import "Internal.h"

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/time_picker/nv_time_picker_policy.generated.h>
#include <nv/time_picker/nv_time_picker_tables.generated.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>

#if TARGET_OS_OSX
/// Native `NSDatePicker` subclass preserving native pointer ownership, first-click activation,
/// and runtime focus forwarding.
@interface NvMacTimePicker : NSDatePicker <NvNativePointerView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacTimePicker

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
/// Native `UIDatePicker` subclass owning primary pointer taps directly when enabled so
/// `NvIosScrollView` and `EventBridge` never double-fire core `PointerDown`.
@interface NvIosTimePicker : UIDatePicker <NvNativePointerView>
@end

@implementation NvIosTimePicker
- (BOOL)nvOwnsNativePointer {
  return self.enabled && self.userInteractionEnabled && self.superview != nil && !self.hidden;
}
@end

/// Wrapper `UIView` anchoring a compact time `UIDatePicker` to its intrinsic pill size at the
/// leading edge so stretched flex containers never create a wide dead-space hit box.
@interface NvIosTimePickerContainer : UIView <NvNativePointerView>
@property (nonatomic, strong, readonly) NvIosTimePicker *picker;
@property (nonatomic, assign) BOOL nvRtl;
@property (nonatomic, assign) int32_t nvDisplayedSeconds;
@property (nonatomic, assign) BOOL nvUse24h;
@end

inline CGSize ios_compact_picker_fit_size(UIDatePicker *_Nonnull picker) {
  const CGSize compressed = [picker systemLayoutSizeFittingSize:UILayoutFittingCompressedSize];
  if (std::isfinite(compressed.width) && compressed.width > 0.0 &&
      std::isfinite(compressed.height) && compressed.height > 0.0) {
    return compressed;
  }
  const CGSize fallback = [picker sizeThatFits:CGSizeZero];
  return CGSizeMake(std::isfinite(fallback.width) && fallback.width > 0.0 ? fallback.width : 0.0,
                    std::isfinite(fallback.height) && fallback.height > 0.0 ? fallback.height : 0.0);
}

@implementation NvIosTimePickerContainer

- (BOOL)nvOwnsNativePointer {
  return self.userInteractionEnabled && self.superview != nil && !self.hidden && _picker.enabled &&
         _picker.userInteractionEnabled && _picker.superview != nil && !_picker.hidden;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _picker = [[NvIosTimePicker alloc] initWithFrame:CGRectZero];
    _picker.datePickerMode = UIDatePickerModeTime;
    if (@available(iOS 14.0, *)) {
      _picker.preferredDatePickerStyle = UIDatePickerStyleCompact;
    }
    _picker.contentHorizontalAlignment = UIControlContentHorizontalAlignmentLeading;
    [self addSubview:_picker];
    self.isAccessibilityElement = NO;
    self.accessibilityElements = @[_picker];
  }
  return self;
}

- (void)layoutSubviews {
  [super layoutSubviews];
  const CGRect b = self.bounds;
  if (CGRectIsEmpty(b)) return;
  const CGSize fit = ios_compact_picker_fit_size(_picker);
  const CGFloat w = std::min(b.size.width, fit.width > 0.0 ? std::ceil(fit.width) : b.size.width);
  const CGFloat h = std::min(b.size.height, fit.height > 0.0 ? std::ceil(fit.height) : b.size.height);
  const CGFloat x = _nvRtl ? (b.size.width - w) : 0.0;
  const CGFloat y = std::floor((b.size.height - h) * 0.5);
  _picker.frame = CGRectMake(x, y, w, h);
}

@end
#endif

@interface NvAppleTimePickerTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, assign) BOOL syncing;
@property (nonatomic, assign) int32_t controlledSeconds;
@property (nonatomic, assign) int32_t minSeconds;
@property (nonatomic, assign) int32_t maxSeconds;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleTimePickerAction:(id)sender;
#else
- (void)handleTimePickerAction:(UIDatePicker *)sender;
#endif
@end

@implementation NvAppleTimePickerTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _controlledSeconds = nv::time_picker::apple::kTimeNone;
    _minSeconds = nv::time_picker::apple::kTimeNone;
    _maxSeconds = nv::time_picker::apple::kTimeNone;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _syncing = NO;
}

- (void)_dispatchSeconds:(int32_t)secs {
  if (self.host == nil || self.nodeId == 0u || !self.interactive) return;
  const uint32_t word = nv::time_picker::apple::encode_time_payload(secs);
  [self.host dispatchTableEvent:NV_TIME_PICKER_EVENT_CHANGE
                       forTable:NV_TABLE_TIME_PICKER_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:&word
                   payloadCount:1u
                          bytes:nil];
}

#if TARGET_OS_OSX
- (void)handleTimePickerAction:(id)sender {
  __strong NvAppleTimePickerTarget *strongSelf = self;
  if (strongSelf.syncing) return;
  NSDatePicker *picker = [sender isKindOfClass:[NSDatePicker class]] ? (NSDatePicker *)sender : nil;
  if (picker == nil) return;
  const int32_t raw = nv::time_picker::apple::seconds_from_nsdate(picker.dateValue);
  const int32_t clamped = nv::time_picker::apple::clamp_time(raw, strongSelf.minSeconds, strongSelf.maxSeconds);
  if (strongSelf.interactive && clamped != nv::time_picker::apple::kTimeNone &&
      clamped != strongSelf.controlledSeconds) {
    [strongSelf _dispatchSeconds:clamped];
  }
  if (strongSelf.nodeId == 0u) return;
  // Controlled snapback: restore `controlledSeconds` if Rust rejected or clamped the edit.
  const int32_t expectedSecs = nv::time_picker::apple::display_seconds_for(
      strongSelf.controlledSeconds, strongSelf.minSeconds, strongSelf.maxSeconds);
  if (nv::time_picker::apple::seconds_from_nsdate(picker.dateValue) != expectedSecs) {
    strongSelf.syncing = YES;
    picker.dateValue = nv::time_picker::apple::display_nsdate_for(
        strongSelf.controlledSeconds, strongSelf.minSeconds, strongSelf.maxSeconds);
    strongSelf.syncing = NO;
  }
}
#else
- (void)handleTimePickerAction:(UIDatePicker *)sender {
  __strong NvAppleTimePickerTarget *strongSelf = self;
  if (strongSelf.syncing || sender == nil) return;
  const int32_t raw = nv::time_picker::apple::seconds_from_nsdate(sender.date);
  const int32_t clamped = nv::time_picker::apple::clamp_time(raw, strongSelf.minSeconds, strongSelf.maxSeconds);
  if (strongSelf.interactive && clamped != nv::time_picker::apple::kTimeNone &&
      clamped != strongSelf.controlledSeconds) {
    [strongSelf _dispatchSeconds:clamped];
  }
  if (strongSelf.nodeId == 0u) return;
  // Controlled snapback: restore `controlledSeconds` if Rust rejected or clamped the edit.
  const int32_t expectedSecs = nv::time_picker::apple::display_seconds_for(
      strongSelf.controlledSeconds, strongSelf.minSeconds, strongSelf.maxSeconds);
  if (nv::time_picker::apple::seconds_from_nsdate(sender.date) != expectedSecs) {
    strongSelf.syncing = YES;
    [sender setDate:nv::time_picker::apple::display_nsdate_for(
                        strongSelf.controlledSeconds, strongSelf.minSeconds, strongSelf.maxSeconds)
           animated:NO];
    strongSelf.syncing = NO;
  }
}
#endif

@end

namespace nv::time_picker::apple {

namespace {

void apply_time_picker_accessibility(NvPlatformView *view,
                                     const nv::apple::NodeSemantics *sem,
                                     const TimePickerProps &props,
                                     bool interactive,
                                     int32_t clamped_seconds) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Button;
  NSString *valStr = format_display_time_nsstring(clamped_seconds, props.use_24h, shows_seconds(props.step_seconds));
  if (valStr == nil && !props.placeholder.empty()) {
    valStr = nv::apple::nsstring_or_nil_from_utf8(props.placeholder);
  }

#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = interactive ? YES : NO;
  if (!hidden && !explicit_value) {
    view.accessibilityValue = valStr;
  }
#else
  view.accessibilityElementsHidden = hidden ? YES : NO;
  if (hidden) {
    view.isAccessibilityElement = NO;
    view.accessibilityLabel = nil;
    view.accessibilityHint = nil;
    view.accessibilityValue = nil;
    return;
  }
  // Compact `UIDatePicker` exposes its internal popover trigger to VoiceOver; only mark
  // composite `NvAppleContainerView`s as leaf accessibility elements.
  if (![view isKindOfClass:[UIDatePicker class]]) {
    if (!explicit_role && default_role) {
      view.isAccessibilityElement = YES;
      view.accessibilityTraits |= UIAccessibilityTraitButton;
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
  } else if (![view isKindOfClass:[UIDatePicker class]]) {
    view.accessibilityValue = valStr;
  }
#endif
}

class TimePickerViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_TIME_PICKER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &in, float &w, float &h) const noexcept override { return measure_leaf_impl(in, w, h); }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    const float policy_w = static_cast<float>(NV_TIME_PICKER_DEFAULT_WIDTH_PX);
    const float policy_h = static_cast<float>(NV_TIME_PICKER_DEFAULT_HEIGHT_PX);
    const uint32_t step = nv::host::leaf_row_bits(input, NV_TABLE_TIME_PICKER_STEP_SECONDS, kDefaultStepSeconds);
    const bool with_secs = shows_seconds(step);
    const bool use_24h = nv::host::leaf_row_bits(input, NV_TABLE_TIME_PICKER_USE_24H, 0u) != 0u;
    float w = policy_w;
    float h = policy_h;
#if TARGET_OS_OSX
    const size_t slot = (with_secs ? 2u : 0u) + (use_24h ? 1u : 0u);
    static std::array<std::atomic<float>, 4> s_w{};
    static std::array<std::atomic<float>, 4> s_h{};
    const float cw = s_w[slot].load(std::memory_order_relaxed);
    const float ch = s_h[slot].load(std::memory_order_relaxed);
    if (cw > 0.0f && ch > 0.0f) {
      w = cw;
      h = ch;
    } else if ([NSThread isMainThread]) {
      @autoreleasepool {
        NSDatePicker *probe = [[NSDatePicker alloc] initWithFrame:NSZeroRect];
        probe.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
        probe.datePickerElements =
            with_secs ? NSDatePickerElementFlagHourMinuteSecond : NSDatePickerElementFlagHourMinute;
        probe.calendar = utc_gregorian_calendar();
        probe.timeZone = probe.calendar.timeZone;
        probe.locale = locale_for_clock(use_24h);
        probe.dateValue = nsdate_from_seconds(45296);  // 12:34:56
        const CGSize sz = probe.fittingSize;
        const float min_w = static_cast<float>(NV_TIME_PICKER_MIN_WIDTH_PX);
        w = sz.width > 0.0 ? std::max(min_w, static_cast<float>(std::ceil(sz.width))) : policy_w;
        h = sz.height > 0.0 ? static_cast<float>(std::ceil(sz.height)) : policy_h;
      }
      s_w[slot].store(w, std::memory_order_relaxed);
      s_h[slot].store(h, std::memory_order_relaxed);
    }
#else
    (void)with_secs;
    const size_t slot = use_24h ? 1u : 0u;
    static std::array<std::atomic<float>, 2> s_last_w{};
    static std::array<std::atomic<float>, 2> s_last_h{};
    if ([NSThread isMainThread]) {
      @autoreleasepool {
        static NSString *s_cat = nil;
        static CGSize s_size[2] = {CGSizeZero, CGSizeZero};
        NSString *curCat = UIApplication.sharedApplication.preferredContentSizeCategory;
        if (curCat != s_cat && ![curCat isEqualToString:s_cat]) {
          s_size[0] = CGSizeZero;
          s_size[1] = CGSizeZero;
          s_last_w[0].store(0.0f, std::memory_order_relaxed);
          s_last_w[1].store(0.0f, std::memory_order_relaxed);
          s_last_h[0].store(0.0f, std::memory_order_relaxed);
          s_last_h[1].store(0.0f, std::memory_order_relaxed);
          s_cat = [curCat copy];
        }
        if (s_size[slot].width <= 0.0) {
          UIDatePicker *probe = [[UIDatePicker alloc] initWithFrame:CGRectZero];
          probe.datePickerMode = UIDatePickerModeTime;
          if (@available(iOS 14.0, *)) probe.preferredDatePickerStyle = UIDatePickerStyleCompact;
          probe.calendar = utc_gregorian_calendar();
          probe.timeZone = probe.calendar.timeZone;
          probe.locale = locale_for_clock(use_24h);
          probe.date = nsdate_from_seconds(45296);  // 12:34:56 (two-digit hour upper bound)
          const CGSize sz = ios_compact_picker_fit_size(probe);
          s_size[slot] = CGSizeMake(sz.width > 0.0 ? std::ceil(sz.width) : static_cast<CGFloat>(policy_w),
                                    sz.height > 0.0 ? std::ceil(sz.height) : static_cast<CGFloat>(policy_h));
          s_last_w[slot].store(static_cast<float>(s_size[slot].width), std::memory_order_relaxed);
          s_last_h[slot].store(static_cast<float>(s_size[slot].height), std::memory_order_relaxed);
        }
        w = static_cast<float>(s_size[slot].width);
        h = static_cast<float>(s_size[slot].height);
      }
    } else {
      const float lw = s_last_w[slot].load(std::memory_order_relaxed);
      const float lh = s_last_h[slot].load(std::memory_order_relaxed);
      if (lw > 0.0f && lh > 0.0f) {
        w = lw;
        h = lh;
      }
    }
#endif
    const float min_w = std::min(w, static_cast<float>(NV_TIME_PICKER_MIN_WIDTH_PX));
    return nv::host::leaf_measure_clamped_box(input, w, h, min_w, out_w, out_h);
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_TIME_PICKER_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleTimePickerTarget *target =
        [[NvAppleTimePickerTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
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

    NSCalendar *utcCal = utc_gregorian_calendar();
#if TARGET_OS_OSX
    NvMacTimePicker *picker = [[NvMacTimePicker alloc] initWithFrame:NSZeroRect];
    picker.nvNodeId = ctx.node_id;
    picker.nvFocusHost = ctx.host;
    picker.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
    picker.datePickerElements = NSDatePickerElementFlagHourMinute;
    picker.calendar = utcCal;
    picker.timeZone = utcCal.timeZone;
    picker.locale = locale_for_clock(false);
    picker.target = target;
    picker.action = @selector(handleTimePickerAction:);
    picker.wantsLayer = YES;
    return picker;
#else
    NvIosTimePickerContainer *wrap = [[NvIosTimePickerContainer alloc] initWithFrame:CGRectZero];
    wrap.tag = static_cast<NSInteger>(ctx.node_id);
    wrap.userInteractionEnabled = YES;
    NvIosTimePicker *picker = wrap.picker;
    picker.tag = static_cast<NSInteger>(ctx.node_id);
    picker.calendar = utcCal;
    picker.timeZone = utcCal.timeZone;
    picker.locale = locale_for_clock(false);
    [picker addTarget:target action:@selector(handleTimePickerAction:) forControlEvents:UIControlEventValueChanged];
    return wrap;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    TimePickerProps props{};
    props.value = row.i32(NV_TABLE_TIME_PICKER_VALUE);
    props.min = row.i32(NV_TABLE_TIME_PICKER_MIN);
    props.max = row.i32(NV_TABLE_TIME_PICKER_MAX);
    props.step_seconds = row.bits(NV_TABLE_TIME_PICKER_STEP_SECONDS);
    props.use_24h = row.boolean(NV_TABLE_TIME_PICKER_USE_24H);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = ctx.tables != nullptr
        ? nv::host::is_subtree_disabled(*ctx.scene, ctx.tables->interaction, ctx.node_index)
        : nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    const bool is_rtl = ctx.scene->layout_direction(ctx.node_index) == NV_LAYOUT_DIR_RTL;
    props.disabled = row.boolean(NV_TABLE_TIME_PICKER_DISABLED) || core_disabled || subtree_disabled;
    props.placeholder = row.str(NV_TABLE_TIME_PICKER_PLACEHOLDER, *ctx.scene);
    props.label = row.str(NV_TABLE_TIME_PICKER_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_TIME_PICKER_TINT)) props.tint = c->packed;

    const auto [lo, hi] = normalize_time_bounds(props.min, props.max);
    const int32_t clamped = clamp_time(props.value, lo, hi);
    const bool interactive = !props.disabled;

    NvAppleTimePickerTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target.controlledSeconds = clamped;
      target.minSeconds = lo;
      target.maxSeconds = hi;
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
      apply_time_picker_accessibility(container, sem, props, interactive, clamped);
      return;
    }

    const int32_t displayedSecs = display_seconds_for(clamped, lo, hi);
    NSDate *minNS = nsdate_from_seconds(lo);
    NSDate *maxNS = nsdate_from_seconds(hi);
    if (minNS != nil && maxNS != nil && [minNS compare:maxNS] == NSOrderedDescending) {
      std::swap(minNS, maxNS);
    }
    NSDate *valNS = display_nsdate_for(clamped, lo, hi);
    NSLocale *clockLocale = locale_for_clock(props.use_24h);

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacTimePicker class]]) {
      NvMacTimePicker *picker = (NvMacTimePicker *)view;
      picker.nvNodeId = ctx.node_id;
      picker.nvFocusHost = ctx.host;
      const NSDatePickerElementFlags elements = shows_seconds(props.step_seconds)
          ? NSDatePickerElementFlagHourMinuteSecond
          : NSDatePickerElementFlagHourMinute;
      const BOOL localeChanged = ![picker.locale.localeIdentifier isEqualToString:clockLocale.localeIdentifier];
      const BOOL minChanged = (picker.minDate == nil) != (minNS == nil) ||
                              (minNS != nil && seconds_from_nsdate(picker.minDate) != lo);
      const BOOL maxChanged = (picker.maxDate == nil) != (maxNS == nil) ||
                              (maxNS != nil && seconds_from_nsdate(picker.maxDate) != hi);
      const BOOL valChanged = seconds_from_nsdate(picker.dateValue) != displayedSecs;
      if (picker.datePickerElements != elements || localeChanged || minChanged || maxChanged || valChanged) {
        if (target != nil) target.syncing = YES;
        if (picker.datePickerElements != elements) picker.datePickerElements = elements;
        if (localeChanged) picker.locale = clockLocale;
        if (valChanged || minChanged || maxChanged) {
          picker.minDate = nil;
          picker.maxDate = nil;
          if (valChanged) picker.dateValue = valNS;
          picker.minDate = minNS;
          picker.maxDate = maxNS;
        }
        if (target != nil) target.syncing = NO;
      }
      picker.enabled = interactive ? YES : NO;
      picker.userInterfaceLayoutDirection = is_rtl ? NSUserInterfaceLayoutDirectionRightToLeft
                                                   : NSUserInterfaceLayoutDirectionLeftToRight;
      picker.textColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : NSColor.controlTextColor;
      picker.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_time_picker_accessibility(picker, sem, props, interactive, clamped);
    }
#else
    if ([view isKindOfClass:[NvIosTimePickerContainer class]]) {
      NvIosTimePickerContainer *wrap = (NvIosTimePickerContainer *)view;
      wrap.tag = static_cast<NSInteger>(ctx.node_id);
      const BOOL nextRtl = is_rtl ? YES : NO;
      const BOOL next24 = props.use_24h ? YES : NO;
      const BOOL needsLayout =
          (wrap.nvRtl != nextRtl) || (wrap.nvDisplayedSeconds != displayedSecs) || (wrap.nvUse24h != next24);
      wrap.nvRtl = nextRtl;
      wrap.nvDisplayedSeconds = displayedSecs;
      wrap.nvUse24h = next24;
      NvIosTimePicker *picker = wrap.picker;
      picker.tag = static_cast<NSInteger>(ctx.node_id);
      const NSInteger interval = ios_minute_interval(props.step_seconds);
      const BOOL localeChanged = ![picker.locale.localeIdentifier isEqualToString:clockLocale.localeIdentifier];
      const BOOL minChanged = (picker.minimumDate == nil) != (minNS == nil) ||
                              (minNS != nil && seconds_from_nsdate(picker.minimumDate) != lo);
      const BOOL maxChanged = (picker.maximumDate == nil) != (maxNS == nil) ||
                              (maxNS != nil && seconds_from_nsdate(picker.maximumDate) != hi);
      const BOOL valChanged = seconds_from_nsdate(picker.date) != displayedSecs;
      if (localeChanged || picker.minuteInterval != interval || minChanged || maxChanged || valChanged) {
        if (target != nil) target.syncing = YES;
        if (localeChanged) picker.locale = clockLocale;
        if (picker.minuteInterval != interval) picker.minuteInterval = interval;
        if (valChanged || minChanged || maxChanged) {
          picker.minimumDate = nil;
          picker.maximumDate = nil;
          if (valChanged) [picker setDate:valNS animated:NO];
          picker.minimumDate = minNS;
          picker.maximumDate = maxNS;
        }
        if (target != nil) target.syncing = NO;
      }
      picker.enabled = interactive ? YES : NO;
      picker.semanticContentAttribute = is_rtl ? UISemanticContentAttributeForceRightToLeft
                                               : UISemanticContentAttributeForceLeftToRight;
      picker.tintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      const BOOL hit = (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible)) ? YES : NO;
      wrap.userInteractionEnabled = hit;
      picker.userInteractionEnabled = hit;
      wrap.isAccessibilityElement = NO;
      wrap.accessibilityLabel = nil;
      wrap.accessibilityHint = nil;
      wrap.accessibilityValue = nil;
      wrap.accessibilityTraits = UIAccessibilityTraitNone;
      wrap.accessibilityContainerType = UIAccessibilityContainerTypeNone;
      wrap.accessibilityElementsHidden = (sem != nullptr && sem->hidden) ? YES : NO;
      wrap.accessibilityElements = (sem != nullptr && sem->hidden) ? @[] : @[picker];
      apply_time_picker_accessibility(picker, sem, props, interactive, clamped);
      if (needsLayout) [wrap setNeedsLayout];
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleTimePickerTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacTimePicker class]]) {
        NvMacTimePicker *picker = (NvMacTimePicker *)view;
        picker.target = nil;
        picker.action = nullptr;
        picker.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#else
      if ([view isKindOfClass:[NvIosTimePickerContainer class]]) {
        [((NvIosTimePickerContainer *)view).picker removeTarget:target action:nil forControlEvents:UIControlEventAllEvents];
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
    if ([view isKindOfClass:[NvIosTimePickerContainer class]]) view = ((NvIosTimePickerContainer *)view).picker;
#endif
    return nv::apple::focus_platform_view(view);
  }
  bool blur_view(NvPlatformView *_Nonnull view) override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosTimePickerContainer class]]) view = ((NvIosTimePickerContainer *)view).picker;
#endif
    return nv::apple::blur_platform_view(view);
  }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosTimePickerContainer class]]) view = ((NvIosTimePickerContainer *)view).picker;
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
  std::unordered_map<uint32_t, NvAppleTimePickerTarget *> targets_;
};
}  // namespace
std::shared_ptr<nv::apple::NativeViewComponent> make_time_picker_view_component() { return std::make_shared<TimePickerViewComponent>(); }
bool measure_time_picker_leaf(const NvLeafMeasureInput &in, float &w, float &h) noexcept { return TimePickerViewComponent::measure_leaf_impl(in, w, h); }
}  // namespace nv::time_picker::apple
#else
namespace nv::time_picker::apple {
std::shared_ptr<nv::apple::NativeViewComponent> make_time_picker_view_component() { return nullptr; }
bool measure_time_picker_leaf(const NvLeafMeasureInput &, float &, float &) noexcept { return false; }
}  // namespace nv::time_picker::apple
#endif
