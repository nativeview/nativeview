#import <nv/date_picker/apple/plugin.h>

#if TARGET_OS_OSX || TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/date_picker/nv_date_picker_policy.generated.h>
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>

namespace nv::date_picker::apple {

namespace {

NSCalendar *utc_gregorian_calendar() {
  static NSCalendar *cal = nil;
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  });
  return cal;
}

NSDate *_Nullable nsdate_from_packed(int32_t packed, NSInteger hour, NSInteger minute, NSInteger second) {
  const auto civil = nv::date_picker::unpack_date(packed);
  if (!civil) return nil;
  NSCalendar *cal = utc_gregorian_calendar();
  NSDateComponents *dc = [[NSDateComponents alloc] init];
  dc.calendar = cal;
  dc.timeZone = cal.timeZone;
  dc.era = 1;
  dc.year = civil->year;
  dc.month = civil->month;
  dc.day = civil->day;
  dc.hour = hour;
  dc.minute = minute;
  dc.second = second;
  return [cal dateFromComponents:dc];
}

int32_t packed_from_nsdate(NSDate *_Nullable date) noexcept {
  if (date == nil) return nv::date_picker::kDateNone;
  NSCalendar *cal = utc_gregorian_calendar();
  NSDateComponents *dc =
      [cal components:(NSCalendarUnitEra | NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay)
             fromDate:date];
  if (dc.era != 1 || dc.month < 1 || dc.month > 12 || dc.day < 1 || dc.day > 31) {
    return nv::date_picker::kDateNone;
  }
  return nv::date_picker::pack_date(
             static_cast<int32_t>(dc.year), static_cast<uint8_t>(dc.month), static_cast<uint8_t>(dc.day))
      .value_or(nv::date_picker::kDateNone);
}

NSDate *display_nsdate_for(int32_t packed, int32_t lo, int32_t hi) {
  int32_t target = nv::date_picker::clamp_date(packed, lo, hi);
  if (target == nv::date_picker::kDateNone) {
    const int32_t today = packed_from_nsdate([NSDate date]);
    target = nv::date_picker::clamp_date(today != nv::date_picker::kDateNone ? today : 20000101, lo, hi);
  }
  NSDate *d = nsdate_from_packed(target, 12, 0, 0);
  return d != nil ? d : [NSDate dateWithTimeIntervalSinceReferenceDate:0];
}

NSString *_Nullable format_iso_nsstring(int32_t packed) {
  char buf[10]{};
  if (!nv::date_picker::format_iso_date(packed, buf)) return nil;
  return [[NSString alloc] initWithBytes:buf length:sizeof(buf) encoding:NSUTF8StringEncoding];
}

}  // namespace

}  // namespace nv::date_picker::apple

#if TARGET_OS_OSX
/// Native `NSDatePicker` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacDatePicker : NSDatePicker
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacDatePicker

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
/// Wrapper `UIView` anchoring a compact `UIDatePicker` to its intrinsic pill size at the leading
/// edge so stretched flex containers never create a wide dead-space accessibility hit box.
@interface NvIosDatePickerContainer : UIView
@property (nonatomic, strong, readonly) UIDatePicker *picker;
@property (nonatomic, assign) BOOL nvRtl;
@property (nonatomic, assign) int32_t nvDisplayedDate;
@end

@implementation NvIosDatePickerContainer

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _picker = [[UIDatePicker alloc] initWithFrame:CGRectZero];
    _picker.datePickerMode = UIDatePickerModeDate;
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
  const CGSize fit = [_picker sizeThatFits:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
  const CGFloat w = std::min(b.size.width, fit.width > 0.0 ? std::ceil(fit.width) : b.size.width);
  const CGFloat h = std::min(b.size.height, fit.height > 0.0 ? std::ceil(fit.height) : b.size.height);
  const CGFloat x = _nvRtl ? (b.size.width - w) : 0.0;
  const CGFloat y = std::floor((b.size.height - h) * 0.5);
  _picker.frame = CGRectMake(x, y, w, h);
}

@end
#endif

@interface NvAppleDatePickerTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, assign) BOOL syncing;
@property (nonatomic, assign) int32_t controlledDate;
@property (nonatomic, assign) int32_t minDatePacked;
@property (nonatomic, assign) int32_t maxDatePacked;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleDatePickerAction:(id)sender;
#else
- (void)handleDatePickerAction:(UIDatePicker *)sender;
#endif
@end

@implementation NvAppleDatePickerTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _controlledDate = 0;
    _minDatePacked = 0;
    _maxDatePacked = 0;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _syncing = NO;
}

- (void)_dispatchPackedDate:(int32_t)packed {
  if (self.host == nil || self.nodeId == 0u || !self.interactive) return;
  const uint32_t word = packed > 0 ? static_cast<uint32_t>(packed) : 0u;
  [self.host dispatchTableEvent:NV_DATE_PICKER_EVENT_CHANGE
                       forTable:NV_TABLE_DATE_PICKER_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:&word
                   payloadCount:1u
                          bytes:nil];
}

#if TARGET_OS_OSX
- (void)handleDatePickerAction:(id)sender {
  if (self.syncing) return;
  NSDatePicker *picker = [sender isKindOfClass:[NSDatePicker class]] ? (NSDatePicker *)sender : nil;
  if (picker == nil) return;
  const int32_t raw = nv::date_picker::apple::packed_from_nsdate(picker.dateValue);
  const int32_t clamped = nv::date_picker::clamp_date(raw, self.minDatePacked, self.maxDatePacked);
  if (self.interactive && clamped != nv::date_picker::kDateNone) {
    [self _dispatchPackedDate:clamped];
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledDate` if Rust rejected or clamped the update.
  NSDate *expected = nv::date_picker::apple::display_nsdate_for(
      self.controlledDate, self.minDatePacked, self.maxDatePacked);
  if (nv::date_picker::apple::packed_from_nsdate(picker.dateValue) !=
      nv::date_picker::apple::packed_from_nsdate(expected)) {
    self.syncing = YES;
    picker.dateValue = expected;
    self.syncing = NO;
  }
}
#else
- (void)handleDatePickerAction:(UIDatePicker *)sender {
  if (self.syncing || sender == nil) return;
  const int32_t raw = nv::date_picker::apple::packed_from_nsdate(sender.date);
  const int32_t clamped = nv::date_picker::clamp_date(raw, self.minDatePacked, self.maxDatePacked);
  if (self.interactive && clamped != nv::date_picker::kDateNone) {
    [self _dispatchPackedDate:clamped];
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledDate` if Rust rejected or clamped the update.
  NSDate *expected = nv::date_picker::apple::display_nsdate_for(
      self.controlledDate, self.minDatePacked, self.maxDatePacked);
  if (nv::date_picker::apple::packed_from_nsdate(sender.date) !=
      nv::date_picker::apple::packed_from_nsdate(expected)) {
    self.syncing = YES;
    [sender setDate:expected animated:NO];
    self.syncing = NO;
  }
}
#endif

@end

namespace nv::date_picker::apple {

namespace {

void apply_date_picker_accessibility(NvPlatformView *view,
                                     const nv::apple::NodeSemantics *sem,
                                     const DatePickerProps &props,
                                     bool interactive,
                                     int32_t clamped_value) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Button;
  NSString *valStr = format_iso_nsstring(clamped_value);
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
  // Compact `UIDatePicker` is a composite `UIControl` whose internal button opens the calendar
  // popover; marking the outer `UIDatePicker` as an accessibility leaf hides that trigger from
  // VoiceOver and XCTest. Only apply leaf a11y onto composite `NvAppleContainerView`s.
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
  view.accessibilityHint = (sem != nullptr && !sem->hint.empty()) ? nv::apple::nsstring_or_nil_from_utf8(sem->hint) : nil;
  if (explicit_value) {
    view.accessibilityValue = nv::apple::nsstring_or_nil_from_utf8(sem->value) ?: @"";
  } else if (![view isKindOfClass:[UIDatePicker class]]) {
    view.accessibilityValue = valStr;
  }
#endif
}

class DatePickerViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_DATE_PICKER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    float w = static_cast<float>(NV_DATE_PICKER_DEFAULT_WIDTH_PX);
    float h = static_cast<float>(NV_DATE_PICKER_DEFAULT_HEIGHT_PX);
#if !TARGET_OS_OSX
    static std::atomic<float> s_last_w{0.0f};
    static std::atomic<float> s_last_h{0.0f};
    if ([NSThread isMainThread]) {
      static NSString *s_cat = nil;
      static NSString *s_locale = nil;
      static CGSize s_size = CGSizeZero;
      NSString *curCat = UIApplication.sharedApplication.preferredContentSizeCategory;
      NSString *curLoc = NSLocale.currentLocale.localeIdentifier;
      if (s_size.width <= 0.0 ||
          (curCat != s_cat && ![curCat isEqualToString:s_cat]) ||
          (curLoc != s_locale && ![curLoc isEqualToString:s_locale])) {
        UIDatePicker *probe = [[UIDatePicker alloc] initWithFrame:CGRectZero];
        probe.datePickerMode = UIDatePickerModeDate;
        if (@available(iOS 14.0, *)) probe.preferredDatePickerStyle = UIDatePickerStyleCompact;
        const CGSize sz = [probe sizeThatFits:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
        s_size = CGSizeMake(std::max(static_cast<CGFloat>(NV_DATE_PICKER_DEFAULT_WIDTH_PX), std::ceil(sz.width)),
                            std::max(static_cast<CGFloat>(NV_DATE_PICKER_DEFAULT_HEIGHT_PX), std::ceil(sz.height)));
        s_cat = [curCat copy];
        s_locale = [curLoc copy];
        s_last_w.store(static_cast<float>(s_size.width), std::memory_order_relaxed);
        s_last_h.store(static_cast<float>(s_size.height), std::memory_order_relaxed);
      }
      w = static_cast<float>(s_size.width);
      h = static_cast<float>(s_size.height);
    } else {
      const float lw = s_last_w.load(std::memory_order_relaxed);
      const float lh = s_last_h.load(std::memory_order_relaxed);
      if (lw > 0.0f && lh > 0.0f) { w = lw; h = lh; }
    }
#endif
    return nv::host::leaf_measure_clamped_box(input, w, h, static_cast<float>(NV_DATE_PICKER_MIN_WIDTH_PX), out_w, out_h);
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_DATE_PICKER_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleDatePickerTarget *target = [[NvAppleDatePickerTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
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
    NvMacDatePicker *picker = [[NvMacDatePicker alloc] initWithFrame:NSZeroRect];
    picker.nvNodeId = ctx.node_id;
    picker.nvFocusHost = ctx.host;
    picker.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
    picker.datePickerElements = NSDatePickerElementFlagYearMonthDay;
    picker.calendar = utcCal;
    picker.timeZone = utcCal.timeZone;
    picker.target = target;
    picker.action = @selector(handleDatePickerAction:);
    picker.wantsLayer = YES;
    return picker;
#else
    NvIosDatePickerContainer *wrap = [[NvIosDatePickerContainer alloc] initWithFrame:CGRectZero];
    wrap.tag = static_cast<NSInteger>(ctx.node_id);
    wrap.userInteractionEnabled = YES;
    UIDatePicker *picker = wrap.picker;
    picker.tag = static_cast<NSInteger>(ctx.node_id);
    picker.calendar = utcCal;
    picker.timeZone = utcCal.timeZone;
    [picker addTarget:target action:@selector(handleDatePickerAction:) forControlEvents:UIControlEventValueChanged];
    return wrap;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    DatePickerProps props{};
    props.value = row.i32(NV_TABLE_DATE_PICKER_VALUE);
    props.min = row.i32(NV_TABLE_DATE_PICKER_MIN);
    props.max = row.i32(NV_TABLE_DATE_PICKER_MAX);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = ctx.tables != nullptr
        ? nv::host::is_subtree_disabled(*ctx.scene, ctx.tables->interaction, ctx.node_index)
        : nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    const bool is_rtl = ctx.scene->layout_direction(ctx.node_index) == NV_LAYOUT_DIR_RTL;
    props.disabled = row.boolean(NV_TABLE_DATE_PICKER_DISABLED) || core_disabled || subtree_disabled;
    props.placeholder = row.str(NV_TABLE_DATE_PICKER_PLACEHOLDER, *ctx.scene);
    props.label = row.str(NV_TABLE_DATE_PICKER_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_DATE_PICKER_TINT)) props.tint = c->packed;

    const auto [lo, hi] = nv::date_picker::normalize_date_bounds(props.min, props.max);
    const int32_t clamped = nv::date_picker::clamp_date(props.value, lo, hi);
    const bool interactive = !props.disabled;

    NvAppleDatePickerTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target.controlledDate = clamped;
      target.minDatePacked = lo;
      target.maxDatePacked = hi;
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
      apply_date_picker_accessibility(container, sem, props, interactive, clamped);
      return;
    }

    NSDate *minNS = nsdate_from_packed(lo, 0, 0, 0);
    NSDate *maxNS = nsdate_from_packed(hi, 23, 59, 59);
    if (minNS != nil && maxNS != nil && [minNS compare:maxNS] == NSOrderedDescending) {
      std::swap(minNS, maxNS);
    }
    NSDate *valNS = display_nsdate_for(clamped, lo, hi);

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacDatePicker class]]) {
      NvMacDatePicker *picker = (NvMacDatePicker *)view;
      picker.nvNodeId = ctx.node_id;
      picker.nvFocusHost = ctx.host;
      if (target != nil) target.syncing = YES;
      picker.minDate = nil;
      picker.maxDate = nil;
      picker.dateValue = valNS;
      picker.minDate = minNS;
      picker.maxDate = maxNS;
      if (target != nil) target.syncing = NO;
      picker.enabled = interactive ? YES : NO;
      picker.userInterfaceLayoutDirection = is_rtl ? NSUserInterfaceLayoutDirectionRightToLeft
                                                   : NSUserInterfaceLayoutDirectionLeftToRight;
      picker.textColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : NSColor.controlTextColor;
      picker.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_date_picker_accessibility(picker, sem, props, interactive, clamped);
    }
#else
    if ([view isKindOfClass:[NvIosDatePickerContainer class]]) {
      NvIosDatePickerContainer *wrap = (NvIosDatePickerContainer *)view;
      wrap.tag = static_cast<NSInteger>(ctx.node_id);
      const BOOL nextRtl = is_rtl ? YES : NO;
      const int32_t displayedPacked = packed_from_nsdate(valNS);
      const BOOL needsLayout = (wrap.nvRtl != nextRtl) || (wrap.nvDisplayedDate != displayedPacked);
      wrap.nvRtl = nextRtl;
      wrap.nvDisplayedDate = displayedPacked;
      UIDatePicker *picker = wrap.picker;
      picker.tag = static_cast<NSInteger>(ctx.node_id);
      if (target != nil) target.syncing = YES;
      picker.minimumDate = nil;
      picker.maximumDate = nil;
      [picker setDate:valNS animated:NO];
      picker.minimumDate = minNS;
      picker.maximumDate = maxNS;
      if (target != nil) target.syncing = NO;
      picker.enabled = interactive ? YES : NO;
      picker.semanticContentAttribute = is_rtl ? UISemanticContentAttributeForceRightToLeft
                                               : UISemanticContentAttributeForceLeftToRight;
      picker.tintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      const BOOL hit =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      wrap.userInteractionEnabled = hit;
      picker.userInteractionEnabled = hit;
      // Keep the wrapper transparent to accessibility and clear stale attributes written onto it.
      wrap.isAccessibilityElement = NO;
      wrap.accessibilityLabel = nil;
      wrap.accessibilityHint = nil;
      wrap.accessibilityValue = nil;
      wrap.accessibilityTraits = UIAccessibilityTraitNone;
      wrap.accessibilityContainerType = UIAccessibilityContainerTypeNone;
      wrap.accessibilityElementsHidden = (sem != nullptr && sem->hidden) ? YES : NO;
      wrap.accessibilityElements = (sem != nullptr && sem->hidden) ? @[] : @[picker];
      apply_date_picker_accessibility(picker, sem, props, interactive, clamped);
      if (needsLayout) [wrap setNeedsLayout];
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleDatePickerTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacDatePicker class]]) {
        NvMacDatePicker *picker = (NvMacDatePicker *)view;
        picker.target = nil;
        picker.action = nullptr;
        picker.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#else
      if ([view isKindOfClass:[NvIosDatePickerContainer class]]) {
        [((NvIosDatePickerContainer *)view).picker removeTarget:target action:nil forControlEvents:UIControlEventAllEvents];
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
    if ([view isKindOfClass:[NvIosDatePickerContainer class]]) view = ((NvIosDatePickerContainer *)view).picker;
#endif
    return nv::apple::focus_platform_view(view);
  }
  bool blur_view(NvPlatformView *_Nonnull view) override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosDatePickerContainer class]]) view = ((NvIosDatePickerContainer *)view).picker;
#endif
    return nv::apple::blur_platform_view(view);
  }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosDatePickerContainer class]]) view = ((NvIosDatePickerContainer *)view).picker;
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
  std::unordered_map<uint32_t, NvAppleDatePickerTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_date_picker_view_component() {
  return std::make_shared<DatePickerViewComponent>();
}
bool measure_date_picker_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return DatePickerViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::date_picker::apple
#else
namespace nv::date_picker::apple {
std::shared_ptr<nv::apple::NativeViewComponent> make_date_picker_view_component() { return nullptr; }
bool measure_date_picker_leaf(const NvLeafMeasureInput &, float &, float &) noexcept { return false; }
}  // namespace nv::date_picker::apple
#endif
