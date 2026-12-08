// Standalone Apple (`nv::time_picker_apple`) plugin verification:
// - Real `NSDatePicker` mounted for standalone `nv.time_picker` syncing UTC reference-date
//   `value`/`min`/`max` (seconds since midnight `0..=86_399`, `-1 = TIME_NONE`), `step_seconds`
//   (`.hourMinute` vs `.hourMinuteSecond`), `use_24h` (`en_GB` vs `en_US`), `tint`, `disabled`
//   (table + `Interaction.disabled` + ancestor subtree `Interaction.disabled`), `focusable == false`,
//   `NvNativePointerView` (`nvOwnsNativePointer`), RTL layout direction, and accessibility.
// - Timezone-free conversion verified under `America/Los_Angeles` and `Pacific/Kiritimati`.
// - `measure_leaf` returns non-zero box and returns `false` when `NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN` is set.
// - User action clamps to `[min, max]` and dispatches `NV_TIME_PICKER_EVENT_CHANGE` on
//   `NV_TABLE_TIME_PICKER_KEY` with seconds payload in `payload[0]`.
// - Rejected controlled edit snaps back with zero recursion; synchronous removal inside dispatch
//   invalidates cleanly with zero UAF; dynamic visual-children swaps toggle container <-> picker.

#import <nv/macos_shell/testing/harness.hpp>
#import <nv/time_picker/apple/plugin.h>

#include <nv/time_picker/nv_time_picker_tables.generated.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <vector>

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kTimePickerSlot = 29u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

int32_t utc_seconds(NSDate *d) {
  if (d == nil) return -1;
  NSCalendar *cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
  cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  NSDateComponents *dc =
      [cal components:(NSCalendarUnitHour | NSCalendarUnitMinute | NSCalendarUnitSecond) fromDate:d];
  return static_cast<int32_t>(dc.hour) * 3600 + static_cast<int32_t>(dc.minute) * 60 +
         static_cast<int32_t>(dc.second);
}

NSDate *make_utc_time(int32_t h, int32_t m, int32_t s) {
  NSCalendar *cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
  cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  NSDateComponents *dc = [[NSDateComponents alloc] init];
  dc.calendar = cal;
  dc.timeZone = cal.timeZone;
  dc.era = 1;
  dc.year = 2000;
  dc.month = 1;
  dc.day = 1;
  dc.hour = h;
  dc.minute = m;
  dc.second = s;
  return [cal dateFromComponents:dc];
}

void declare_tables_with_time_picker(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_TIME_PICKER_KEY},
      Key64{NV_TABLE_TIME_PICKER_SCHEMA_HASH},
      kTimePickerSlot,
      NV_TABLE_TIME_PICKER_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_TIME_PICKER_FLAGS),
      NV_TABLE_TIME_PICKER_DEFAULTS,
      NV_TABLE_TIME_PICKER_WORD_EFFECTS,
      NV_TABLE_TIME_PICKER_STR_WORDS,
      NV_TABLE_TIME_PICKER_RESOURCE_WORDS,
      NV_TABLE_TIME_PICKER_NAME,
      static_cast<uint8_t>(NV_TABLE_TIME_PICKER_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_time_picker_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::time_picker::apple::make_time_picker_view_component()];
  return v;
}

void test_measure_leaf_and_props() {
  auto comp = nv::time_picker::apple::make_time_picker_view_component();
  EXPECT(comp->has_leaf_measurer());
  NvLeafMeasureInput in{};
  in.known_width = NAN;
  in.known_height = NAN;
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  float w = 0.0f, h = 0.0f;
  EXPECT(comp->measure_leaf(in, w, h));
  EXPECT(w >= 100.0f && h >= 20.0f && h < 36.0f);
  EXPECT((NV_TABLE_TIME_PICKER_WORD_EFFECTS[NV_TABLE_TIME_PICKER_STEP_SECONDS.word] & 0x02u) != 0u);
  EXPECT((NV_TABLE_TIME_PICKER_WORD_EFFECTS[NV_TABLE_TIME_PICKER_USE_24H.word] & 0x02u) != 0u);

  // `step_seconds = 1` (`shows_seconds`) expands width for the seconds field while keeping native height.
  std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> secRow{};
  std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), secRow.begin());
  (void)set_field(secRow, NV_TABLE_TIME_PICKER_STEP_SECONDS, 1u);
  NvLeafMeasureInput secIn = in;
  secIn.row_words = secRow.data();
  secIn.row_word_count = static_cast<uint32_t>(secRow.size());
  float wSec = 0.0f, hSec = 0.0f;
  EXPECT(comp->measure_leaf(secIn, wSec, hSec));
  EXPECT(wSec > w && hSec >= 20.0f && hSec < 36.0f);

  // Constraint modes: `NV_AVAIL_SPACE_MIN_CONTENT` uses min width; `NV_AVAIL_SPACE_DEFINITE` clamps width.
  NvLeafMeasureInput minIn = secIn;
  minIn.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  float wMin = 0.0f, hMin = 0.0f;
  EXPECT(comp->measure_leaf(minIn, wMin, hMin));
  EXPECT(std::fabs(wMin - 100.0f) < 0.5f && hMin >= 20.0f && hMin < 36.0f);

  NvLeafMeasureInput defTight = secIn;
  defTight.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  defTight.avail_width = 72.0f;
  float wDefTight = 0.0f, hDefTight = 0.0f;
  EXPECT(comp->measure_leaf(defTight, wDefTight, hDefTight));
  EXPECT(std::fabs(wDefTight - 72.0f) < 0.5f && hDefTight >= 20.0f && hDefTight < 36.0f);

  NvLeafMeasureInput defWide = secIn;
  defWide.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  defWide.avail_width = 300.0f;
  float wDefWide = 0.0f, hDefWide = 0.0f;
  EXPECT(comp->measure_leaf(defWide, wDefWide, hDefWide));
  EXPECT(std::fabs(wDefWide - wSec) < 0.5f && std::fabs(hDefWide - hSec) < 0.5f);

  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  EXPECT(!comp->measure_leaf(in, w, h));

  NSTimeZone *savedTz = [NSTimeZone defaultTimeZone];
  NSTimeZone *laTz = [NSTimeZone timeZoneWithName:@"America/Los_Angeles"];
  if (laTz != nil) [NSTimeZone setDefaultTimeZone:laTz];

  Nv02FrameBuilder b(1u);
  declare_tables_with_time_picker(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u, 9u});

  // Node 2: 14:30:45, 24h, step_seconds=15 (shows seconds), bounds [09:00, 17:00], tint, opacity=0.75, focusable=false.
  {
    std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_TIME_PICKER_VALUE, 52245u) |
                       set_field(row, NV_TABLE_TIME_PICKER_MIN, 32400u) |
                       set_field(row, NV_TABLE_TIME_PICKER_MAX, 61200u) |
                       set_field(row, NV_TABLE_TIME_PICKER_STEP_SECONDS, 15u) |
                       set_field(row, NV_TABLE_TIME_PICKER_USE_24H, 1u) |
                       set_field(row, NV_TABLE_TIME_PICKER_TINT, 0xFFEB6325u);
    b.patch(kTimePickerSlot, 2u, m, row);
    b.set_string(kTimePickerSlot, 2u, NV_TABLE_TIME_PICKER_LABEL.word, "Standup time");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: inverted bounds [17:00, 09:00] -> swapped, disabled=true, TIME_NONE, placeholder.
  {
    std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_TIME_PICKER_MIN, 61200u) |
                       set_field(row, NV_TABLE_TIME_PICKER_MAX, 32400u) |
                       set_field(row, NV_TABLE_TIME_PICKER_DISABLED, 1u);
    b.patch(kTimePickerSlot, 3u, m, row);
    b.set_string(kTimePickerSlot, 3u, NV_TABLE_TIME_PICKER_PLACEHOLDER.word, "Pick time");
  }

  // Node 4 (disabled ancestor) -> Node 5 (child time picker).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
    b.patch(kTimePickerSlot, 5u, set_field(row, NV_TABLE_TIME_PICKER_VALUE, 36000u), row);
    b.set_children(4u, {5u});
  }

  // Node 6: 12h default, unbounded, RTL, 00:00 (midnight).
  {
    std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
    b.patch(kTimePickerSlot, 6u, set_field(row, NV_TABLE_TIME_PICKER_VALUE, 0u), row);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 6u,
            set_field(lay, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL), lay);
  }

  // Node 7: step_seconds=90 (90 % 60 != 0 -> shows seconds), Node 8: step_seconds=120 (minute-only),
  // Node 9: step_seconds=150 (150 % 60 != 0 -> shows seconds).
  for (const auto [nid, step_s] : std::array<std::pair<uint32_t, uint32_t>, 3>{{{7u, 90u}, {8u, 120u}, {9u, 150u}}}) {
    std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_TIME_PICKER_VALUE, 36000u) |
                       set_field(row, NV_TABLE_TIME_PICKER_STEP_SECONDS, step_s);
    b.patch(kTimePickerSlot, nid, m, row);
  }

  b.set_children(1u, {2u, 3u, 4u, 6u, 7u, 8u, 9u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_time_picker_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSDatePicker *tp2 = (NSDatePicker *)[v nativeViewForNodeId:2u];
  EXPECT([tp2 isKindOfClass:[NSDatePicker class]]);
  EXPECT([tp2 conformsToProtocol:@protocol(NvNativePointerView)]);
  EXPECT([(id<NvNativePointerView>)tp2 nvOwnsNativePointer] == YES);
  EXPECT(tp2.datePickerStyle == NSDatePickerStyleTextFieldAndStepper);
  EXPECT(tp2.datePickerElements == NSDatePickerElementFlagHourMinuteSecond);
  EXPECT([tp2.locale.localeIdentifier isEqualToString:@"en_GB"]);
  EXPECT(tp2.timeZone.secondsFromGMT == 0);
  EXPECT(utc_seconds(tp2.dateValue) == 52245);
  EXPECT(utc_seconds(tp2.minDate) == 32400);
  EXPECT(utc_seconds(tp2.maxDate) == 61200);
  EXPECT(tp2.enabled == YES);
  tp2.hidden = YES;
  EXPECT([(id<NvNativePointerView>)tp2 nvOwnsNativePointer] == NO);
  tp2.hidden = NO;
  EXPECT([(id<NvNativePointerView>)tp2 nvOwnsNativePointer] == YES);
  EXPECT(tp2.refusesFirstResponder == YES);
  EXPECT(std::abs(tp2.layer.opacity - 0.75f) < 0.02f);
  EXPECT([tp2.accessibilityLabel isEqualToString:@"Standup time"]);
  EXPECT([tp2.accessibilityValue isEqual:@"14:30:45"]);

  NSDatePicker *tp3 = (NSDatePicker *)[v nativeViewForNodeId:3u];
  EXPECT([tp3 isKindOfClass:[NSDatePicker class]]);
  EXPECT([(id<NvNativePointerView>)tp3 nvOwnsNativePointer] == NO);
  EXPECT(utc_seconds(tp3.minDate) == 32400);
  EXPECT(utc_seconds(tp3.maxDate) == 61200);
  EXPECT(utc_seconds(tp3.dateValue) == 32400);  // TIME_NONE seeds to min bound
  EXPECT(tp3.enabled == NO);
  EXPECT([tp3.accessibilityValue isEqual:@"Pick time"]);

  NSDatePicker *tp5 = (NSDatePicker *)[v nativeViewForNodeId:5u];
  EXPECT([tp5 isKindOfClass:[NSDatePicker class]] && tp5.enabled == NO);

  NSDatePicker *tp6 = (NSDatePicker *)[v nativeViewForNodeId:6u];
  EXPECT([tp6 isKindOfClass:[NSDatePicker class]]);
  EXPECT(tp6.datePickerElements == NSDatePickerElementFlagHourMinute);
  EXPECT([tp6.locale.localeIdentifier isEqualToString:@"en_US"]);
  EXPECT(utc_seconds(tp6.dateValue) == 0);
  EXPECT(tp6.minDate == nil && tp6.maxDate == nil);
  EXPECT(tp6.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);

  NSDatePicker *tp7 = (NSDatePicker *)[v nativeViewForNodeId:7u];
  NSDatePicker *tp8 = (NSDatePicker *)[v nativeViewForNodeId:8u];
  NSDatePicker *tp9 = (NSDatePicker *)[v nativeViewForNodeId:9u];
  EXPECT([tp7 isKindOfClass:[NSDatePicker class]] && tp7.datePickerElements == NSDatePickerElementFlagHourMinuteSecond);
  EXPECT([tp8 isKindOfClass:[NSDatePicker class]] && tp8.datePickerElements == NSDatePickerElementFlagHourMinute);
  EXPECT([tp9 isKindOfClass:[NSDatePicker class]] && tp9.datePickerElements == NSDatePickerElementFlagHourMinuteSecond);

  // Verify zero timezone drift under UTC+14.
  NSTimeZone *kiriTz = [NSTimeZone timeZoneWithName:@"Pacific/Kiritimati"];
  if (kiriTz != nil) {
    [NSTimeZone setDefaultTimeZone:kiriTz];
    RCTNvMacComponentView *vKiri = make_time_picker_view();
    EXPECT([vKiri.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
    NSDatePicker *tpKiri = (NSDatePicker *)[vKiri nativeViewForNodeId:2u];
    EXPECT([tpKiri isKindOfClass:[NSDatePicker class]] && utc_seconds(tpKiri.dateValue) == 52245);
  }
  [NSTimeZone setDefaultTimeZone:savedTz];
}

struct RecordedTimeEvent {
  uint32_t node_id;
  uint32_t event_id;
  uint32_t payload0;
};

struct LiveTimePickerApp {
  static constexpr uint32_t kPicker = 2u;
  static constexpr uint32_t kComposite = 3u;
  static constexpr uint32_t kCompositeChild = 4u;
  static constexpr uint32_t kSelfDestruct = 5u;
  static constexpr uint32_t kUnsetPicker = 6u;

  enum class Step : uint8_t { Initial = 0, SyncValue, ShowSeconds, ClearBounds, DisablePicker, RemoveSelfDestruct, RemoveChild };

  static inline LiveTimePickerApp *current = nullptr;
  static inline std::vector<RecordedTimeEvent> events;

  bool dirty = true;
  bool auto_sync = true;
  int32_t value = 36000;
  int32_t min_val = 32400;
  int32_t max_val = 61200;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveTimePickerApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveTimePickerApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveTimePickerApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    if (app->step == Step::Initial) {
      declare_tables_with_time_picker(b);
      b.create_nodes({1u, kPicker, kComposite, kCompositeChild, kSelfDestruct, kUnsetPicker});
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> rootLay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), rootLay.begin());
      b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 1u,
              set_field(rootLay, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START), rootLay);
      std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_TIME_PICKER_EVENTS_WORD] = NV_TIME_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_TIME_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_TIME_PICKER_MIN, static_cast<uint32_t>(app->min_val)) |
                         set_field(row, NV_TABLE_TIME_PICKER_MAX, static_cast<uint32_t>(app->max_val));
      b.patch(kTimePickerSlot, kPicker, m, row);
      b.patch(kTimePickerSlot, kComposite, m, row);
      b.set_children(kComposite, {kCompositeChild});
      b.patch(kTimePickerSlot, kSelfDestruct, m, row);
      std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> unsetRow{};
      std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), unsetRow.begin());
      unsetRow[NV_TABLE_TIME_PICKER_EVENTS_WORD] = NV_TIME_PICKER_EVENT_SET_CHANGE;
      b.patch(kTimePickerSlot, kUnsetPicker, (1u << NV_TABLE_TIME_PICKER_EVENTS_WORD), unsetRow);
      b.set_children(1u, {kPicker, kComposite, kSelfDestruct, kUnsetPicker});
    } else if (app->step == Step::SyncValue) {
      std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_TIME_PICKER_EVENTS_WORD] = NV_TIME_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_TIME_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_TIME_PICKER_MIN, static_cast<uint32_t>(app->min_val)) |
                         set_field(row, NV_TABLE_TIME_PICKER_MAX, static_cast<uint32_t>(app->max_val));
      b.patch(kTimePickerSlot, kPicker, m, row);
    } else if (app->step == Step::ShowSeconds) {
      std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_TIME_PICKER_EVENTS_WORD] = NV_TIME_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_TIME_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_TIME_PICKER_MIN, static_cast<uint32_t>(app->min_val)) |
                         set_field(row, NV_TABLE_TIME_PICKER_MAX, static_cast<uint32_t>(app->max_val)) |
                         set_field(row, NV_TABLE_TIME_PICKER_STEP_SECONDS, 1u);
      b.patch(kTimePickerSlot, kPicker, m, row);
    } else if (app->step == Step::ClearBounds) {
      app->min_val = -1;
      app->max_val = -1;
      std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_TIME_PICKER_EVENTS_WORD] = NV_TIME_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_TIME_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_TIME_PICKER_MIN, 0xFFFFFFFFu) |
                         set_field(row, NV_TABLE_TIME_PICKER_MAX, 0xFFFFFFFFu);
      b.patch(kTimePickerSlot, kPicker, m, row);
    } else if (app->step == Step::DisablePicker) {
      std::array<uint32_t, NV_TABLE_TIME_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TIME_PICKER_DEFAULTS), std::end(NV_TABLE_TIME_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_TIME_PICKER_EVENTS_WORD] = NV_TIME_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_TIME_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_TIME_PICKER_DISABLED, 1u);
      b.patch(kTimePickerSlot, kPicker, m, row);
    } else if (app->step == Step::RemoveSelfDestruct) {
      b.set_children(1u, {kPicker, kComposite, kUnsetPicker}).remove_nodes({kSelfDestruct});
    } else if (app->step == Step::RemoveChild) {
      b.set_children(kComposite, {}).remove_nodes({kCompositeChild});
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<LiveTimePickerApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_TIME_PICKER_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        events.push_back(RecordedTimeEvent{nid, ev.event, ev.payload[0]});
        if (nid == kPicker && ev.event == NV_TIME_PICKER_EVENT_CHANGE && app->auto_sync) {
          app->value = static_cast<int32_t>(ev.payload[0]);
          app->step = Step::SyncValue;
          app->dirty = true;
        } else if (nid == kSelfDestruct && ev.event == NV_TIME_PICKER_EVENT_CHANGE) {
          app->step = Step::RemoveSelfDestruct;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveTimePickerApp::Step next) {
  LiveTimePickerApp::current->step = next;
  LiveTimePickerApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_events_clamp_snapback_and_teardown() {
  LiveTimePickerApp::events.clear();
  RCTNvMacComponentView *v = make_time_picker_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveTimePickerApp::get_interface surfaceId:101u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  NSDatePicker *picker = (NSDatePicker *)[v nativeViewForNodeId:LiveTimePickerApp::kPicker];
  EXPECT([picker isKindOfClass:[NSDatePicker class]]);
  EXPECT(utc_seconds(picker.dateValue) == 36000);
  EXPECT(LiveTimePickerApp::events.empty());
  const CGFloat initialWidth = picker.frame.size.width;
  const CGFloat initialHeight = picker.frame.size.height;
  EXPECT(initialWidth >= 100.0 && initialHeight >= 20.0 && initialHeight < 36.0);

  // Runtime `step_seconds` 60 -> 1 (`shows_seconds`) triggers `#[effect(measure)]` re-layout
  // and widens the live `NSDatePicker` frame to fit the seconds field.
  step_live_app(v, LiveTimePickerApp::Step::ShowSeconds);
  EXPECT(picker.datePickerElements == NSDatePickerElementFlagHourMinuteSecond);
  EXPECT(picker.frame.size.width > initialWidth);
  EXPECT(picker.frame.size.height >= 20.0 && picker.frame.size.height < 36.0);

  // Accepted time edit inside [09:00, 17:00] -> 14:15 (51300).
  picker.dateValue = make_utc_time(14, 15, 0);
  EXPECT([picker sendAction:picker.action to:picker.target]);
  EXPECT(LiveTimePickerApp::events.size() == 1u);
  if (LiveTimePickerApp::events.size() == 1u) {
    EXPECT(LiveTimePickerApp::events[0].event_id == NV_TIME_PICKER_EVENT_CHANGE);
    EXPECT(LiveTimePickerApp::events[0].payload0 == 51300u);
  }
  EXPECT(utc_seconds(picker.dateValue) == 51300);

  // Redundant unchanged time edit emits ZERO events.
  LiveTimePickerApp::events.clear();
  EXPECT([picker sendAction:picker.action to:picker.target]);
  EXPECT(LiveTimePickerApp::events.empty());

  // Selecting 00:00 (0) from TIME_NONE (-1) MUST still dispatch Change(0).
  NSDatePicker *unsetPicker = (NSDatePicker *)[v nativeViewForNodeId:LiveTimePickerApp::kUnsetPicker];
  EXPECT([unsetPicker isKindOfClass:[NSDatePicker class]]);
  unsetPicker.dateValue = make_utc_time(0, 0, 0);
  EXPECT([unsetPicker sendAction:unsetPicker.action to:unsetPicker.target]);
  EXPECT(LiveTimePickerApp::events.size() == 1u && LiveTimePickerApp::events[0].node_id == LiveTimePickerApp::kUnsetPicker &&
         LiveTimePickerApp::events[0].payload0 == 0u);

  // Rejected edit above max -> clamps emitted payload to 61200 and snaps picker back to 51300.
  LiveTimePickerApp::events.clear();
  LiveTimePickerApp::current->auto_sync = false;
  picker.minDate = nil;
  picker.maxDate = nil;
  picker.dateValue = make_utc_time(20, 0, 0);
  EXPECT([picker sendAction:picker.action to:picker.target]);
  EXPECT(LiveTimePickerApp::events.size() == 1u && LiveTimePickerApp::events[0].payload0 == 61200u);
  EXPECT(utc_seconds(picker.dateValue) == 51300);

  // Clear bounds emits zero events.
  LiveTimePickerApp::events.clear();
  step_live_app(v, LiveTimePickerApp::Step::ClearBounds);
  EXPECT(picker.minDate == nil && picker.maxDate == nil);
  EXPECT(LiveTimePickerApp::events.empty());

  // Disabled picker blocks action dispatch.
  step_live_app(v, LiveTimePickerApp::Step::DisablePicker);
  EXPECT(!picker.enabled);
  picker.dateValue = make_utc_time(11, 0, 0);
  (void)[picker sendAction:picker.action to:picker.target];
  EXPECT(LiveTimePickerApp::events.empty());
  EXPECT(utc_seconds(picker.dateValue) == 51300);

  // Synchronous self-destruction inside dispatch leaves zero ARC UAF on target (`strongSelf` pin).
  NSDatePicker *sd = (NSDatePicker *)[v nativeViewForNodeId:LiveTimePickerApp::kSelfDestruct];
  EXPECT([sd isKindOfClass:[NSDatePicker class]]);
  @autoreleasepool {
    sd.dateValue = make_utc_time(12, 0, 0);
    EXPECT([sd sendAction:sd.action to:sd.target]);
  }
  EXPECT([v nativeViewForNodeId:LiveTimePickerApp::kSelfDestruct] == nil);
  EXPECT(sd.target == nil);
  EXPECT([(id<NvNativePointerView>)sd nvOwnsNativePointer] == NO);

  // Visual-children container swaps to real NSDatePicker when child is removed.
  EXPECT([[v nativeViewForNodeId:LiveTimePickerApp::kComposite] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveTimePickerApp::Step::RemoveChild);
  EXPECT([[v nativeViewForNodeId:LiveTimePickerApp::kComposite] isKindOfClass:[NSDatePicker class]]);

  [v.nvHost clearNativeNodeViews];
  EXPECT(picker.target == nil && picker.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_measure_leaf_and_props();
    test_live_events_clamp_snapback_and_teardown();
    std::printf("apple_time_picker_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
