// Standalone Apple (`nv::stepper_apple`) plugin verification:
// - Real `NSStepper` mounted for standalone `nv.stepper` using virtual step-delta capture
//   (`[-1, 0, +1]` around `0`), grid-aligned `f64` math matching Rust `step_stepper_value`,
//   inverted bounds swap, non-positive step fallback, empty-range & `|min| >= 2^53` (`1e20f`)
//   disablement, `disabled` (table + `Interaction.disabled` + ancestor subtree), `focusable == false`,
//   `NvNativePointerView` (including hidden & detached guards), RTL layout direction, and accessibility.
// - `measure_leaf` returns non-zero box and returns `false` when `NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN` is set.
// - Programmatic updates suppress callbacks (zero spurious events).
// - User step dispatches BOTH `NV_STEPPER_EVENT_CHANGE` and `NV_STEPPER_EVENT_COMMIT` on
//   `NV_TABLE_STEPPER_KEY` with IEEE-754 `f32` bits in `payload[0]`; decimal grid regression
//   (`0.0..=1.0, step=0.1`, `0.1..=0.7` from `0.6`, `0.0..=1.0, step=0.3` from `0.9`) reaches exact
//   boundaries before wrapping.
// - Synchronous self-destruction inside dispatch leaves zero ARC UAF (`strongSelf` pin); dynamic
//   visual-children swaps toggle `NvAppleContainerView` <-> `NSStepper`.

#import <nv/macos_shell/testing/harness.hpp>
#import <nv/stepper/apple/plugin.h>
#include <nv/stepper/state.hpp>

#include <nv/stepper/nv_stepper_tables.generated.h>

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

constexpr uint8_t kStepperSlot = 30u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }
float bits_f32(uint32_t w) noexcept { return std::bit_cast<float>(w); }

void declare_tables_with_stepper(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_STEPPER_KEY},
      Key64{NV_TABLE_STEPPER_SCHEMA_HASH},
      kStepperSlot,
      NV_TABLE_STEPPER_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_STEPPER_FLAGS),
      NV_TABLE_STEPPER_DEFAULTS,
      NV_TABLE_STEPPER_WORD_EFFECTS,
      NV_TABLE_STEPPER_STR_WORDS,
      NV_TABLE_STEPPER_RESOURCE_WORDS,
      NV_TABLE_STEPPER_NAME,
      static_cast<uint8_t>(NV_TABLE_STEPPER_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_stepper_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::stepper::apple::make_stepper_view_component()];
  return v;
}

void test_grid_aligned_step_math_regressions() {
  using nv::stepper::step_stepper_value;

  // 0.0..=1.0, step=0.1, wraps=true: 10 steps up hits exact 1.0, next step wraps to 0.0.
  float v = 0.0f;
  for (int i = 0; i < 10; ++i) {
    const auto next = step_stepper_value(v, 0.0f, 1.0f, 0.1f, true, 1);
    EXPECT(next.has_value());
    if (next) v = *next;
  }
  EXPECT(v == 1.0f);
  const auto wrapped_up = step_stepper_value(v, 0.0f, 1.0f, 0.1f, true, 1);
  EXPECT(wrapped_up.has_value() && *wrapped_up == 0.0f);

  // 10 steps down from 1.0 hits exact 0.0, next step wraps to 1.0.
  v = 1.0f;
  for (int i = 0; i < 10; ++i) {
    const auto next = step_stepper_value(v, 0.0f, 1.0f, 0.1f, true, -1);
    EXPECT(next.has_value());
    if (next) v = *next;
  }
  EXPECT(v == 0.0f);
  const auto wrapped_down = step_stepper_value(v, 0.0f, 1.0f, 0.1f, true, -1);
  EXPECT(wrapped_down.has_value() && *wrapped_down == 1.0f);

  // 0.1..=0.7, step=0.1, wraps=true from 0.6 hits exact 0.7 (reach-boundary-before-wrap).
  const auto s07 = step_stepper_value(0.6f, 0.1f, 0.7f, 0.1f, true, 1);
  EXPECT(s07.has_value() && *s07 == 0.7f);

  // 0.0..=1.0, step=0.3, wraps=true from 0.9 hits exact 1.0 before wrapping.
  const auto s10 = step_stepper_value(0.9f, 0.0f, 1.0f, 0.3f, true, 1);
  EXPECT(s10.has_value() && *s10 == 1.0f);

  // Large equal bounds (min = max = 1e20f) never step.
  EXPECT(!step_stepper_value(1e20f, 1e20f, 1e20f, 1.0f, true, 1).has_value());
}

void test_measure_leaf_and_props() {
  auto comp = nv::stepper::apple::make_stepper_view_component();
  EXPECT(comp->has_leaf_measurer());
  NvLeafMeasureInput in{};
  in.known_width = NAN;
  in.known_height = NAN;
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  float w = 0.0f, h = 0.0f;
  EXPECT(comp->measure_leaf(in, w, h));
  EXPECT(w > 0.0f && h > 0.0f);

  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  EXPECT(!comp->measure_leaf(in, w, h));

  Nv02FrameBuilder b(1u);
  declare_tables_with_stepper(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u});

  // Node 2: value=5, min=1, max=10, step=0.5, wraps=true, focusable=false, label="Copies".
  {
    std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(5.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(1.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(10.0f)) |
                       set_field(row, NV_TABLE_STEPPER_STEP, f32_bits(0.5f)) |
                       set_field(row, NV_TABLE_STEPPER_WRAPS, 1u);
    b.patch(kStepperSlot, 2u, m, row);
    b.set_string(kStepperSlot, 2u, NV_TABLE_STEPPER_LABEL.word, "Copies");

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: inverted bounds (min=20, max=5), non-positive step (-2 -> 1.0), disabled=true.
  {
    std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(100.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(20.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(5.0f)) |
                       set_field(row, NV_TABLE_STEPPER_STEP, f32_bits(-2.0f)) |
                       set_field(row, NV_TABLE_STEPPER_DISABLED, 1u);
    b.patch(kStepperSlot, 3u, m, row);
  }

  // Node 4 (disabled ancestor) -> Node 5 (child stepper).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
    b.patch(kStepperSlot, 5u, set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(3.0f)), row);
    b.set_children(4u, {5u});
  }

  // Node 6: empty range (min == max == 1e20f) -> disabled with safe virtual bounds; RTL.
  {
    std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(1e20f)) |
                       set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(1e20f)) |
                       set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(1e20f));
    b.patch(kStepperSlot, 6u, m, row);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 6u,
            set_field(lay, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL), lay);
  }

  // Node 7: at min boundary (value=0, min=0, max=10, wraps=false) -> virtual range [0, 1].
  {
    std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(0.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(0.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(10.0f));
    b.patch(kStepperSlot, 7u, m, row);
  }

  // Node 8: at max boundary (value=10, min=0, max=10, wraps=false) -> virtual range [-1, 0].
  {
    std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(10.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(0.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(10.0f));
    b.patch(kStepperSlot, 8u, m, row);
  }

  b.set_children(1u, {2u, 3u, 4u, 6u, 7u, 8u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_stepper_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSStepper *s2 = (NSStepper *)[v nativeViewForNodeId:2u];
  EXPECT([s2 isKindOfClass:[NSStepper class]]);
  EXPECT([s2 conformsToProtocol:@protocol(NvNativePointerView)]);
  EXPECT([(id<NvNativePointerView>)s2 nvOwnsNativePointer] == YES);
  s2.hidden = YES;
  EXPECT([(id<NvNativePointerView>)s2 nvOwnsNativePointer] == NO);
  s2.hidden = NO;
  EXPECT([(id<NvNativePointerView>)s2 nvOwnsNativePointer] == YES);
  EXPECT(s2.minValue == -1.0 && s2.maxValue == 1.0 && s2.increment == 1.0 && s2.valueWraps == NO && s2.doubleValue == 0.0);
  EXPECT(s2.enabled == YES);
  EXPECT(s2.refusesFirstResponder == YES);
  EXPECT([s2.accessibilityLabel isEqualToString:@"Copies"]);
  EXPECT([s2.accessibilityMinValue isEqual:@(1.0)]);
  EXPECT([s2.accessibilityMaxValue isEqual:@(10.0)]);
  EXPECT([s2.accessibilityValue isEqual:@(5.0)]);

  NSStepper *s3 = (NSStepper *)[v nativeViewForNodeId:3u];
  EXPECT([s3 isKindOfClass:[NSStepper class]] && s3.enabled == NO);
  EXPECT([(id<NvNativePointerView>)s3 nvOwnsNativePointer] == NO);
  EXPECT([s3.accessibilityMinValue isEqual:@(5.0)] && [s3.accessibilityMaxValue isEqual:@(20.0)] &&
         [s3.accessibilityValue isEqual:@(20.0)]);

  NSStepper *s5 = (NSStepper *)[v nativeViewForNodeId:5u];
  EXPECT([s5 isKindOfClass:[NSStepper class]] && s5.enabled == NO);

  NSStepper *s6 = (NSStepper *)[v nativeViewForNodeId:6u];
  EXPECT([s6 isKindOfClass:[NSStepper class]] && s6.enabled == NO);
  EXPECT(s6.minValue == 0.0 && s6.maxValue == 0.0 && s6.doubleValue == 0.0);
  EXPECT(s6.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);

  NSStepper *s7 = (NSStepper *)[v nativeViewForNodeId:7u];
  EXPECT([s7 isKindOfClass:[NSStepper class]] && s7.minValue == 0.0 && s7.maxValue == 1.0 && s7.doubleValue == 0.0);

  NSStepper *s8 = (NSStepper *)[v nativeViewForNodeId:8u];
  EXPECT([s8 isKindOfClass:[NSStepper class]] && s8.minValue == -1.0 && s8.maxValue == 0.0 && s8.doubleValue == 0.0);
}

struct RecordedStepperEvent {
  uint32_t node_id;
  uint32_t event_id;
  float value;
};

struct LiveStepperApp {
  static constexpr uint32_t kStepper = 2u;
  static constexpr uint32_t kComposite = 3u;
  static constexpr uint32_t kCompositeChild = 4u;
  static constexpr uint32_t kSelfDestruct = 5u;

  enum class Step : uint8_t { Initial = 0, SyncValue, DisableStepper, RemoveSelfDestruct, RemoveChild };

  static inline LiveStepperApp *current = nullptr;
  static inline std::vector<RecordedStepperEvent> events;

  bool dirty = true;
  bool auto_sync = true;
  float value = 0.0f;
  float min_val = 0.0f;
  float max_val = 1.0f;
  float step_val = 0.1f;
  bool wraps = true;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveStepperApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveStepperApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveStepperApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    if (app->step == Step::Initial) {
      declare_tables_with_stepper(b);
      b.create_nodes({1u, kStepper, kComposite, kCompositeChild, kSelfDestruct});
      std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
      row[NV_TABLE_STEPPER_EVENTS_WORD] = NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_STEPPER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(app->value)) |
                         set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(app->min_val)) |
                         set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(app->max_val)) |
                         set_field(row, NV_TABLE_STEPPER_STEP, f32_bits(app->step_val)) |
                         set_field(row, NV_TABLE_STEPPER_WRAPS, app->wraps ? 1u : 0u);
      b.patch(kStepperSlot, kStepper, m, row);
      b.patch(kStepperSlot, kComposite, m, row);
      b.set_children(kComposite, {kCompositeChild});
      b.patch(kStepperSlot, kSelfDestruct, m, row);
      b.set_children(1u, {kStepper, kComposite, kSelfDestruct});
    } else if (app->step == Step::SyncValue) {
      std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
      row[NV_TABLE_STEPPER_EVENTS_WORD] = NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_STEPPER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(app->value)) |
                         set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(app->min_val)) |
                         set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(app->max_val)) |
                         set_field(row, NV_TABLE_STEPPER_STEP, f32_bits(app->step_val)) |
                         set_field(row, NV_TABLE_STEPPER_WRAPS, app->wraps ? 1u : 0u);
      b.patch(kStepperSlot, kStepper, m, row);
    } else if (app->step == Step::DisableStepper) {
      std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
      row[NV_TABLE_STEPPER_EVENTS_WORD] = NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_STEPPER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(app->value)) |
                         set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(app->min_val)) |
                         set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(app->max_val)) |
                         set_field(row, NV_TABLE_STEPPER_STEP, f32_bits(app->step_val)) |
                         set_field(row, NV_TABLE_STEPPER_DISABLED, 1u);
      b.patch(kStepperSlot, kStepper, m, row);
    } else if (app->step == Step::RemoveSelfDestruct) {
      b.set_children(1u, {kStepper, kComposite}).remove_nodes({kSelfDestruct});
    } else if (app->step == Step::RemoveChild) {
      b.set_children(kComposite, {}).remove_nodes({kCompositeChild});
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<LiveStepperApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_STEPPER_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        const float val = bits_f32(ev.payload[0]);
        events.push_back(RecordedStepperEvent{nid, ev.event, val});
        if (nid == kStepper && ev.event == NV_STEPPER_EVENT_CHANGE && app->auto_sync) {
          app->value = val;
          app->step = Step::SyncValue;
          app->dirty = true;
        } else if (nid == kSelfDestruct && ev.event == NV_STEPPER_EVENT_CHANGE) {
          app->step = Step::RemoveSelfDestruct;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveStepperApp::Step next) {
  LiveStepperApp::current->step = next;
  LiveStepperApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_events_grid_wrapping_and_teardown() {
  LiveStepperApp::events.clear();
  RCTNvMacComponentView *v = make_stepper_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveStepperApp::get_interface surfaceId:102u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  NSStepper *stepper = (NSStepper *)[v nativeViewForNodeId:LiveStepperApp::kStepper];
  EXPECT([stepper isKindOfClass:[NSStepper class]]);
  EXPECT(stepper.doubleValue == 0.0);
  EXPECT(LiveStepperApp::events.empty());

  // 1. 10 steps up from 0.0 (step=0.1, wraps=true) hits exact 1.0, each emitting Change+Commit and resetting to 0.
  for (int i = 0; i < 10; ++i) {
    LiveStepperApp::events.clear();
    stepper.doubleValue = 1.0;
    EXPECT([stepper sendAction:stepper.action to:stepper.target]);
    EXPECT(stepper.doubleValue == 0.0);
    EXPECT(LiveStepperApp::events.size() == 2u);
    if (LiveStepperApp::events.size() == 2u) {
      EXPECT(LiveStepperApp::events[0].event_id == NV_STEPPER_EVENT_CHANGE);
      EXPECT(LiveStepperApp::events[1].event_id == NV_STEPPER_EVENT_COMMIT);
      EXPECT(LiveStepperApp::events[0].value == LiveStepperApp::events[1].value);
    }
  }
  EXPECT(LiveStepperApp::current->value == 1.0f);

  // 11th step up wraps to exact 0.0.
  LiveStepperApp::events.clear();
  stepper.doubleValue = 1.0;
  EXPECT([stepper sendAction:stepper.action to:stepper.target]);
  EXPECT(LiveStepperApp::current->value == 0.0f);

  // Zero-delta action emits ZERO spurious events.
  LiveStepperApp::events.clear();
  stepper.doubleValue = 0.0;
  EXPECT([stepper sendAction:stepper.action to:stepper.target]);
  EXPECT(LiveStepperApp::events.empty());

  // Programmatic value update emits ZERO spurious events.
  LiveStepperApp::current->value = 0.5f;
  step_live_app(v, LiveStepperApp::Step::SyncValue);
  EXPECT(stepper.doubleValue == 0.0);
  EXPECT(LiveStepperApp::events.empty());

  // Rejected controlled step keeps virtual value at 0.0 without mutating controlled value.
  LiveStepperApp::current->auto_sync = false;
  stepper.doubleValue = 1.0;
  EXPECT([stepper sendAction:stepper.action to:stepper.target]);
  EXPECT(LiveStepperApp::events.size() == 2u);
  EXPECT(stepper.doubleValue == 0.0);

  // Disabled stepper blocks action dispatch.
  LiveStepperApp::events.clear();
  step_live_app(v, LiveStepperApp::Step::DisableStepper);
  EXPECT(!stepper.enabled);
  stepper.doubleValue = 1.0;
  (void)[stepper sendAction:stepper.action to:stepper.target];
  EXPECT(LiveStepperApp::events.empty());

  // Synchronous self-destruction inside Change dispatch leaves zero ARC UAF (`strongSelf` pin).
  LiveStepperApp::events.clear();
  NSStepper *sd = (NSStepper *)[v nativeViewForNodeId:LiveStepperApp::kSelfDestruct];
  EXPECT([sd isKindOfClass:[NSStepper class]]);
  @autoreleasepool {
    sd.doubleValue = 1.0;
    EXPECT([sd sendAction:sd.action to:sd.target]);
  }
  EXPECT(LiveStepperApp::events.size() == 1u);
  EXPECT([v nativeViewForNodeId:LiveStepperApp::kSelfDestruct] == nil);
  EXPECT(sd.target == nil);
  EXPECT([(id<NvNativePointerView>)sd nvOwnsNativePointer] == NO);

  // Visual-children container swaps to real NSStepper when child removed.
  EXPECT([[v nativeViewForNodeId:LiveStepperApp::kComposite] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveStepperApp::Step::RemoveChild);
  EXPECT([[v nativeViewForNodeId:LiveStepperApp::kComposite] isKindOfClass:[NSStepper class]]);

  [v.nvHost clearNativeNodeViews];
  EXPECT(stepper.target == nil && stepper.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_grid_aligned_step_math_regressions();
    test_measure_leaf_and_props();
    test_live_events_grid_wrapping_and_teardown();
    std::printf("apple_stepper_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
