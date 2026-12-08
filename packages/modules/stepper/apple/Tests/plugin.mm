// Standalone Apple (`nv::stepper_apple`) plugin verification:
// - Real `NSStepper` mounted for standalone `nv.stepper` syncing `value`/`min`/`max`/`step`/`wraps`,
//   inverted bounds swap, non-positive step fallback, empty-range disablement, `disabled` (table +
//   `Interaction.disabled` + ancestor subtree), `focusable == false`, `NvNativePointerView`,
//   RTL layout direction, and accessibility.
// - `measure_leaf` returns non-zero box and returns `false` when `NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN` is set.
// - Programmatic updates suppress callbacks (zero spurious events).
// - User step dispatches BOTH `NV_STEPPER_EVENT_CHANGE` and `NV_STEPPER_EVENT_COMMIT` on
//   `NV_TABLE_STEPPER_KEY` with IEEE-754 `f32` bits in `payload[0]`; unchanged value emits zero events.
// - Rejected controlled step snaps back cleanly; synchronous self-destruction inside dispatch leaves
//   zero UAF; visual-children dynamic swaps toggle `NvAppleContainerView` <-> `NSStepper`.

#import <nv/macos_shell/testing/harness.hpp>
#import <nv/stepper/apple/plugin.h>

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
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u});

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

  // Node 6: empty range (min == max == 5) -> disabled even if row.disabled == false; RTL.
  {
    std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(5.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(5.0f)) |
                       set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(5.0f));
    b.patch(kStepperSlot, 6u, m, row);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 6u,
            set_field(lay, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL), lay);
  }

  b.set_children(1u, {2u, 3u, 4u, 6u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_stepper_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSStepper *s2 = (NSStepper *)[v nativeViewForNodeId:2u];
  EXPECT([s2 isKindOfClass:[NSStepper class]]);
  EXPECT([s2 conformsToProtocol:@protocol(NvNativePointerView)]);
  EXPECT([(id<NvNativePointerView>)s2 nvOwnsNativePointer] == YES);
  EXPECT(std::abs(s2.minValue - 1.0) < 1e-5);
  EXPECT(std::abs(s2.maxValue - 10.0) < 1e-5);
  EXPECT(std::abs(s2.increment - 0.5) < 1e-5);
  EXPECT(s2.valueWraps == YES);
  EXPECT(std::abs(s2.doubleValue - 5.0) < 1e-5);
  EXPECT(s2.enabled == YES);
  EXPECT(s2.refusesFirstResponder == YES);
  EXPECT([s2.accessibilityLabel isEqualToString:@"Copies"]);

  NSStepper *s3 = (NSStepper *)[v nativeViewForNodeId:3u];
  EXPECT([s3 isKindOfClass:[NSStepper class]]);
  EXPECT([(id<NvNativePointerView>)s3 nvOwnsNativePointer] == NO);
  EXPECT(std::abs(s3.minValue - 5.0) < 1e-5);
  EXPECT(std::abs(s3.maxValue - 20.0) < 1e-5);
  EXPECT(std::abs(s3.increment - 1.0) < 1e-5);
  EXPECT(std::abs(s3.doubleValue - 20.0) < 1e-5);
  EXPECT(s3.enabled == NO);

  NSStepper *s5 = (NSStepper *)[v nativeViewForNodeId:5u];
  EXPECT([s5 isKindOfClass:[NSStepper class]] && s5.enabled == NO);

  NSStepper *s6 = (NSStepper *)[v nativeViewForNodeId:6u];
  EXPECT([s6 isKindOfClass:[NSStepper class]] && s6.enabled == NO);
  EXPECT(s6.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);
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
  float value = 5.0f;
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
                         set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(0.0f)) |
                         set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(10.0f)) |
                         set_field(row, NV_TABLE_STEPPER_STEP, f32_bits(1.0f));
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
                         set_field(row, NV_TABLE_STEPPER_MIN, f32_bits(0.0f)) |
                         set_field(row, NV_TABLE_STEPPER_MAX, f32_bits(10.0f)) |
                         set_field(row, NV_TABLE_STEPPER_STEP, f32_bits(1.0f));
      b.patch(kStepperSlot, kStepper, m, row);
    } else if (app->step == Step::DisableStepper) {
      std::array<uint32_t, NV_TABLE_STEPPER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_STEPPER_DEFAULTS), std::end(NV_TABLE_STEPPER_DEFAULTS), row.begin());
      row[NV_TABLE_STEPPER_EVENTS_WORD] = NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT;
      const uint32_t m = (1u << NV_TABLE_STEPPER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_STEPPER_VALUE, f32_bits(app->value)) |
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

void test_live_events_snapback_and_teardown() {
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
  EXPECT(std::abs(stepper.doubleValue - 5.0) < 1e-5);
  EXPECT(LiveStepperApp::events.empty());

  // 1. Stepping to 6.0 emits Change(6.0) + Commit(6.0).
  stepper.doubleValue = 6.0;
  EXPECT([stepper sendAction:stepper.action to:stepper.target]);
  EXPECT(LiveStepperApp::events.size() == 2u);
  if (LiveStepperApp::events.size() == 2u) {
    EXPECT(LiveStepperApp::events[0].event_id == NV_STEPPER_EVENT_CHANGE);
    EXPECT(std::abs(LiveStepperApp::events[0].value - 6.0f) < 1e-5f);
    EXPECT(LiveStepperApp::events[1].event_id == NV_STEPPER_EVENT_COMMIT);
    EXPECT(std::abs(LiveStepperApp::events[1].value - 6.0f) < 1e-5f);
  }
  EXPECT(std::abs(stepper.doubleValue - 6.0) < 1e-5);

  // 2. Unchanged action emits ZERO spurious events.
  LiveStepperApp::events.clear();
  EXPECT([stepper sendAction:stepper.action to:stepper.target]);
  EXPECT(LiveStepperApp::events.empty());

  // 3. Programmatic value update emits ZERO spurious events.
  LiveStepperApp::current->value = 8.0f;
  step_live_app(v, LiveStepperApp::Step::SyncValue);
  EXPECT(std::abs(stepper.doubleValue - 8.0) < 1e-5);
  EXPECT(LiveStepperApp::events.empty());

  // 4. Rejected controlled step snaps back to 8.0.
  LiveStepperApp::current->auto_sync = false;
  stepper.doubleValue = 9.0;
  EXPECT([stepper sendAction:stepper.action to:stepper.target]);
  EXPECT(LiveStepperApp::events.size() == 2u);
  EXPECT(std::abs(stepper.doubleValue - 8.0) < 1e-5);

  // 5. Disabled stepper blocks action dispatch.
  LiveStepperApp::events.clear();
  step_live_app(v, LiveStepperApp::Step::DisableStepper);
  EXPECT(!stepper.enabled);
  stepper.doubleValue = 7.0;
  (void)[stepper sendAction:stepper.action to:stepper.target];
  EXPECT(LiveStepperApp::events.empty());

  // 6. Synchronous self-destruction inside Change dispatch leaves zero UAF (and skips Commit).
  LiveStepperApp::events.clear();
  NSStepper *sd = (NSStepper *)[v nativeViewForNodeId:LiveStepperApp::kSelfDestruct];
  EXPECT([sd isKindOfClass:[NSStepper class]]);
  sd.doubleValue = 6.0;
  EXPECT([sd sendAction:sd.action to:sd.target]);
  EXPECT(LiveStepperApp::events.size() == 1u);
  EXPECT([v nativeViewForNodeId:LiveStepperApp::kSelfDestruct] == nil);
  EXPECT(sd.target == nil);

  // 7. Visual-children container swaps to real NSStepper when child removed.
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
    test_measure_leaf_and_props();
    test_live_events_snapback_and_teardown();
    std::printf("apple_stepper_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
