// Standalone Apple (`nv::slider_apple`) plugin verification:
// - Real `NSSlider` mounted for standalone `nv.slider` syncing `value`/`min`/`max`/`step`/`vertical`,
//   `tint` (`trackFillColor`), `disabled` (table + `Interaction.disabled`), `focusable = false`
//   (`refusesFirstResponder`), slider accessibility role/min/max/value/label/enabled, and
//   non-doubled `Visual::opacity`.
// - Programmatic sync never fires recursive `Change`/`Commit` events.
// - User action quantizes via `step` and dispatches `NV_SLIDER_EVENT_CHANGE` + `NV_SLIDER_EVENT_COMMIT`
//   on `NV_TABLE_SLIDER_KEY` carrying IEEE-754 `f32::to_bits()` in `payload[0]`.
// - Disabled guard blocks event dispatch; clearing `label` clears stale `accessibilityLabel`.
// - Visual children guard + dynamic child removal and `display: none` swaps (`NvAppleContainerView`
//   <-> `NSSlider`), and clean target detachment on teardown with zero UAF.

#import <QuartzCore/QuartzCore.h>
#import <nv/macos_shell/testing/harness.hpp>
#import <nv/slider/apple/plugin.h>
#import "../MacViews.h"

#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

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

constexpr uint8_t kSliderSlot = 25u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }
float bits_f32(uint32_t w) noexcept { return std::bit_cast<float>(w); }

void declare_tables_with_slider(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_SLIDER_KEY},
      Key64{NV_TABLE_SLIDER_SCHEMA_HASH},
      kSliderSlot,
      NV_TABLE_SLIDER_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_SLIDER_FLAGS),
      NV_TABLE_SLIDER_DEFAULTS,
      NV_TABLE_SLIDER_WORD_EFFECTS,
      NV_TABLE_SLIDER_STR_WORDS,
      NV_TABLE_SLIDER_RESOURCE_WORDS,
      NV_TABLE_SLIDER_NAME,
      static_cast<uint8_t>(NV_TABLE_SLIDER_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_slider_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::slider::apple::make_slider_view_component()];
  return v;
}

void test_native_slider_props_vertical_opacity_focusable_and_a11y() {
  Nv02FrameBuilder b(1u);
  declare_tables_with_slider(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u, 9u, 10u});

  // Node 2: value=42.5, min=10, max=90, step=2.5, tint, opacity=0.75, focusable=false, label="Gain".
  {
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(42.5f)) |
                       set_field(row, NV_TABLE_SLIDER_MIN, f32_bits(10.0f)) |
                       set_field(row, NV_TABLE_SLIDER_MAX, f32_bits(90.0f)) |
                       set_field(row, NV_TABLE_SLIDER_STEP, f32_bits(2.5f)) |
                       set_field(row, NV_TABLE_SLIDER_TINT, 0xFFEB6325u);
    b.patch(kSliderSlot, 2u, m, row);
    b.set_string(kSliderSlot, 2u, NV_TABLE_SLIDER_LABEL.word, "Gain");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: vertical=true, value=75, table disabled=true, label="Pitch".
  {
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(75.0f)) |
                       set_field(row, NV_TABLE_SLIDER_VERTICAL, 1u) |
                       set_field(row, NV_TABLE_SLIDER_DISABLED, 1u);
    b.patch(kSliderSlot, 3u, m, row);
    b.set_string(kSliderSlot, 3u, NV_TABLE_SLIDER_LABEL.word, "Pitch");
  }

  // Node 4: core Interaction.disabled=true.
  {
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    b.patch(kSliderSlot, 4u, set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(50.0f)), row);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
  }

  // Node 5: degenerate min == max -> disabled.
  {
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SLIDER_MIN, f32_bits(50.0f)) |
                       set_field(row, NV_TABLE_SLIDER_MAX, f32_bits(50.0f)) |
                       set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(50.0f));
    b.patch(kSliderSlot, 5u, m, row);
  }

  // Node 6: degenerate NaN/Inf bounds -> disabled.
  {
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SLIDER_MIN, f32_bits(NAN)) |
                       set_field(row, NV_TABLE_SLIDER_MAX, f32_bits(INFINITY));
    b.patch(kSliderSlot, 6u, m, row);
  }

  // Node 7 (disabled ancestor) -> Node 8 (child slider).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 7u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    b.patch(kSliderSlot, 8u, set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(30.0f)), row);
    b.set_children(7u, {8u});
  }

  // Node 9: explicit accessibility value_now only (min/max still populated from slider bounds).
  {
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SLIDER_MIN, f32_bits(10.0f)) |
                       set_field(row, NV_TABLE_SLIDER_MAX, f32_bits(90.0f)) |
                       set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(40.0f));
    b.patch(kSliderSlot, 9u, m, row);
    std::array<uint32_t, NV_TABLE_ACCESSIBILITY_WORDS> a11y{};
    std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    const uint32_t am = set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_NOW, f32_bits(77.0f)) |
                        (1u << NV_TABLE_ACCESSIBILITY_VALUE_MIN.word) |
                        (1u << NV_TABLE_ACCESSIBILITY_VALUE_MAX.word);
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_ACCESSIBILITY_KEY}), 9u, am, a11y);
  }

  // Node 10: explicit accessibility value_min only (max/now still populated).
  {
    std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SLIDER_MIN, f32_bits(10.0f)) |
                       set_field(row, NV_TABLE_SLIDER_MAX, f32_bits(90.0f)) |
                       set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(40.0f));
    b.patch(kSliderSlot, 10u, m, row);
    std::array<uint32_t, NV_TABLE_ACCESSIBILITY_WORDS> a11y{};
    std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    const uint32_t am = set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_MIN, f32_bits(-5.0f)) |
                        (1u << NV_TABLE_ACCESSIBILITY_VALUE_NOW.word) |
                        (1u << NV_TABLE_ACCESSIBILITY_VALUE_MAX.word);
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_ACCESSIBILITY_KEY}), 10u, am, a11y);
  }

  b.set_children(1u, {2u, 3u, 4u, 5u, 6u, 7u, 9u, 10u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_slider_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSSlider *s2 = (NSSlider *)[v nativeViewForNodeId:2u];
  EXPECT([s2 isKindOfClass:[NSSlider class]]);
  EXPECT(s2.vertical == NO);
  EXPECT(std::abs(s2.minValue - 10.0) < 1e-4);
  EXPECT(std::abs(s2.maxValue - 90.0) < 1e-4);
  EXPECT(std::abs(s2.doubleValue - 42.5) < 1e-4);
  EXPECT(s2.continuous == YES);
  EXPECT(s2.enabled == YES);
  EXPECT(s2.trackFillColor != nil);
  EXPECT(s2.refusesFirstResponder == YES);
  EXPECT(std::abs(s2.layer.opacity - 0.75f) < 0.02f);
  EXPECT(std::abs(s2.alphaValue - 1.0) < 0.01);
  EXPECT([s2.accessibilityRole isEqualToString:NSAccessibilitySliderRole]);
  EXPECT([s2.accessibilityLabel isEqualToString:@"Gain"]);
  EXPECT(std::abs([(NSNumber *)s2.accessibilityValue doubleValue] - 42.5) < 1e-4);
  EXPECT(s2.accessibilityEnabled == YES);

  NSSlider *s3 = (NSSlider *)[v nativeViewForNodeId:3u];
  EXPECT([s3 isKindOfClass:[NSSlider class]]);
  EXPECT(s3.vertical == YES);
  EXPECT(s3.enabled == NO);
  EXPECT(std::abs(s3.doubleValue - 75.0) < 1e-4);
  EXPECT([s3.accessibilityLabel isEqualToString:@"Pitch"]);
  EXPECT(s3.accessibilityEnabled == NO);

  NSSlider *s4 = (NSSlider *)[v nativeViewForNodeId:4u];
  EXPECT([s4 isKindOfClass:[NSSlider class]]);
  EXPECT(s4.enabled == NO);

  // Degenerate bounds disable NSSlider and accessibilityEnabled.
  NSSlider *s5 = (NSSlider *)[v nativeViewForNodeId:5u];
  EXPECT([s5 isKindOfClass:[NSSlider class]] && s5.enabled == NO && s5.accessibilityEnabled == NO);
  NSSlider *s6 = (NSSlider *)[v nativeViewForNodeId:6u];
  EXPECT([s6 isKindOfClass:[NSSlider class]] && s6.enabled == NO && s6.accessibilityEnabled == NO);

  // Ancestor Interaction::disabled disables child slider.
  NSSlider *s8 = (NSSlider *)[v nativeViewForNodeId:8u];
  EXPECT([s8 isKindOfClass:[NSSlider class]] && s8.enabled == NO && s8.accessibilityEnabled == NO);

  // Individual value_now / value_min / value_max guards.
  NSSlider *s9 = (NSSlider *)[v nativeViewForNodeId:9u];
  EXPECT(std::abs([(NSNumber *)s9.accessibilityMinValue doubleValue] - 10.0) < 1e-4);
  EXPECT(std::abs([(NSNumber *)s9.accessibilityMaxValue doubleValue] - 90.0) < 1e-4);
  EXPECT(std::abs([(NSNumber *)s9.accessibilityValue doubleValue] - 77.0) < 1e-4);

  NSSlider *s10 = (NSSlider *)[v nativeViewForNodeId:10u];
  EXPECT(std::abs([(NSNumber *)s10.accessibilityMinValue doubleValue] - (-5.0)) < 1e-4);
  EXPECT(std::abs([(NSNumber *)s10.accessibilityMaxValue doubleValue] - 90.0) < 1e-4);
  EXPECT(std::abs([(NSNumber *)s10.accessibilityValue doubleValue] - 40.0) < 1e-4);
}

struct RecordedSliderEvent {
  uint32_t node_id;
  uint32_t event_id;
  float value;
};

struct LiveSliderApp {
  static constexpr uint32_t kSlider = 2u;
  static constexpr uint32_t kDisabled = 3u;
  static constexpr uint32_t kComposite = 4u;
  static constexpr uint32_t kCompositeChild = 5u;
  static constexpr uint32_t kHiddenChildSlider = 6u;
  static constexpr uint32_t kHiddenChild = 7u;
  static constexpr uint32_t kDisabledParent = 8u;
  static constexpr uint32_t kAncestorDisabledChild = 9u;
  static constexpr uint32_t kNonDividing = 10u;

  enum class Step : uint8_t {
    Initial = 0,
    SyncValue,
    DisableSlider,
    EnableAndClearLabel,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
  };

  static inline LiveSliderApp *current = nullptr;
  static inline std::vector<RecordedSliderEvent> events;

  bool dirty = true;
  bool auto_sync = true;
  float slider_value = 20.0f;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveSliderApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveSliderApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveSliderApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (app->step == Step::Initial) {
      declare_tables_with_slider(b);
      b.create_nodes({1u, kSlider, kDisabled, kComposite, kCompositeChild, kHiddenChildSlider, kHiddenChild,
                      kDisabledParent, kAncestorDisabledChild, kNonDividing});

      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
      row[NV_TABLE_SLIDER_EVENTS_WORD] = NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(app->slider_value)) |
                         set_field(row, NV_TABLE_SLIDER_MIN, f32_bits(0.0f)) |
                         set_field(row, NV_TABLE_SLIDER_MAX, f32_bits(100.0f)) |
                         set_field(row, NV_TABLE_SLIDER_STEP, f32_bits(5.0f));
      b.patch(kSliderSlot, kSlider, m, row);
      b.set_string(kSliderSlot, kSlider, NV_TABLE_SLIDER_LABEL.word, "Volume");

      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> dis = row;
      b.patch(kSliderSlot, kDisabled, m | set_field(dis, NV_TABLE_SLIDER_DISABLED, 1u), dis);

      b.patch(kSliderSlot, kComposite, m, row);
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kSliderSlot, kHiddenChildSlider, m, row);
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(hidden_lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), hidden_lay);
      b.set_children(kHiddenChildSlider, {kHiddenChild});

      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> anc_inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), anc_inter.begin());
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kDisabledParent,
              set_field(anc_inter, NV_TABLE_INTERACTION_DISABLED, 1u), anc_inter);
      b.patch(kSliderSlot, kAncestorDisabledChild, m, row);
      b.set_children(kDisabledParent, {kAncestorDisabledChild});

      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> nd_row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), nd_row.begin());
      nd_row[NV_TABLE_SLIDER_EVENTS_WORD] = NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT;
      const uint32_t ndm = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                           set_field(nd_row, NV_TABLE_SLIDER_MIN, f32_bits(0.0f)) |
                           set_field(nd_row, NV_TABLE_SLIDER_MAX, f32_bits(10.0f)) |
                           set_field(nd_row, NV_TABLE_SLIDER_STEP, f32_bits(3.0f)) |
                           set_field(nd_row, NV_TABLE_SLIDER_VALUE, f32_bits(0.0f));
      b.patch(kSliderSlot, kNonDividing, ndm, nd_row);

      b.set_children(1u, {kSlider, kDisabled, kComposite, kHiddenChildSlider, kDisabledParent, kNonDividing});
    } else if (app->step == Step::SyncValue) {
      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
      row[NV_TABLE_SLIDER_EVENTS_WORD] = NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(app->slider_value)) |
                         set_field(row, NV_TABLE_SLIDER_STEP, f32_bits(5.0f));
      b.patch(kSliderSlot, kSlider, m, row);
      b.set_string(kSliderSlot, kSlider, NV_TABLE_SLIDER_LABEL.word, "Volume");
    } else if (app->step == Step::DisableSlider) {
      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
      row[NV_TABLE_SLIDER_EVENTS_WORD] = NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(app->slider_value)) |
                         set_field(row, NV_TABLE_SLIDER_STEP, f32_bits(5.0f)) |
                         set_field(row, NV_TABLE_SLIDER_DISABLED, 1u);
      b.patch(kSliderSlot, kSlider, m, row);
      b.set_string(kSliderSlot, kSlider, NV_TABLE_SLIDER_LABEL.word, "Volume");
    } else if (app->step == Step::EnableAndClearLabel) {
      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), row.begin());
      row[NV_TABLE_SLIDER_EVENTS_WORD] = NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SLIDER_VALUE, f32_bits(app->slider_value)) |
                         set_field(row, NV_TABLE_SLIDER_STEP, f32_bits(5.0f)) |
                         set_field(row, NV_TABLE_SLIDER_DISABLED, 0u);
      b.patch(kSliderSlot, kSlider, m, row);
      b.set_string(kSliderSlot, kSlider, NV_TABLE_SLIDER_LABEL.word, "");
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
    auto *app = static_cast<LiveSliderApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_SLIDER_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        const float val = bits_f32(ev.payload[0]);
        events.push_back(RecordedSliderEvent{nid, ev.event, val});
        if (nid == kSlider && ev.event == NV_SLIDER_EVENT_CHANGE && app->auto_sync) {
          app->slider_value = val;
          app->step = Step::SyncValue;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveSliderApp::Step next) {
  LiveSliderApp::current->step = next;
  LiveSliderApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_slider_events_quantize_disabled_and_child_swaps() {
  LiveSliderApp::events.clear();
  RCTNvMacComponentView *v = make_slider_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveSliderApp::get_interface surfaceId:95u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  NSSlider *slider = (NSSlider *)[v nativeViewForNodeId:LiveSliderApp::kSlider];
  EXPECT([slider isKindOfClass:[NSSlider class]]);
  EXPECT(std::abs(slider.doubleValue - 20.0) < 1e-4);
  EXPECT(LiveSliderApp::events.empty());

  // 1. User action with raw 43.2 quantizes to step=5 -> 45.0, dispatches Change + Commit with exact f32 bits.
  slider.doubleValue = 43.2;
  EXPECT([slider sendAction:slider.action to:slider.target]);
  EXPECT(std::abs(slider.doubleValue - 45.0) < 1e-4);
  EXPECT(LiveSliderApp::events.size() == 2u);
  if (LiveSliderApp::events.size() == 2u) {
    EXPECT(LiveSliderApp::events[0].node_id == LiveSliderApp::kSlider);
    EXPECT(LiveSliderApp::events[0].event_id == NV_SLIDER_EVENT_CHANGE);
    EXPECT(std::abs(LiveSliderApp::events[0].value - 45.0f) < 1e-4f);
    EXPECT(LiveSliderApp::events[1].node_id == LiveSliderApp::kSlider);
    EXPECT(LiveSliderApp::events[1].event_id == NV_SLIDER_EVENT_COMMIT);
    EXPECT(std::abs(LiveSliderApp::events[1].value - 45.0f) < 1e-4f);
  }

  // 1b. Rejected controlled drag snaps NSSlider.doubleValue back to controlledValue with zero recursion.
  LiveSliderApp::current->auto_sync = false;
  LiveSliderApp::events.clear();
  slider.doubleValue = 80.0;
  EXPECT([slider sendAction:slider.action to:slider.target]);
  EXPECT(std::abs(slider.doubleValue - 45.0) < 1e-4);
  EXPECT(LiveSliderApp::events.size() == 2u);

  // 1c. Live drag events (LeftMouseDown, LeftMouseDragged) dispatch Change ONLY; LeftMouseUp &
  // stale MouseMoved (VoiceOver/a11y) dispatch Change + Commit.
  auto set_current_event = [&](NSEventType type) {
    NSEvent *ev = [NSEvent mouseEventWithType:type location:NSMakePoint(10.0, 10.0) modifierFlags:0
                                    timestamp:1.0 windowNumber:window.windowNumber context:nil
                                  eventNumber:1 clickCount:1 pressure:1.0f];
    [NSApp postEvent:ev atStart:YES];
    (void)[NSApp nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate distantPast]
                                inMode:NSDefaultRunLoopMode dequeue:YES];
  };
  LiveSliderApp::current->auto_sync = true;
  LiveSliderApp::events.clear();
  set_current_event(NSEventTypeLeftMouseDown);
  slider.doubleValue = 55.0;
  EXPECT([slider sendAction:slider.action to:slider.target]);
  EXPECT(LiveSliderApp::events.size() == 1u && LiveSliderApp::events[0].event_id == NV_SLIDER_EVENT_CHANGE);

  set_current_event(NSEventTypeLeftMouseDragged);
  slider.doubleValue = 60.0;
  EXPECT([slider sendAction:slider.action to:slider.target]);
  EXPECT(LiveSliderApp::events.size() == 2u && LiveSliderApp::events[1].event_id == NV_SLIDER_EVENT_CHANGE);

  set_current_event(NSEventTypeLeftMouseUp);
  slider.doubleValue = 65.0;
  EXPECT([slider sendAction:slider.action to:slider.target]);
  EXPECT(LiveSliderApp::events.size() == 4u &&
         LiveSliderApp::events[2].event_id == NV_SLIDER_EVENT_CHANGE &&
         LiveSliderApp::events[3].event_id == NV_SLIDER_EVENT_COMMIT);

  set_current_event(NSEventTypeMouseMoved);  // Stale MouseMoved during VoiceOver/a11y increment
  slider.doubleValue = 75.0;
  EXPECT([slider sendAction:slider.action to:slider.target]);
  EXPECT(LiveSliderApp::events.size() == 6u &&
         LiveSliderApp::events[4].event_id == NV_SLIDER_EVENT_CHANGE &&
         LiveSliderApp::events[5].event_id == NV_SLIDER_EVENT_COMMIT);

  // 1d. Non-dividing step=3 on [0, 10] reaches max=10.
  LiveSliderApp::events.clear();
  NSSlider *nd = (NSSlider *)[v nativeViewForNodeId:LiveSliderApp::kNonDividing];
  EXPECT([nd isKindOfClass:[NSSlider class]]);
  nd.doubleValue = 10.0;
  EXPECT([nd sendAction:nd.action to:nd.target]);
  EXPECT(LiveSliderApp::events.size() == 2u && std::abs(LiveSliderApp::events[0].value - 10.0f) < 1e-4f);

  // 1e. Host-level dispatchTableEvent: is blocked for ancestor-disabled child slider.
  LiveSliderApp::events.clear();
  const uint32_t raw_bits = f32_bits(50.0f);
  [v.nvHost dispatchTableEvent:NV_SLIDER_EVENT_CHANGE
                      forTable:NV_TABLE_SLIDER_KEY
                        nodeId:LiveSliderApp::kAncestorDisabledChild
                         flags:0u
                       payload:&raw_bits
                  payloadCount:1u
                         bytes:nil];
  EXPECT(LiveSliderApp::events.empty());

  // 2. Programmatic value sync updates NSSlider without firing recursive events.
  LiveSliderApp::events.clear();
  LiveSliderApp::current->slider_value = 70.0f;
  step_live_app(v, LiveSliderApp::Step::SyncValue);
  EXPECT(std::abs(slider.doubleValue - 70.0) < 1e-4);
  EXPECT(LiveSliderApp::events.empty());

  // 3. Disabled guard blocks action dispatch.
  step_live_app(v, LiveSliderApp::Step::DisableSlider);
  EXPECT(!slider.enabled);
  slider.doubleValue = 90.0;
  (void)[slider sendAction:slider.action to:slider.target];
  EXPECT(LiveSliderApp::events.empty());

  NSSlider *disabled = (NSSlider *)[v nativeViewForNodeId:LiveSliderApp::kDisabled];
  EXPECT([disabled isKindOfClass:[NSSlider class]]);
  EXPECT(!disabled.enabled);
  disabled.doubleValue = 80.0;
  (void)[disabled sendAction:disabled.action to:disabled.target];
  EXPECT(LiveSliderApp::events.empty());

  // 4. Clearing label clears stale accessibilityLabel.
  EXPECT([slider.accessibilityLabel isEqualToString:@"Volume"]);
  step_live_app(v, LiveSliderApp::Step::EnableAndClearLabel);
  EXPECT(slider.enabled);
  EXPECT(slider.accessibilityLabel == nil);

  // 5. Visual children guard + dynamic child removal and display:none swap.
  NSView *composite = [v nativeViewForNodeId:LiveSliderApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSSlider class]]);
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilitySliderRole]);

  step_live_app(v, LiveSliderApp::Step::RemoveCompositeChild);
  EXPECT([[v nativeViewForNodeId:LiveSliderApp::kComposite] isKindOfClass:[NSSlider class]]);

  EXPECT([[v nativeViewForNodeId:LiveSliderApp::kHiddenChildSlider] isKindOfClass:[NSSlider class]]);
  step_live_app(v, LiveSliderApp::Step::ShowHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveSliderApp::kHiddenChildSlider] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveSliderApp::Step::RehideHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveSliderApp::kHiddenChildSlider] isKindOfClass:[NSSlider class]]);

  // 6. Clean teardown detaches target/action with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(slider.target == nil);
  EXPECT(slider.action == nullptr);
  window.contentView = nil;
}

struct FluidApp {
  static constexpr uint32_t kTickedDefault = 2u;
  static constexpr uint32_t kFluid = 3u;

  static inline FluidApp *current = nullptr;
  static inline std::vector<RecordedSliderEvent> events;

  bool dirty = true;
  bool initialized = false;
  bool swap_to_default = false;
  bool disable_fluid = false;
  uint32_t default_ticks = 5u;
  float fluid_val = 50.0f;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new FluidApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<FluidApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }
  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<FluidApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    if (!app->initialized) {
      app->initialized = true;
      declare_tables_with_slider(b);
      b.create_nodes({1u, kTickedDefault, kFluid});

      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> def_row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), def_row.begin());
      def_row[NV_TABLE_SLIDER_EVENTS_WORD] =
          NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT | NV_SLIDER_EVENT_SET_STRETCH;
      const uint32_t dm = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                          set_field(def_row, NV_TABLE_SLIDER_VALUE, f32_bits(25.0f)) |
                          set_field(def_row, NV_TABLE_SLIDER_MIN, f32_bits(0.0f)) |
                          set_field(def_row, NV_TABLE_SLIDER_MAX, f32_bits(100.0f)) |
                          set_field(def_row, NV_TABLE_SLIDER_TICK_COUNT, 5u) |
                          set_field(def_row, NV_TABLE_SLIDER_SNAP_TO_TICKS, 1u);
      b.patch(kSliderSlot, kTickedDefault, dm, def_row);

      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> fl_row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), fl_row.begin());
      fl_row[NV_TABLE_SLIDER_EVENTS_WORD] =
          NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT | NV_SLIDER_EVENT_SET_STRETCH;
      const uint32_t fm = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                          set_field(fl_row, NV_TABLE_SLIDER_VALUE, f32_bits(app->fluid_val)) |
                          set_field(fl_row, NV_TABLE_SLIDER_MIN, f32_bits(0.0f)) |
                          set_field(fl_row, NV_TABLE_SLIDER_MAX, f32_bits(100.0f)) |
                          set_field(fl_row, NV_TABLE_SLIDER_STYLE, NV_SLIDER_STYLE_FLUID) |
                          set_field(fl_row, NV_TABLE_SLIDER_NEUTRAL_VALUE, f32_bits(50.0f)) |
                          set_field(fl_row, NV_TABLE_SLIDER_TICK_COUNT, 5u) |
                          set_field(fl_row, NV_TABLE_SLIDER_SNAP_TO_TICKS, 1u) |
                          set_field(fl_row, NV_TABLE_SLIDER_TINT, 0xFF5A901Eu);
      b.patch(kSliderSlot, kFluid, fm, fl_row);
      b.set_string(kSliderSlot, kFluid, NV_TABLE_SLIDER_LABEL.word, "Balance");
      b.set_children(1u, {kTickedDefault, kFluid});
    } else {
      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> def_row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), def_row.begin());
      def_row[NV_TABLE_SLIDER_EVENTS_WORD] =
          NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT | NV_SLIDER_EVENT_SET_STRETCH;
      const uint32_t dm = (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
                          set_field(def_row, NV_TABLE_SLIDER_VALUE, f32_bits(25.0f)) |
                          set_field(def_row, NV_TABLE_SLIDER_TICK_COUNT, app->default_ticks) |
                          set_field(def_row, NV_TABLE_SLIDER_SNAP_TO_TICKS, 1u);
      b.patch(kSliderSlot, kTickedDefault, dm, def_row);

      std::array<uint32_t, NV_TABLE_SLIDER_WORDS> fl_row{};
      std::copy(std::begin(NV_TABLE_SLIDER_DEFAULTS), std::end(NV_TABLE_SLIDER_DEFAULTS), fl_row.begin());
      fl_row[NV_TABLE_SLIDER_EVENTS_WORD] =
          NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT | NV_SLIDER_EVENT_SET_STRETCH;
      const uint32_t fm =
          (1u << NV_TABLE_SLIDER_EVENTS_WORD) |
          set_field(fl_row, NV_TABLE_SLIDER_VALUE, f32_bits(app->fluid_val)) |
          set_field(fl_row, NV_TABLE_SLIDER_DISABLED, app->disable_fluid ? 1u : 0u) |
          set_field(fl_row, NV_TABLE_SLIDER_STYLE, app->swap_to_default ? NV_SLIDER_STYLE_DEFAULT : NV_SLIDER_STYLE_FLUID) |
          set_field(fl_row, NV_TABLE_SLIDER_NEUTRAL_VALUE, f32_bits(50.0f)) |
          set_field(fl_row, NV_TABLE_SLIDER_TICK_COUNT, 5u) |
          set_field(fl_row, NV_TABLE_SLIDER_SNAP_TO_TICKS, 1u);
      b.patch(kSliderSlot, kFluid, fm, fl_row);
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }
  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<FluidApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_SLIDER_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        const float val = bits_f32(ev.payload[0]);
        events.push_back(RecordedSliderEvent{nid, ev.event, val});
        if (nid == kFluid && ev.event == NV_SLIDER_EVENT_COMMIT) {
          app->fluid_val = val;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void test_fluid_slider_ticks_neutral_stretch_and_style_swap() {

  FluidApp::events.clear();
  RCTNvMacComponentView *v = make_slider_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 200.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 200.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&FluidApp::get_interface surfaceId:96u]);
  [v.nvHost updateSurfaceWidth:320.0f height:200.0f scaleFactor:1.0f];

  // 1. Default NSSlider gets numberOfTickMarks & allowsTickMarkValuesOnly and snaps to ticks.
  NSSlider *ticked = (NSSlider *)[v nativeViewForNodeId:FluidApp::kTickedDefault];
  EXPECT([ticked isKindOfClass:[NSSlider class]]);
  EXPECT(ticked.numberOfTickMarks == 5);
  EXPECT(ticked.allowsTickMarkValuesOnly == YES);
  ticked.doubleValue = 63.0;
  EXPECT([ticked sendAction:ticked.action to:ticked.target]);
  EXPECT(FluidApp::events.size() == 2u && std::abs(FluidApp::events[0].value - 75.0f) < 1e-4f);

  // 2. Fluid style mounts real NSSlider (NvMacSlider + NvMacSliderCell) with neutral_value,
  // ticks, a11y, and edge-to-edge drag stretch.
  NSView *fluidRaw = [v nativeViewForNodeId:FluidApp::kFluid];
  EXPECT([fluidRaw isKindOfClass:[NSSlider class]]);
  EXPECT([fluidRaw isKindOfClass:[NvMacSlider class]]);
  NvMacSlider *fluid = (NvMacSlider *)fluidRaw;
  EXPECT([fluid.cell isKindOfClass:[NvMacSliderCell class]]);
  NvMacSliderCell *fluidCell = (NvMacSliderCell *)fluid.cell;
  fluid.frame = NSMakeRect(20.0, 20.0, 160.0, 28.0);
  EXPECT(fluid.nvFluid == YES);
  EXPECT(fluid.nvHasNeutralValue == YES && std::abs(fluid.nvNeutralValue - 50.0f) < 1e-4f);
  EXPECT(fluid.nvFluidTickCount == 5u && fluid.nvFluidSnapToTicks == YES);
  EXPECT(fluid.numberOfTickMarks == 0);
  EXPECT([fluid.accessibilityRole isEqualToString:NSAccessibilitySliderRole]);
  EXPECT([fluid.accessibilityLabel isEqualToString:@"Balance"]);

  // Drag past max (+20px overscroll past fluid.bounds.size.width) via NvMacSliderCell tracking,
  // then release.
  FluidApp::events.clear();
  const CGFloat fw = fluid.bounds.size.width;
  const CGFloat fh = fluid.bounds.size.height;
  EXPECT(fw > 0.0 && fh > 0.0);
  [fluid display];
  EXPECT(fluid.subviews.count == 0u);
  const NSRect barRect = [fluidCell barRectFlipped:fluid.isFlipped];
  EXPECT(std::abs(barRect.size.width - fw) < 1e-3);
  EXPECT(fluidCell.knobThickness == 0.0);

  EXPECT([fluidCell startTrackingAt:NSMakePoint(fw * 0.5, fh * 0.5) inView:fluid]);
  EXPECT([fluidCell continueTracking:NSMakePoint(fw * 0.5, fh * 0.5)
                                  at:NSMakePoint(fw + 20.0, fh * 0.5)
                              inView:fluid]);
  EXPECT(fluid.layer != nil && !CATransform3DIsIdentity(fluid.layer.transform));
  [fluidCell stopTracking:NSMakePoint(fw + 20.0, fh * 0.5)
                       at:NSMakePoint(fw + 20.0, fh * 0.5)
                   inView:fluid
                mouseIsUp:YES];

  bool sawPosStretch = false;
  bool sawZeroStretch = false;
  bool sawCommitMax = false;
  for (const auto &e : FluidApp::events) {
    if (e.node_id == FluidApp::kFluid && e.event_id == NV_SLIDER_EVENT_STRETCH) {
      if (e.value > 0.0f && e.value < nv::slider::policy_fluid_stretch_limit_px()) sawPosStretch = true;
      if (std::abs(e.value) < 1e-5f) sawZeroStretch = true;
    }
    if (e.node_id == FluidApp::kFluid && e.event_id == NV_SLIDER_EVENT_COMMIT && std::abs(e.value - 100.0f) < 1e-4f) {
      sawCommitMax = true;
    }
  }
  EXPECT(sawPosStretch);
  EXPECT(sawZeroStretch);
  EXPECT(sawCommitMax);

  // Accessibility decrement snaps from 100 -> 75.
  FluidApp::events.clear();
  EXPECT([fluid accessibilityPerformDecrement]);
  EXPECT(FluidApp::events.size() == 2u && std::abs(FluidApp::events[0].value - 75.0f) < 1e-4f);

  // 2b. Mid-drag layer transform + disabling mid-drag emits Stretch(0.0f) settle instead of
  // dropping it, and tick_count=65535 caps to 128.
  fluid.frame = NSMakeRect(20.0, 20.0, 160.0, 28.0);
  FluidApp::events.clear();
  EXPECT([fluidCell startTrackingAt:NSMakePoint(fw * 0.5, fh * 0.5) inView:fluid]);
  EXPECT([fluidCell continueTracking:NSMakePoint(fw * 0.5, fh * 0.5)
                                  at:NSMakePoint(fw + 20.0, fh * 0.5)
                              inView:fluid]);
  EXPECT(fluid.layer != nil && !CATransform3DIsIdentity(fluid.layer.transform));
  EXPECT(fluid.currentStretchPx > 0.0f);
  FluidApp::current->disable_fluid = true;
  FluidApp::current->default_ticks = 65535u;
  FluidApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"disable_mid_drag" onNodeId:1u];
  __block bool mainQDrained = false;
  dispatch_async(dispatch_get_main_queue(), ^{ mainQDrained = true; });
  for (int i = 0; i < 20 && !mainQDrained; ++i) {
    CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.005, false);
  }
  bool sawDisableZeroStretch = false;
  for (const auto &e : FluidApp::events) {
    if (e.node_id == FluidApp::kFluid && e.event_id == NV_SLIDER_EVENT_STRETCH && std::abs(e.value) < 1e-5f) {
      sawDisableZeroStretch = true;
    }
  }
  EXPECT(sawDisableZeroStretch);
  EXPECT(ticked.numberOfTickMarks == static_cast<NSInteger>(NV_SLIDER_MAX_RENDERED_TICKS));

  // 3. Dynamic style swap Fluid -> Default keeps the same NSSlider instance with nvFluid == NO.
  FluidApp::current->disable_fluid = false;
  FluidApp::current->swap_to_default = true;
  FluidApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"swap" onNodeId:1u];
  NSView *afterSwap = [v nativeViewForNodeId:FluidApp::kFluid];
  EXPECT(afterSwap == fluid);
  EXPECT([afterSwap isKindOfClass:[NSSlider class]]);
  EXPECT(fluid.nvFluid == NO);

  [v.nvHost clearNativeNodeViews];
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_native_slider_props_vertical_opacity_focusable_and_a11y();
    test_live_slider_events_quantize_disabled_and_child_swaps();
    test_fluid_slider_ticks_neutral_stretch_and_style_swap();
    std::printf("apple_slider_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
