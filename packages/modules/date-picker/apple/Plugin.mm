#import <nv/date_picker/apple/plugin.h>

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/paint_helpers.hpp>

#include <cstdint>
#include <cstdio>
#include <memory>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace nv::date_picker::apple {

namespace {

constexpr int32_t kDateNone = 0;
constexpr int32_t kMinYear = 1;
constexpr int32_t kMaxYear = 9999;

constexpr bool is_leap_year(int32_t y) noexcept {
  return (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0);
}

constexpr int32_t days_in_month(int32_t y, int32_t m) noexcept {
  switch (m) {
    case 1: case 3: case 5: case 7: case 8: case 10: case 12: return 31;
    case 4: case 6: case 9: case 11: return 30;
    case 2: return is_leap_year(y) ? 29 : 28;
    default: return 0;
  }
}

constexpr int32_t pack_civil_date(int32_t y, int32_t m, int32_t d) noexcept {
  if (y < kMinYear || y > kMaxYear || m < 1 || m > 12) return kDateNone;
  const int32_t dim = days_in_month(y, m);
  if (d < 1 || d > dim) return kDateNone;
  return y * 10000 + m * 100 + d;
}

constexpr bool unpack_civil_date(int32_t packed, int32_t &y, int32_t &m, int32_t &d) noexcept {
  if (packed <= 0) return false;
  const int32_t cy = packed / 10000;
  const int32_t cm = (packed / 100) % 100;
  const int32_t cd = packed % 100;
  if (pack_civil_date(cy, cm, cd) != packed) return false;
  y = cy;
  m = cm;
  d = cd;
  return true;
}

constexpr std::pair<int32_t, int32_t> normalize_bounds(int32_t min_val, int32_t max_val) noexcept {
  int32_t y = 0, m = 0, d = 0;
  const int32_t lo = unpack_civil_date(min_val, y, m, d) ? min_val : kDateNone;
  const int32_t hi = unpack_civil_date(max_val, y, m, d) ? max_val : kDateNone;
  if (lo != kDateNone && hi != kDateNone && lo > hi) return {hi, lo};
  return {lo, hi};
}

constexpr int32_t clamp_civil_date(int32_t val, int32_t min_val, int32_t max_val) noexcept {
  int32_t y = 0, m = 0, d = 0;
  if (!unpack_civil_date(val, y, m, d)) return kDateNone;
  const auto [lo, hi] = normalize_bounds(min_val, max_val);
  int32_t out = val;
  if (lo != kDateNone && out < lo) out = lo;
  if (hi != kDateNone && out > hi) out = hi;
  return out;
}

NSCalendar *utc_gregorian_calendar() {
  NSCalendar *cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
  cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  return cal;
}

NSDate *_Nullable nsdate_from_packed(int32_t packed, NSInteger hour, NSInteger minute, NSInteger second) {
  int32_t y = 0, m = 0, d = 0;
  if (!unpack_civil_date(packed, y, m, d)) return nil;
  NSCalendar *cal = utc_gregorian_calendar();
  NSDateComponents *dc = [[NSDateComponents alloc] init];
  dc.calendar = cal;
  dc.timeZone = cal.timeZone;
  dc.year = y;
  dc.month = m;
  dc.day = d;
  dc.hour = hour;
  dc.minute = minute;
  dc.second = second;
  return [cal dateFromComponents:dc];
}

int32_t packed_from_nsdate(NSDate *_Nullable date) noexcept {
  if (date == nil) return kDateNone;
  NSCalendar *cal = utc_gregorian_calendar();
  NSDateComponents *dc = [cal components:(NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay) fromDate:date];
  return pack_civil_date(static_cast<int32_t>(dc.year), static_cast<int32_t>(dc.month), static_cast<int32_t>(dc.day));
}

NSDate *display_nsdate_for(int32_t packed, int32_t lo, int32_t hi) {
  int32_t target = clamp_civil_date(packed, lo, hi);
  if (target == kDateNone) {
    const int32_t today = packed_from_nsdate([NSDate date]);
    target = clamp_civil_date(today != kDateNone ? today : 20000101, lo, hi);
  }
  NSDate *d = nsdate_from_packed(target, 12, 0, 0);
  return d != nil ? d : [NSDate dateWithTimeIntervalSinceReferenceDate:0];
}

NSString *_Nullable format_iso_nsstring(int32_t packed) {
  int32_t y = 0, m = 0, d = 0;
  if (!unpack_civil_date(packed, y, m, d)) return nil;
  char buf[16]{};
  std::snprintf(buf, sizeof(buf), "%04d-%02d-%02d", y, m, d);
  return [NSString stringWithUTF8String:buf];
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
  const int32_t clamped = nv::date_picker::apple::clamp_civil_date(raw, self.minDatePacked, self.maxDatePacked);
  if (self.interactive && clamped != nv::date_picker::apple::kDateNone) {
    [self _dispatchPackedDate:clamped];
  }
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
  const int32_t clamped = nv::date_picker::apple::clamp_civil_date(raw, self.minDatePacked, self.maxDatePacked);
  if (self.interactive && clamped != nv::date_picker::apple::kDateNone) {
    [self _dispatchPackedDate:clamped];
  }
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
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitButton;
  }
  if (!hidden) {
    UIAccessibilityTraits traits = view.accessibilityTraits;
    if (!interactive) traits |= UIAccessibilityTraitNotEnabled;
    else traits &= ~UIAccessibilityTraitNotEnabled;
    view.accessibilityTraits = traits;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  if (!hidden && !explicit_value) {
    view.accessibilityValue = valStr;
  }
#endif
}

class DatePickerViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_DATE_PICKER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }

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
    UIDatePicker *picker = [[UIDatePicker alloc] initWithFrame:CGRectZero];
    picker.tag = static_cast<NSInteger>(ctx.node_id);
    picker.datePickerMode = UIDatePickerModeDate;
    if (@available(iOS 14.0, *)) {
      picker.preferredDatePickerStyle = UIDatePickerStyleCompact;
    }
    picker.calendar = utcCal;
    picker.timeZone = utcCal.timeZone;
    [picker addTarget:target action:@selector(handleDatePickerAction:) forControlEvents:UIControlEventValueChanged];
    return picker;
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
    const bool subtree_disabled = nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    props.disabled = row.boolean(NV_TABLE_DATE_PICKER_DISABLED) || core_disabled || subtree_disabled;
    props.placeholder = row.str(NV_TABLE_DATE_PICKER_PLACEHOLDER, *ctx.scene);
    props.label = row.str(NV_TABLE_DATE_PICKER_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_DATE_PICKER_TINT)) props.tint = c->packed;

    const auto [lo, hi] = normalize_bounds(props.min, props.max);
    const int32_t clamped = clamp_civil_date(props.value, lo, hi);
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
      picker.textColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : NSColor.controlTextColor;
      picker.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_date_picker_accessibility(picker, sem, props, interactive, clamped);
    }
#else
    if ([view isKindOfClass:[UIDatePicker class]]) {
      UIDatePicker *picker = (UIDatePicker *)view;
      picker.tag = static_cast<NSInteger>(ctx.node_id);
      if (target != nil) target.syncing = YES;
      picker.minimumDate = nil;
      picker.maximumDate = nil;
      [picker setDate:valNS animated:NO];
      picker.minimumDate = minNS;
      picker.maximumDate = maxNS;
      if (target != nil) target.syncing = NO;
      picker.enabled = interactive ? YES : NO;
      picker.tintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      const BOOL hit =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      picker.userInteractionEnabled = hit;
      apply_date_picker_accessibility(picker, sem, props, interactive, clamped);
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
      if ([view isKindOfClass:[UIDatePicker class]]) {
        [(UIDatePicker *)view removeTarget:target action:nil forControlEvents:UIControlEventAllEvents];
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
  std::unordered_map<uint32_t, NvAppleDatePickerTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_date_picker_view_component() {
  return std::make_shared<DatePickerViewComponent>();
}

}  // namespace nv::date_picker::apple
