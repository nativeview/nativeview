// Standalone Apple (`nv::date_picker_apple`) plugin verification:
// - Real `NSDatePicker` mounted for standalone `nv.date_picker` syncing UTC Gregorian `value`/`min`/`max`
//   (including leap day, inverted bounds swap, clearing `minDate`/`maxDate` when `0`), `tint`, `disabled`
//   (table + `Interaction.disabled` + ancestor subtree `Interaction.disabled`), `focusable == false`,
//   non-doubled `Visual::opacity`, and accessibility.
// - Timezone-free conversion verified under non-UTC `defaultTimeZone` (`America/Los_Angeles` and
//   `Pacific/Kiritimati`) on DST transition dates without ±1 day shift.
// - User action clamps to `[min, max]` and dispatches `NV_DATE_PICKER_EVENT_CHANGE` on
//   `NV_TABLE_DATE_PICKER_KEY` with packed `YYYYMMDD` in `payload[0]`.
// - Rejected controlled edit snaps `NSDatePicker.dateValue` back to `controlledDate` with zero recursion.
// - Visual children guard + dynamic child removal and `display: none` swaps (`NvAppleContainerView`
//   <-> `NSDatePicker`), and clean target detachment on teardown with zero UAF.

#import <nv/date_picker/apple/plugin.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/date_picker/nv_date_picker_tables.generated.h>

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

constexpr uint8_t kDatePickerSlot = 27u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

int32_t utc_packed(NSDate *d) {
  if (d == nil) return 0;
  NSCalendar *cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
  cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  NSDateComponents *dc = [cal components:(NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay) fromDate:d];
  return static_cast<int32_t>(dc.year) * 10000 + static_cast<int32_t>(dc.month) * 100 + static_cast<int32_t>(dc.day);
}

NSDate *make_utc_date(int32_t y, int32_t m, int32_t d) {
  NSCalendar *cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
  cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  NSDateComponents *dc = [[NSDateComponents alloc] init];
  dc.calendar = cal;
  dc.timeZone = cal.timeZone;
  dc.year = y;
  dc.month = m;
  dc.day = d;
  dc.hour = 12;
  return [cal dateFromComponents:dc];
}

void declare_tables_with_date_picker(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_DATE_PICKER_KEY},
      Key64{NV_TABLE_DATE_PICKER_SCHEMA_HASH},
      kDatePickerSlot,
      NV_TABLE_DATE_PICKER_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_DATE_PICKER_FLAGS),
      NV_TABLE_DATE_PICKER_DEFAULTS,
      NV_TABLE_DATE_PICKER_WORD_EFFECTS,
      NV_TABLE_DATE_PICKER_STR_WORDS,
      NV_TABLE_DATE_PICKER_RESOURCE_WORDS,
      NV_TABLE_DATE_PICKER_NAME,
      static_cast<uint8_t>(NV_TABLE_DATE_PICKER_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_date_picker_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::date_picker::apple::make_date_picker_view_component()];
  return v;
}

void test_native_date_picker_utc_bounds_disabled_opacity_focusable_and_a11y() {
  // Temporarily switch process default timezone to America/Los_Angeles (UTC-8/-7) to prove civil dates never shift.
  NSTimeZone *savedTz = [NSTimeZone defaultTimeZone];
  NSTimeZone *laTz = [NSTimeZone timeZoneWithName:@"America/Los_Angeles"];
  if (laTz != nil) [NSTimeZone setDefaultTimeZone:laTz];

  Nv02FrameBuilder b(1u);
  declare_tables_with_date_picker(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u});

  // Node 2: DST spring-forward date 2026-03-08, bounds [2024-02-29, 2026-12-31], tint, opacity=0.75, focusable=false.
  {
    std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_DATE_PICKER_VALUE, 20260308u) |
                       set_field(row, NV_TABLE_DATE_PICKER_MIN, 20240229u) |
                       set_field(row, NV_TABLE_DATE_PICKER_MAX, 20261231u) |
                       set_field(row, NV_TABLE_DATE_PICKER_TINT, 0xFFEB6325u);
    b.patch(kDatePickerSlot, 2u, m, row);
    b.set_string(kDatePickerSlot, 2u, NV_TABLE_DATE_PICKER_LABEL.word, "Launch date");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: inverted bounds (min=20261231, max=20260101) swapped -> [20260101, 20261231], disabled=true, unset value.
  {
    std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_DATE_PICKER_MIN, 20261231u) |
                       set_field(row, NV_TABLE_DATE_PICKER_MAX, 20260101u) |
                       set_field(row, NV_TABLE_DATE_PICKER_DISABLED, 1u);
    b.patch(kDatePickerSlot, 3u, m, row);
    b.set_string(kDatePickerSlot, 3u, NV_TABLE_DATE_PICKER_PLACEHOLDER.word, "Select date");
  }

  // Node 4 (disabled ancestor) -> Node 5 (child date picker).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
    b.patch(kDatePickerSlot, 5u, set_field(row, NV_TABLE_DATE_PICKER_VALUE, 20261207u), row);
    b.set_children(4u, {5u});
  }

  // Node 6: unbounded (min=0, max=0) -> minDate == nil && maxDate == nil.
  {
    std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
    b.patch(kDatePickerSlot, 6u, set_field(row, NV_TABLE_DATE_PICKER_VALUE, 20240229u), row);
  }

  // Node 7: 1582 Julian–Gregorian cutover range [1582-10-10, 1582-10-15] + RTL layout direction.
  {
    std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_DATE_PICKER_VALUE, 15821015u) |
                       set_field(row, NV_TABLE_DATE_PICKER_MIN, 15821010u) |
                       set_field(row, NV_TABLE_DATE_PICKER_MAX, 15821015u);
    b.patch(kDatePickerSlot, 7u, m, row);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 7u,
            set_field(lay, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL), lay);
  }

  // Node 8: non-leap century year 2100-02-28.
  {
    std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
    b.patch(kDatePickerSlot, 8u, set_field(row, NV_TABLE_DATE_PICKER_VALUE, 21000228u), row);
  }

  b.set_children(1u, {2u, 3u, 4u, 6u, 7u, 8u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_date_picker_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSDatePicker *dp2 = (NSDatePicker *)[v nativeViewForNodeId:2u];
  EXPECT([dp2 isKindOfClass:[NSDatePicker class]]);
  EXPECT(dp2.datePickerStyle == NSDatePickerStyleTextFieldAndStepper);
  EXPECT(dp2.datePickerElements == NSDatePickerElementFlagYearMonthDay);
  EXPECT([dp2.calendar.calendarIdentifier isEqualToString:NSCalendarIdentifierGregorian]);
  EXPECT(dp2.timeZone.secondsFromGMT == 0);
  EXPECT(utc_packed(dp2.dateValue) == 20260308);
  EXPECT(utc_packed(dp2.minDate) == 20240229);
  EXPECT(utc_packed(dp2.maxDate) == 20261231);
  EXPECT(dp2.enabled == YES);
  EXPECT(dp2.refusesFirstResponder == YES);
  EXPECT(std::abs(dp2.layer.opacity - 0.75f) < 0.02f);
  EXPECT(std::abs(dp2.alphaValue - 1.0) < 0.01);
  EXPECT([dp2.accessibilityLabel isEqualToString:@"Launch date"]);
  EXPECT([dp2.accessibilityValue isEqual:@"2026-03-08"]);
  EXPECT(dp2.accessibilityEnabled == YES);

  NSDatePicker *dp3 = (NSDatePicker *)[v nativeViewForNodeId:3u];
  EXPECT([dp3 isKindOfClass:[NSDatePicker class]]);
  EXPECT(utc_packed(dp3.minDate) == 20260101);
  EXPECT(utc_packed(dp3.maxDate) == 20261231);
  EXPECT(dp3.enabled == NO);
  EXPECT(dp3.accessibilityEnabled == NO);
  EXPECT([dp3.accessibilityValue isEqual:@"Select date"]);

  NSDatePicker *dp5 = (NSDatePicker *)[v nativeViewForNodeId:5u];
  EXPECT([dp5 isKindOfClass:[NSDatePicker class]] && dp5.enabled == NO && dp5.accessibilityEnabled == NO);

  NSDatePicker *dp6 = (NSDatePicker *)[v nativeViewForNodeId:6u];
  EXPECT([dp6 isKindOfClass:[NSDatePicker class]]);
  EXPECT(utc_packed(dp6.dateValue) == 20240229);
  EXPECT(dp6.minDate == nil && dp6.maxDate == nil);
  EXPECT(dp6.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionLeftToRight);

  // 1582 gap never leaves inverted minDate > maxDate; RTL layout direction propagated.
  NSDatePicker *dp7 = (NSDatePicker *)[v nativeViewForNodeId:7u];
  EXPECT([dp7 isKindOfClass:[NSDatePicker class]]);
  EXPECT(dp7.minDate != nil && dp7.maxDate != nil && [dp7.minDate compare:dp7.maxDate] != NSOrderedDescending);
  EXPECT(dp7.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);

  NSDatePicker *dp8 = (NSDatePicker *)[v nativeViewForNodeId:8u];
  EXPECT([dp8 isKindOfClass:[NSDatePicker class]] && utc_packed(dp8.dateValue) == 21000228);

  // Repeat civil-date roundtrip under extreme positive timezone Pacific/Kiritimati (UTC+14).
  NSTimeZone *kiriTz = [NSTimeZone timeZoneWithName:@"Pacific/Kiritimati"];
  if (kiriTz != nil) {
    [NSTimeZone setDefaultTimeZone:kiriTz];
    RCTNvMacComponentView *vKiri = make_date_picker_view();
    EXPECT([vKiri.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
    NSDatePicker *dpKiri = (NSDatePicker *)[vKiri nativeViewForNodeId:2u];
    EXPECT([dpKiri isKindOfClass:[NSDatePicker class]] && utc_packed(dpKiri.dateValue) == 20260308);
  }

  [NSTimeZone setDefaultTimeZone:savedTz];
}

struct RecordedDateEvent {
  uint32_t node_id;
  uint32_t event_id;
  uint32_t packed;
};

struct LiveDatePickerApp {
  static constexpr uint32_t kPicker = 2u;
  static constexpr uint32_t kComposite = 3u;
  static constexpr uint32_t kCompositeChild = 4u;
  static constexpr uint32_t kHiddenChildPicker = 5u;
  static constexpr uint32_t kHiddenChild = 6u;
  static constexpr uint32_t kAncestor = 7u;
  static constexpr uint32_t kAncestorChild = 8u;
  static constexpr uint32_t kSelfDestruct = 9u;

  enum class Step : uint8_t {
    Initial = 0,
    SyncValue,
    ClearBounds,
    DisablePicker,
    EnableAndClearLabel,
    ToggleAncestorDisabledOn,
    ToggleAncestorDisabledOff,
    RemoveSelfDestruct,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
  };

  static inline LiveDatePickerApp *current = nullptr;
  static inline std::vector<RecordedDateEvent> events;

  bool dirty = true;
  bool auto_sync = true;
  int32_t value = 20260615;
  int32_t min_val = 20260601;
  int32_t max_val = 20260630;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveDatePickerApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveDatePickerApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveDatePickerApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (app->step == Step::Initial) {
      declare_tables_with_date_picker(b);
      b.create_nodes({1u, kPicker, kComposite, kCompositeChild, kHiddenChildPicker, kHiddenChild,
                      kAncestor, kAncestorChild, kSelfDestruct});

      std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_DATE_PICKER_EVENTS_WORD] = NV_DATE_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_DATE_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_DATE_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_DATE_PICKER_MIN, static_cast<uint32_t>(app->min_val)) |
                         set_field(row, NV_TABLE_DATE_PICKER_MAX, static_cast<uint32_t>(app->max_val));
      b.patch(kDatePickerSlot, kPicker, m, row);
      b.set_string(kDatePickerSlot, kPicker, NV_TABLE_DATE_PICKER_LABEL.word, "Due date");

      b.patch(kDatePickerSlot, kComposite, m, row);
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kDatePickerSlot, kHiddenChildPicker, m, row);
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(hidden_lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), hidden_lay);
      b.set_children(kHiddenChildPicker, {kHiddenChild});

      b.patch(kDatePickerSlot, kAncestorChild, m, row);
      b.set_children(kAncestor, {kAncestorChild});

      b.patch(kDatePickerSlot, kSelfDestruct, m, row);

      b.set_children(1u, {kPicker, kComposite, kHiddenChildPicker, kAncestor, kSelfDestruct});
    } else if (app->step == Step::SyncValue) {
      std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_DATE_PICKER_EVENTS_WORD] = NV_DATE_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_DATE_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_DATE_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_DATE_PICKER_MIN, static_cast<uint32_t>(app->min_val)) |
                         set_field(row, NV_TABLE_DATE_PICKER_MAX, static_cast<uint32_t>(app->max_val));
      b.patch(kDatePickerSlot, kPicker, m, row);
      b.set_string(kDatePickerSlot, kPicker, NV_TABLE_DATE_PICKER_LABEL.word, "Due date");
    } else if (app->step == Step::ClearBounds) {
      app->min_val = 0;
      app->max_val = 0;
      std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_DATE_PICKER_EVENTS_WORD] = NV_DATE_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_DATE_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_DATE_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_DATE_PICKER_MIN, 0u) |
                         set_field(row, NV_TABLE_DATE_PICKER_MAX, 0u);
      b.patch(kDatePickerSlot, kPicker, m, row);
      b.set_string(kDatePickerSlot, kPicker, NV_TABLE_DATE_PICKER_LABEL.word, "Due date");
    } else if (app->step == Step::DisablePicker) {
      std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_DATE_PICKER_EVENTS_WORD] = NV_DATE_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_DATE_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_DATE_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_DATE_PICKER_DISABLED, 1u);
      b.patch(kDatePickerSlot, kPicker, m, row);
      b.set_string(kDatePickerSlot, kPicker, NV_TABLE_DATE_PICKER_LABEL.word, "Due date");
    } else if (app->step == Step::EnableAndClearLabel) {
      std::array<uint32_t, NV_TABLE_DATE_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_DATE_PICKER_DEFAULTS), std::end(NV_TABLE_DATE_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_DATE_PICKER_EVENTS_WORD] = NV_DATE_PICKER_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_DATE_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_DATE_PICKER_VALUE, static_cast<uint32_t>(app->value)) |
                         set_field(row, NV_TABLE_DATE_PICKER_DISABLED, 0u);
      b.patch(kDatePickerSlot, kPicker, m, row);
      b.set_string(kDatePickerSlot, kPicker, NV_TABLE_DATE_PICKER_LABEL.word, "");
    } else if (app->step == Step::ToggleAncestorDisabledOn) {
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kAncestor,
              set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    } else if (app->step == Step::ToggleAncestorDisabledOff) {
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kAncestor,
              set_field(inter, NV_TABLE_INTERACTION_DISABLED, 0u), inter);
    } else if (app->step == Step::RemoveSelfDestruct) {
      b.set_children(1u, {kPicker, kComposite, kHiddenChildPicker, kAncestor}).remove_nodes({kSelfDestruct});
    } else if (app->step == Step::RemoveCompositeChild) {
      b.set_children(kComposite, {}).remove_nodes({kCompositeChild});
    } else if (app->step == Step::ShowHiddenChild) {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX), lay);
    } else if (app->step == Step::RehideHiddenChild) {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), lay);
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<LiveDatePickerApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_DATE_PICKER_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        events.push_back(RecordedDateEvent{nid, ev.event, ev.payload[0]});
        if (nid == kPicker && ev.event == NV_DATE_PICKER_EVENT_CHANGE && app->auto_sync) {
          app->value = static_cast<int32_t>(ev.payload[0]);
          app->step = Step::SyncValue;
          app->dirty = true;
        } else if (nid == kSelfDestruct && ev.event == NV_DATE_PICKER_EVENT_CHANGE) {
          app->step = Step::RemoveSelfDestruct;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveDatePickerApp::Step next) {
  LiveDatePickerApp::current->step = next;
  LiveDatePickerApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_date_picker_events_clamp_snapback_and_child_swaps() {
  LiveDatePickerApp::events.clear();
  RCTNvMacComponentView *v = make_date_picker_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveDatePickerApp::get_interface surfaceId:97u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  NSDatePicker *picker = (NSDatePicker *)[v nativeViewForNodeId:LiveDatePickerApp::kPicker];
  EXPECT([picker isKindOfClass:[NSDatePicker class]]);
  EXPECT(utc_packed(picker.dateValue) == 20260615);
  EXPECT(LiveDatePickerApp::events.empty());

  // 1. Accepted date change inside [20260601, 20260630] dispatches Change(20260622).
  picker.dateValue = make_utc_date(2026, 6, 22);
  EXPECT([picker sendAction:picker.action to:picker.target]);
  EXPECT(LiveDatePickerApp::events.size() == 1u);
  if (LiveDatePickerApp::events.size() == 1u) {
    EXPECT(LiveDatePickerApp::events[0].node_id == LiveDatePickerApp::kPicker);
    EXPECT(LiveDatePickerApp::events[0].event_id == NV_DATE_PICKER_EVENT_CHANGE);
    EXPECT(LiveDatePickerApp::events[0].packed == 20260622u);
  }
  EXPECT(utc_packed(picker.dateValue) == 20260622);

  // 2. Rejected controlled edit (auto_sync = false) clamps candidate and snaps dateValue back to 20260622.
  LiveDatePickerApp::events.clear();
  LiveDatePickerApp::current->auto_sync = false;
  picker.minDate = nil;
  picker.maxDate = nil;
  picker.dateValue = make_utc_date(2026, 8, 10);  // above max 20260630 -> clamped to 20260630
  EXPECT([picker sendAction:picker.action to:picker.target]);
  EXPECT(LiveDatePickerApp::events.size() == 1u && LiveDatePickerApp::events[0].packed == 20260630u);
  EXPECT(utc_packed(picker.dateValue) == 20260622);

  // 3. Clearing bounds sets minDate/maxDate back to nil without firing recursive events.
  LiveDatePickerApp::events.clear();
  step_live_app(v, LiveDatePickerApp::Step::ClearBounds);
  EXPECT(picker.minDate == nil && picker.maxDate == nil);
  EXPECT(LiveDatePickerApp::events.empty());

  // 4. Disabled guard blocks action dispatch; clearing label clears stale accessibilityLabel.
  step_live_app(v, LiveDatePickerApp::Step::DisablePicker);
  EXPECT(!picker.enabled);
  picker.dateValue = make_utc_date(2026, 7, 1);
  (void)[picker sendAction:picker.action to:picker.target];
  EXPECT(LiveDatePickerApp::events.empty());
  EXPECT(utc_packed(picker.dateValue) == 20260622);
  EXPECT([picker.accessibilityLabel isEqualToString:@"Due date"]);

  step_live_app(v, LiveDatePickerApp::Step::EnableAndClearLabel);
  EXPECT(picker.enabled);
  EXPECT(picker.accessibilityLabel == nil);

  // 4b. BCE date (`era == 0`, year 44 BCE) is rejected with ZERO events and snaps back.
  {
    LiveDatePickerApp::events.clear();
    NSCalendar *cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
    NSDateComponents *bce = [[NSDateComponents alloc] init];
    bce.calendar = cal;
    bce.timeZone = cal.timeZone;
    bce.era = 0;
    bce.year = 44;
    bce.month = 3;
    bce.day = 15;
    bce.hour = 12;
    NSDate *bceDate = [cal dateFromComponents:bce];
    EXPECT(bceDate != nil);
    picker.dateValue = bceDate;
    EXPECT([picker sendAction:picker.action to:picker.target]);
    EXPECT(LiveDatePickerApp::events.empty());
    EXPECT(utc_packed(picker.dateValue) == 20260622);
  }

  // 4c. Dynamic frame N+1 ancestor Interaction::disabled toggle re-syncs child NSDatePicker without touching child row.
  NSDatePicker *ancChild = (NSDatePicker *)[v nativeViewForNodeId:LiveDatePickerApp::kAncestorChild];
  EXPECT([ancChild isKindOfClass:[NSDatePicker class]] && ancChild.enabled == YES && ancChild.accessibilityEnabled == YES);
  step_live_app(v, LiveDatePickerApp::Step::ToggleAncestorDisabledOn);
  EXPECT(ancChild.enabled == NO && ancChild.accessibilityEnabled == NO);
  step_live_app(v, LiveDatePickerApp::Step::ToggleAncestorDisabledOff);
  EXPECT(ancChild.enabled == YES && ancChild.accessibilityEnabled == YES);

  // 4d. Synchronous node removal inside Change dispatch leaves target invalidated without UAF on snapback.
  NSDatePicker *selfDestruct = (NSDatePicker *)[v nativeViewForNodeId:LiveDatePickerApp::kSelfDestruct];
  EXPECT([selfDestruct isKindOfClass:[NSDatePicker class]]);
  selfDestruct.dateValue = make_utc_date(2026, 6, 20);
  EXPECT([selfDestruct sendAction:selfDestruct.action to:selfDestruct.target]);
  EXPECT([v nativeViewForNodeId:LiveDatePickerApp::kSelfDestruct] == nil);
  EXPECT(selfDestruct.target == nil);

  // 5. Visual children guard + dynamic child removal and display:none swaps.
  NSView *composite = [v nativeViewForNodeId:LiveDatePickerApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSDatePicker class]]);

  step_live_app(v, LiveDatePickerApp::Step::RemoveCompositeChild);
  EXPECT([[v nativeViewForNodeId:LiveDatePickerApp::kComposite] isKindOfClass:[NSDatePicker class]]);

  EXPECT([[v nativeViewForNodeId:LiveDatePickerApp::kHiddenChildPicker] isKindOfClass:[NSDatePicker class]]);
  step_live_app(v, LiveDatePickerApp::Step::ShowHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveDatePickerApp::kHiddenChildPicker] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveDatePickerApp::Step::RehideHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveDatePickerApp::kHiddenChildPicker] isKindOfClass:[NSDatePicker class]]);

  // 6. Clean teardown detaches target/action with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(picker.target == nil);
  EXPECT(picker.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_native_date_picker_utc_bounds_disabled_opacity_focusable_and_a11y();
    test_live_date_picker_events_clamp_snapback_and_child_swaps();
    std::printf("apple_date_picker_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
