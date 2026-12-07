// Standalone Apple (`nv::toggle_apple`) plugin verification:
// - Real `NSSwitch` mounted for standalone `nv.toggle` with checked/unchecked state, `disabled`
//   (both table and `Interaction.disabled`), `focusable = false` (`refusesFirstResponder`),
//   switch accessibility role/subrole/label/value/enabled, and non-doubled `Visual::opacity`.
// - Programmatic sync never fires recursive `Press`; live raw pointer release + `NSSwitch` action
//   dispatches a SINGLE `Press` (dedup via `consumeRawPointerRelease`).
// - Controlled switch snaps back if app does not flip `checked`, and flips cleanly when app updates.
// - Visual children guard: composite switch mounts `NvAppleContainerView`, dynamic child removal
//   and child `display: none` toggles swap `NvAppleContainerView` <-> `NSSwitch` cleanly.
// - Clean target detachment on teardown with zero UAF.

#import <nv/toggle/apple/plugin.h>
#import <nv/apple/node_press.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/toggle/nv_toggle_tables.generated.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <vector>

@interface NvAppleComponentHost (TogglePluginRawPointerTesting)
- (BOOL)_forwardMouseEvent:(NSEvent *)event;
@end

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kToggleSlot = 23u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

void declare_tables_with_toggle(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_TOGGLE_KEY},
      Key64{NV_TABLE_TOGGLE_SCHEMA_HASH},
      kToggleSlot,
      NV_TABLE_TOGGLE_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_TOGGLE_FLAGS),
      NV_TABLE_TOGGLE_DEFAULTS,
      NV_TABLE_TOGGLE_WORD_EFFECTS,
      NV_TABLE_TOGGLE_STR_WORDS,
      NV_TABLE_TOGGLE_RESOURCE_WORDS,
      NV_TABLE_TOGGLE_NAME,
      static_cast<uint8_t>(NV_TABLE_TOGGLE_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_toggle_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::toggle::apple::make_toggle_view_component()];
  return v;
}

void test_native_switch_props_opacity_focusable_and_accessibility() {
  Nv02FrameBuilder b(1u);
  declare_tables_with_toggle(b);
  b.create_nodes({1u, 2u, 3u, 4u});

  // Node 2: checked=true, label="Wi-Fi", opacity=0.75, focusable=false.
  {
    std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_TOGGLE_CHECKED, 1u);
    b.patch(kToggleSlot, 2u, m, row);
    b.set_string(kToggleSlot, 2u, NV_TABLE_TOGGLE_LABEL.word, "Wi-Fi");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: unchecked, table disabled=true, label="Airplane Mode".
  {
    std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_TOGGLE_DISABLED, 1u);
    b.patch(kToggleSlot, 3u, m, row);
    b.set_string(kToggleSlot, 3u, NV_TABLE_TOGGLE_LABEL.word, "Airplane Mode");
  }

  // Node 4: checked=true, core Interaction.disabled=true.
  {
    std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_TOGGLE_CHECKED, 1u);
    b.patch(kToggleSlot, 4u, m, row);
    b.set_string(kToggleSlot, 4u, NV_TABLE_TOGGLE_LABEL.word, "Bluetooth");

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
  }

  b.set_children(1u, {2u, 3u, 4u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_toggle_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSSwitch *s2 = (NSSwitch *)[v nativeViewForNodeId:2u];
  EXPECT([s2 isKindOfClass:[NSSwitch class]]);
  EXPECT(s2.state == NSControlStateValueOn);
  EXPECT(s2.enabled == YES);
  EXPECT(s2.refusesFirstResponder == YES);
  EXPECT(std::abs(s2.layer.opacity - 0.75f) < 0.02f);
  EXPECT(std::abs(s2.alphaValue - 1.0) < 0.01);  // opacity is never double-applied on alphaValue
  EXPECT([s2.accessibilityRole isEqualToString:NSAccessibilityCheckBoxRole]);
  EXPECT([s2.accessibilitySubrole isEqualToString:NSAccessibilitySwitchSubrole]);
  EXPECT([s2.accessibilityLabel isEqualToString:@"Wi-Fi"]);
  EXPECT([s2.accessibilityValue isEqual:@(1)]);
  EXPECT(s2.accessibilityEnabled == YES);

  NSSwitch *s3 = (NSSwitch *)[v nativeViewForNodeId:3u];
  EXPECT([s3 isKindOfClass:[NSSwitch class]]);
  EXPECT(s3.state == NSControlStateValueOff);
  EXPECT(s3.enabled == NO);
  EXPECT([s3.accessibilityLabel isEqualToString:@"Airplane Mode"]);
  EXPECT([s3.accessibilityValue isEqual:@(0)]);
  EXPECT(s3.accessibilityEnabled == NO);

  NSSwitch *s4 = (NSSwitch *)[v nativeViewForNodeId:4u];
  EXPECT([s4 isKindOfClass:[NSSwitch class]]);
  EXPECT(s4.state == NSControlStateValueOn);
  EXPECT(s4.enabled == NO);
  EXPECT(s4.accessibilityEnabled == NO);
}

struct LiveToggleApp {
  static constexpr uint32_t kSwitch = 2u;
  static constexpr uint32_t kDisabled = 3u;
  static constexpr uint32_t kComposite = 4u;
  static constexpr uint32_t kCompositeChild = 5u;
  static constexpr uint32_t kHiddenChildToggle = 6u;
  static constexpr uint32_t kHiddenChild = 7u;

  enum class Step : uint8_t {
    Initial = 0,
    SyncSwitchChecked,
    FlipCheckedAndDisable,
    EnableAndUncheck,
    ClearSwitchLabel,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
  };

  static inline LiveToggleApp *current = nullptr;
  static inline std::vector<uint32_t> pressed_nodes;

  bool dirty = true;
  bool auto_flip = true;
  bool switch_checked = false;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveToggleApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveToggleApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveToggleApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (app->step == Step::Initial) {
      declare_tables_with_toggle(b);
      b.create_nodes({1u, kSwitch, kDisabled, kComposite, kCompositeChild, kHiddenChildToggle, kHiddenChild});

      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> root_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), root_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), 1u,
              set_field(root_lay, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN), root_lay);

      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> sw_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), sw_lay.begin());
      const uint32_t slm = set_field(sw_lay, NV_TABLE_LAYOUT_WIDTH, f32_bits(60.0f)) |
                           set_field(sw_lay, NV_TABLE_LAYOUT_HEIGHT, f32_bits(32.0f));
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kSwitch, slm, sw_lay);

      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      inter[NV_TABLE_INTERACTION_EVENTS_WORD] =
          (1u << NV_INTERACTION_EVENT_POINTER_DOWN) | (1u << NV_INTERACTION_EVENT_POINTER_UP) |
          (1u << NV_INTERACTION_EVENT_PRESS);
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kSwitch,
              (1u << NV_TABLE_INTERACTION_EVENTS_WORD) | set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u), inter);

      std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
      b.patch(kToggleSlot, kSwitch, set_field(row, NV_TABLE_TOGGLE_CHECKED, app->switch_checked ? 1u : 0u), row);
      b.set_string(kToggleSlot, kSwitch, NV_TABLE_TOGGLE_LABEL.word, "Notifications");

      std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> dis = row;
      b.patch(kToggleSlot, kDisabled, set_field(dis, NV_TABLE_TOGGLE_DISABLED, 1u), dis);
      b.set_string(kToggleSlot, kDisabled, NV_TABLE_TOGGLE_LABEL.word, "Locked");

      b.patch(kToggleSlot, kComposite, 0u, row);
      b.set_string(kToggleSlot, kComposite, NV_TABLE_TOGGLE_LABEL.word, "Custom Switch");
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kToggleSlot, kHiddenChildToggle, 0u, row);
      b.set_string(kToggleSlot, kHiddenChildToggle, NV_TABLE_TOGGLE_LABEL.word, "Hidden Child Switch");
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(hidden_lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), hidden_lay);
      b.set_children(kHiddenChildToggle, {kHiddenChild});

      b.set_children(1u, {kSwitch, kDisabled, kComposite, kHiddenChildToggle});
    } else if (app->step == Step::SyncSwitchChecked) {
      std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
      b.patch(kToggleSlot, kSwitch, set_field(row, NV_TABLE_TOGGLE_CHECKED, app->switch_checked ? 1u : 0u), row);
      b.set_string(kToggleSlot, kSwitch, NV_TABLE_TOGGLE_LABEL.word, "Notifications");
    } else if (app->step == Step::FlipCheckedAndDisable) {
      std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
      const uint32_t m = set_field(row, NV_TABLE_TOGGLE_CHECKED, app->switch_checked ? 1u : 0u) |
                         set_field(row, NV_TABLE_TOGGLE_DISABLED, 1u);
      b.patch(kToggleSlot, kSwitch, m, row);
      b.set_string(kToggleSlot, kSwitch, NV_TABLE_TOGGLE_LABEL.word, "Notifications");
    } else if (app->step == Step::EnableAndUncheck) {
      app->switch_checked = false;
      std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
      const uint32_t m = set_field(row, NV_TABLE_TOGGLE_CHECKED, 0u) |
                         set_field(row, NV_TABLE_TOGGLE_DISABLED, 0u);
      b.patch(kToggleSlot, kSwitch, m, row);
      b.set_string(kToggleSlot, kSwitch, NV_TABLE_TOGGLE_LABEL.word, "Notifications");
    } else if (app->step == Step::ClearSwitchLabel) {
      std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), row.begin());
      b.patch(kToggleSlot, kSwitch, set_field(row, NV_TABLE_TOGGLE_CHECKED, app->switch_checked ? 1u : 0u), row);
      b.set_string(kToggleSlot, kSwitch, NV_TABLE_TOGGLE_LABEL.word, "");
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
    auto *app = static_cast<LiveToggleApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_INTERACTION && ev.event == NV_INTERACTION_EVENT_PRESS) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        pressed_nodes.push_back(nid);
        if (nid == kSwitch && app->auto_flip) {
          app->switch_checked = !app->switch_checked;
          app->step = Step::SyncSwitchChecked;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveToggleApp::Step next) {
  LiveToggleApp::current->step = next;
  LiveToggleApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_toggle_dedup_sync_guard_and_child_swaps() {
  LiveToggleApp::pressed_nodes.clear();
  RCTNvMacComponentView *v = make_toggle_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveToggleApp::get_interface surfaceId:92u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  LiveToggleApp::current->auto_flip = false;

  // 1. Live raw pointer click + NSSwitch action fires a SINGLE Press (never doubled).
  NSSwitch *sw = (NSSwitch *)[v nativeViewForNodeId:LiveToggleApp::kSwitch];
  EXPECT([sw isKindOfClass:[NSSwitch class]]);
  EXPECT(sw.state == NSControlStateValueOff);

  NSView *overlay = [v.nvHost overlayContainerView];
  const NSPoint click_pt = [overlay convertPoint:NSMakePoint(30.0, 16.0) toView:nil];
  NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:click_pt modifierFlags:0
                                    timestamp:1.0 windowNumber:window.windowNumber context:nil
                                  eventNumber:1 clickCount:1 pressure:1.0f];
  NSEvent *up = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:click_pt modifierFlags:0
                                  timestamp:1.05 windowNumber:window.windowNumber context:nil
                                eventNumber:1 clickCount:1 pressure:0.0f];
  (void)[v.nvHost _forwardMouseEvent:down];
  const BOOL swallowed = [v.nvHost _forwardMouseEvent:up];
  if (!swallowed) {
    [sw performClick:nil];  // AppKit target-action firing on the same release
  }
  EXPECT(LiveToggleApp::pressed_nodes.size() == 1u &&
         LiveToggleApp::pressed_nodes[0] == LiveToggleApp::kSwitch);
  // Controlled switch stays in sync with scene state when app did not flip `checked`.
  EXPECT(sw.state == NSControlStateValueOff);

  // After a runloop tick, programmatic/a11y performClick still dispatches cleanly once (auto_flip = false -> snaps back).
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
  [sw performClick:nil];
  EXPECT(LiveToggleApp::pressed_nodes.size() == 2u &&
         LiveToggleApp::pressed_nodes[1] == LiveToggleApp::kSwitch);
  EXPECT(sw.state == NSControlStateValueOff);

  // 1b. With auto_flip = true, activating switch toggles checked -> On and stays On cleanly.
  LiveToggleApp::current->auto_flip = true;
  [sw performClick:nil];
  EXPECT(LiveToggleApp::pressed_nodes.size() == 3u &&
         LiveToggleApp::pressed_nodes[2] == LiveToggleApp::kSwitch);
  EXPECT(sw.state == NSControlStateValueOn);
  EXPECT([sw.accessibilityValue isEqual:@(1)]);

  // 1c. Swipe / non-clicked POINTER_UP (press on switch, release off-node so core does NOT synthesize Press)
  // followed immediately by switch action fires exactly ONE Press (never swallowed by consumeRawPointerRelease).
  const NSPoint swipe_down_pt = [overlay convertPoint:NSMakePoint(30.0, 16.0) toView:nil];
  const NSPoint swipe_up_pt = [overlay convertPoint:NSMakePoint(250.0, 180.0) toView:nil];
  NSEvent *swipe_down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:swipe_down_pt modifierFlags:0
                                          timestamp:2.0 windowNumber:window.windowNumber context:nil
                                        eventNumber:2 clickCount:1 pressure:1.0f];
  NSEvent *swipe_drag = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDragged location:swipe_up_pt modifierFlags:0
                                          timestamp:2.02 windowNumber:window.windowNumber context:nil
                                        eventNumber:2 clickCount:1 pressure:1.0f];
  NSEvent *swipe_up = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:swipe_up_pt modifierFlags:0
                                        timestamp:2.05 windowNumber:window.windowNumber context:nil
                                      eventNumber:2 clickCount:1 pressure:0.0f];
  (void)[v.nvHost _forwardMouseEvent:swipe_down];
  (void)[v.nvHost _forwardMouseEvent:swipe_drag];
  (void)[v.nvHost _forwardMouseEvent:swipe_up];
  EXPECT(LiveToggleApp::pressed_nodes.size() == 3u);  // core did NOT synthesize Press on off-node release
  [sw performClick:nil];  // native switch swipe action fires immediately on the same tick
  EXPECT(LiveToggleApp::pressed_nodes.size() == 4u &&
         LiveToggleApp::pressed_nodes[3] == LiveToggleApp::kSwitch);
  EXPECT(sw.state == NSControlStateValueOff);  // auto_flip toggled On -> Off
  LiveToggleApp::current->auto_flip = false;

  // 2. Programmatic checked + disabled sync updates NSSwitch without firing recursive Press.
  LiveToggleApp::current->switch_checked = true;
  step_live_app(v, LiveToggleApp::Step::FlipCheckedAndDisable);
  EXPECT(sw.state == NSControlStateValueOn);
  EXPECT(!sw.enabled);
  EXPECT([sw.accessibilityValue isEqual:@(1)]);
  EXPECT(LiveToggleApp::pressed_nodes.size() == 4u);

  // Disabled switch ignores performClick.
  [sw performClick:nil];
  EXPECT(LiveToggleApp::pressed_nodes.size() == 4u);

  // Re-enable + uncheck clears checked state and accessibilityValue cleanly.
  step_live_app(v, LiveToggleApp::Step::EnableAndUncheck);
  EXPECT(sw.state == NSControlStateValueOff);
  EXPECT(sw.enabled);
  EXPECT([sw.accessibilityValue isEqual:@(0)]);
  EXPECT(LiveToggleApp::pressed_nodes.size() == 4u);

  // Clearing label clears stale accessibilityLabel unconditionally.
  EXPECT([sw.accessibilityLabel isEqualToString:@"Notifications"]);
  step_live_app(v, LiveToggleApp::Step::ClearSwitchLabel);
  EXPECT(sw.accessibilityLabel == nil);

  // 3. Disabled NSSwitch does not dispatch press.
  NSSwitch *disabled = (NSSwitch *)[v nativeViewForNodeId:LiveToggleApp::kDisabled];
  EXPECT([disabled isKindOfClass:[NSSwitch class]]);
  EXPECT(!disabled.enabled);
  [disabled performClick:nil];
  EXPECT(LiveToggleApp::pressed_nodes.size() == 4u);

  // 4. Visual children guard: composite mounts NvAppleContainerView; removing child swaps to NSSwitch.
  NSView *composite = [v nativeViewForNodeId:LiveToggleApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSSwitch class]]);
  NSView *child = [v nativeViewForNodeId:LiveToggleApp::kCompositeChild];
  EXPECT(child != nil && child.superview == composite);
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilityCheckBoxRole]);
  EXPECT([composite.accessibilitySubrole isEqualToString:NSAccessibilitySwitchSubrole]);
  EXPECT(nv::apple::takes_node_presses(composite));

  step_live_app(v, LiveToggleApp::Step::RemoveCompositeChild);
  NSView *compositeAfter = [v nativeViewForNodeId:LiveToggleApp::kComposite];
  EXPECT([compositeAfter isKindOfClass:[NSSwitch class]]);

  // 5. Child display:none toggle dynamically swaps NSSwitch -> NvAppleContainerView -> NSSwitch.
  NSView *hiddenInitial = [v nativeViewForNodeId:LiveToggleApp::kHiddenChildToggle];
  EXPECT([hiddenInitial isKindOfClass:[NSSwitch class]]);

  step_live_app(v, LiveToggleApp::Step::ShowHiddenChild);
  NSView *hiddenShown = [v nativeViewForNodeId:LiveToggleApp::kHiddenChildToggle];
  EXPECT([hiddenShown isKindOfClass:[NvAppleContainerView class]]);
  NSView *shownChild = [v nativeViewForNodeId:LiveToggleApp::kHiddenChild];
  EXPECT(shownChild != nil && shownChild.superview == hiddenShown && !shownChild.hidden);

  step_live_app(v, LiveToggleApp::Step::RehideHiddenChild);
  NSView *hiddenRehidden = [v nativeViewForNodeId:LiveToggleApp::kHiddenChildToggle];
  EXPECT([hiddenRehidden isKindOfClass:[NSSwitch class]]);

  // 6. Clean teardown detaches targets with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(sw.target == nil);
  EXPECT(sw.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_native_switch_props_opacity_focusable_and_accessibility();
    test_live_toggle_dedup_sync_guard_and_child_swaps();
    std::printf("apple_toggle_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
