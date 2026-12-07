// Standalone Apple (`nv::checkbox_apple`) plugin verification:
// - Real `NSButton` (`NSButtonTypeSwitch`, `allowsMixedState = YES`, empty title) mounted for
//   standalone `nv.checkbox` across Off / On / Mixed (`Unchecked` / `Checked` / `Indeterminate`),
//   `disabled` (both table and `Interaction.disabled`), `tint` (`contentTintColor`), `focusable = false`
//   (`refusesFirstResponder`), checkbox accessibility role/label/value/enabled, and non-doubled `Visual::opacity`.
// - Programmatic sync never fires recursive `Press`; live raw pointer release + `NSButton` action
//   dispatches a SINGLE `Press` (dedup via `consumeRawPointerRelease`).
// - Controlled checkbox snaps back (including from Mixed/Off/On) when app rejects toggle, and
//   updates cleanly when app mutates `state`.
// - Visual children guard: composite checkbox mounts `NvAppleContainerView`; child removal and
//   child `display: none` toggles swap `NvAppleContainerView` <-> `NSButton` cleanly.
// - Clearing `label` clears stale `accessibilityLabel`; teardown detaches targets with zero UAF.

#import <nv/apple/node_press.h>
#import <nv/checkbox/apple/plugin.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/checkbox/nv_checkbox_tables.generated.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <vector>

@interface NvAppleComponentHost (CheckboxPluginRawPointerTesting)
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

constexpr uint8_t kCheckboxSlot = 24u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

void declare_tables_with_checkbox(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_CHECKBOX_KEY},
      Key64{NV_TABLE_CHECKBOX_SCHEMA_HASH},
      kCheckboxSlot,
      NV_TABLE_CHECKBOX_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_CHECKBOX_FLAGS),
      NV_TABLE_CHECKBOX_DEFAULTS,
      NV_TABLE_CHECKBOX_WORD_EFFECTS,
      NV_TABLE_CHECKBOX_STR_WORDS,
      NV_TABLE_CHECKBOX_RESOURCE_WORDS,
      NV_TABLE_CHECKBOX_NAME,
      static_cast<uint8_t>(NV_TABLE_CHECKBOX_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_checkbox_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::checkbox::apple::make_checkbox_view_component()];
  return v;
}

void test_native_checkbox_tri_state_props_opacity_focusable_and_a11y() {
  Nv02FrameBuilder b(1u);
  declare_tables_with_checkbox(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u});

  // Node 2: Checked, tint, opacity=0.75, focusable=false, label="Accept terms".
  {
    std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
    std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED) |
                       set_field(row, NV_TABLE_CHECKBOX_TINT, 0xFFEB6325u);
    b.patch(kCheckboxSlot, 2u, m, row);
    b.set_string(kCheckboxSlot, 2u, NV_TABLE_CHECKBOX_LABEL.word, "Accept terms");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: Indeterminate (Mixed), enabled, label="Select all".
  {
    std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
    std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_INDETERMINATE);
    b.patch(kCheckboxSlot, 3u, m, row);
    b.set_string(kCheckboxSlot, 3u, NV_TABLE_CHECKBOX_LABEL.word, "Select all");
  }

  // Node 4: Unchecked, table disabled=true, label="Archived".
  {
    std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
    std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_CHECKBOX_DISABLED, 1u);
    b.patch(kCheckboxSlot, 4u, m, row);
    b.set_string(kCheckboxSlot, 4u, NV_TABLE_CHECKBOX_LABEL.word, "Archived");
  }

  // Node 5: Checked, core Interaction.disabled=true.
  {
    std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
    std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
    b.patch(kCheckboxSlot, 5u, m, row);
    b.set_string(kCheckboxSlot, 5u, NV_TABLE_CHECKBOX_LABEL.word, "Locked");

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 5u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
  }

  // Node 6: child inside a disabled ancestor (ancestor Interaction::disabled).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 6u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);

    std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
    std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
    b.patch(kCheckboxSlot, 7u, set_field(row, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED), row);
    b.set_children(6u, {7u});
  }

  b.set_children(1u, {2u, 3u, 4u, 5u, 6u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_checkbox_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSButton *c2 = (NSButton *)[v nativeViewForNodeId:2u];
  EXPECT([c2 isKindOfClass:[NSButton class]]);
  EXPECT(c2.allowsMixedState == YES);
  EXPECT(c2.title.length == 0u);
  EXPECT(c2.state == NSControlStateValueOn);
  EXPECT(c2.enabled == YES);
  EXPECT(c2.contentTintColor != nil);
  EXPECT(c2.refusesFirstResponder == YES);
  EXPECT(std::abs(c2.layer.opacity - 0.75f) < 0.02f);
  EXPECT(std::abs(c2.alphaValue - 1.0) < 0.01);  // opacity never double-applied on alphaValue
  EXPECT([c2.accessibilityRole isEqualToString:NSAccessibilityCheckBoxRole]);
  EXPECT([c2.accessibilityLabel isEqualToString:@"Accept terms"]);
  EXPECT([c2.accessibilityValue isEqual:@(1)]);
  EXPECT(c2.accessibilityEnabled == YES);

  NSButton *c3 = (NSButton *)[v nativeViewForNodeId:3u];
  EXPECT([c3 isKindOfClass:[NSButton class]]);
  EXPECT(c3.state == NSControlStateValueMixed);
  EXPECT(c3.enabled == YES);
  EXPECT(c3.contentTintColor == nil);
  EXPECT([c3.accessibilityLabel isEqualToString:@"Select all"]);
  EXPECT([c3.accessibilityValue isEqual:@(2)]);

  NSButton *c4 = (NSButton *)[v nativeViewForNodeId:4u];
  EXPECT([c4 isKindOfClass:[NSButton class]]);
  EXPECT(c4.state == NSControlStateValueOff);
  EXPECT(c4.enabled == NO);
  EXPECT([c4.accessibilityLabel isEqualToString:@"Archived"]);
  EXPECT([c4.accessibilityValue isEqual:@(0)]);
  EXPECT(c4.accessibilityEnabled == NO);

  NSButton *c5 = (NSButton *)[v nativeViewForNodeId:5u];
  EXPECT([c5 isKindOfClass:[NSButton class]]);
  EXPECT(c5.state == NSControlStateValueOn);
  EXPECT(c5.enabled == NO);
  EXPECT(c5.accessibilityEnabled == NO);

  NSButton *c7 = (NSButton *)[v nativeViewForNodeId:7u];
  EXPECT([c7 isKindOfClass:[NSButton class]]);
  EXPECT(c7.enabled == NO);
  EXPECT(c7.accessibilityEnabled == NO);
}

struct LiveCheckboxApp {
  static constexpr uint32_t kBox = 2u;
  static constexpr uint32_t kDisabled = 3u;
  static constexpr uint32_t kComposite = 4u;
  static constexpr uint32_t kCompositeChild = 5u;
  static constexpr uint32_t kHiddenChildBox = 6u;
  static constexpr uint32_t kHiddenChild = 7u;

  enum class Step : uint8_t {
    Initial = 0,
    SyncState,
    SetMixed,
    DisableBox,
    EnableBox,
    ClearLabel,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
  };

  static inline LiveCheckboxApp *current = nullptr;
  static inline std::vector<uint32_t> pressed_nodes;

  bool dirty = true;
  bool auto_flip = true;
  uint8_t box_state = NV_CHECKBOX_STATE_UNCHECKED;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveCheckboxApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveCheckboxApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveCheckboxApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (app->step == Step::Initial) {
      declare_tables_with_checkbox(b);
      b.create_nodes({1u, kBox, kDisabled, kComposite, kCompositeChild, kHiddenChildBox, kHiddenChild});

      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> root_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), root_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), 1u,
              set_field(root_lay, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN), root_lay);

      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> box_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), box_lay.begin());
      const uint32_t blm = set_field(box_lay, NV_TABLE_LAYOUT_WIDTH, f32_bits(24.0f)) |
                           set_field(box_lay, NV_TABLE_LAYOUT_HEIGHT, f32_bits(24.0f));
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kBox, blm, box_lay);

      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      inter[NV_TABLE_INTERACTION_EVENTS_WORD] =
          (1u << NV_INTERACTION_EVENT_POINTER_DOWN) | (1u << NV_INTERACTION_EVENT_POINTER_UP) |
          (1u << NV_INTERACTION_EVENT_PRESS);
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kBox,
              (1u << NV_TABLE_INTERACTION_EVENTS_WORD) | set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u), inter);

      std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
      std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
      b.patch(kCheckboxSlot, kBox, set_field(row, NV_TABLE_CHECKBOX_STATE, app->box_state), row);
      b.set_string(kCheckboxSlot, kBox, NV_TABLE_CHECKBOX_LABEL.word, "Remember me");

      std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> dis = row;
      b.patch(kCheckboxSlot, kDisabled, set_field(dis, NV_TABLE_CHECKBOX_DISABLED, 1u), dis);
      b.set_string(kCheckboxSlot, kDisabled, NV_TABLE_CHECKBOX_LABEL.word, "Disabled box");

      b.patch(kCheckboxSlot, kComposite, 0u, row);
      b.set_string(kCheckboxSlot, kComposite, NV_TABLE_CHECKBOX_LABEL.word, "Custom Box");
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kCheckboxSlot, kHiddenChildBox, 0u, row);
      b.set_string(kCheckboxSlot, kHiddenChildBox, NV_TABLE_CHECKBOX_LABEL.word, "Hidden Child Box");
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(hidden_lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), hidden_lay);
      b.set_children(kHiddenChildBox, {kHiddenChild});

      b.set_children(1u, {kBox, kDisabled, kComposite, kHiddenChildBox});
    } else if (app->step == Step::SyncState || app->step == Step::SetMixed) {
      if (app->step == Step::SetMixed) app->box_state = NV_CHECKBOX_STATE_INDETERMINATE;
      std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
      std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
      b.patch(kCheckboxSlot, kBox, set_field(row, NV_TABLE_CHECKBOX_STATE, app->box_state), row);
      b.set_string(kCheckboxSlot, kBox, NV_TABLE_CHECKBOX_LABEL.word, "Remember me");
    } else if (app->step == Step::DisableBox) {
      std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
      std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
      const uint32_t m = set_field(row, NV_TABLE_CHECKBOX_STATE, app->box_state) |
                         set_field(row, NV_TABLE_CHECKBOX_DISABLED, 1u);
      b.patch(kCheckboxSlot, kBox, m, row);
      b.set_string(kCheckboxSlot, kBox, NV_TABLE_CHECKBOX_LABEL.word, "Remember me");
    } else if (app->step == Step::EnableBox) {
      std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
      std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
      const uint32_t m = set_field(row, NV_TABLE_CHECKBOX_STATE, app->box_state) |
                         set_field(row, NV_TABLE_CHECKBOX_DISABLED, 0u);
      b.patch(kCheckboxSlot, kBox, m, row);
      b.set_string(kCheckboxSlot, kBox, NV_TABLE_CHECKBOX_LABEL.word, "Remember me");
    } else if (app->step == Step::ClearLabel) {
      std::array<uint32_t, NV_TABLE_CHECKBOX_WORDS> row{};
      std::copy(std::begin(NV_TABLE_CHECKBOX_DEFAULTS), std::end(NV_TABLE_CHECKBOX_DEFAULTS), row.begin());
      b.patch(kCheckboxSlot, kBox, set_field(row, NV_TABLE_CHECKBOX_STATE, app->box_state), row);
      b.set_string(kCheckboxSlot, kBox, NV_TABLE_CHECKBOX_LABEL.word, "");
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
    auto *app = static_cast<LiveCheckboxApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_INTERACTION && ev.event == NV_INTERACTION_EVENT_PRESS) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        pressed_nodes.push_back(nid);
        if (nid == kBox && app->auto_flip) {
          app->box_state = (app->box_state == NV_CHECKBOX_STATE_CHECKED) ? NV_CHECKBOX_STATE_UNCHECKED
                                                                         : NV_CHECKBOX_STATE_CHECKED;
          app->step = Step::SyncState;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveCheckboxApp::Step next) {
  LiveCheckboxApp::current->step = next;
  LiveCheckboxApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_checkbox_dedup_snapback_tristate_and_child_swaps() {
  LiveCheckboxApp::pressed_nodes.clear();
  RCTNvMacComponentView *v = make_checkbox_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveCheckboxApp::get_interface surfaceId:94u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  LiveCheckboxApp::current->auto_flip = false;

  // 1. Live raw pointer click + NSButton action fires a SINGLE Press and snaps back when rejected.
  NSButton *btn = (NSButton *)[v nativeViewForNodeId:LiveCheckboxApp::kBox];
  EXPECT([btn isKindOfClass:[NSButton class]]);
  EXPECT(btn.state == NSControlStateValueOff);

  NSView *overlay = [v.nvHost overlayContainerView];
  const NSPoint click_pt = [overlay convertPoint:NSMakePoint(12.0, 12.0) toView:nil];
  NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:click_pt modifierFlags:0
                                    timestamp:1.0 windowNumber:window.windowNumber context:nil
                                  eventNumber:1 clickCount:1 pressure:1.0f];
  NSEvent *up = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:click_pt modifierFlags:0
                                  timestamp:1.05 windowNumber:window.windowNumber context:nil
                                eventNumber:1 clickCount:1 pressure:0.0f];
  (void)[v.nvHost _forwardMouseEvent:down];
  const BOOL swallowed = [v.nvHost _forwardMouseEvent:up];
  if (!swallowed) {
    [btn performClick:nil];
  }
  EXPECT(LiveCheckboxApp::pressed_nodes.size() == 1u &&
         LiveCheckboxApp::pressed_nodes[0] == LiveCheckboxApp::kBox);
  EXPECT(btn.state == NSControlStateValueOff);

  // 2. Programmatic Mixed state sync never fires recursive Press; rejected toggle snaps back to Mixed.
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
  step_live_app(v, LiveCheckboxApp::Step::SetMixed);
  EXPECT(btn.state == NSControlStateValueMixed);
  EXPECT([btn.accessibilityValue isEqual:@(2)]);
  EXPECT(LiveCheckboxApp::pressed_nodes.size() == 1u);

  [btn performClick:nil];
  EXPECT(LiveCheckboxApp::pressed_nodes.size() == 2u);
  EXPECT(btn.state == NSControlStateValueMixed);

  // 3. Auto-flip enabled: Mixed -> Checked -> Unchecked cleanly.
  LiveCheckboxApp::current->auto_flip = true;
  [btn performClick:nil];
  EXPECT(LiveCheckboxApp::pressed_nodes.size() == 3u);
  EXPECT(btn.state == NSControlStateValueOn);
  EXPECT([btn.accessibilityValue isEqual:@(1)]);

  [btn performClick:nil];
  EXPECT(LiveCheckboxApp::pressed_nodes.size() == 4u);
  EXPECT(btn.state == NSControlStateValueOff);
  EXPECT([btn.accessibilityValue isEqual:@(0)]);
  LiveCheckboxApp::current->auto_flip = false;

  // 4. Disabled checkbox ignores performClick; clearing label clears stale accessibilityLabel.
  step_live_app(v, LiveCheckboxApp::Step::DisableBox);
  EXPECT(!btn.enabled);
  [btn performClick:nil];
  EXPECT(LiveCheckboxApp::pressed_nodes.size() == 4u);

  step_live_app(v, LiveCheckboxApp::Step::EnableBox);
  EXPECT(btn.enabled);
  EXPECT([btn.accessibilityLabel isEqualToString:@"Remember me"]);
  step_live_app(v, LiveCheckboxApp::Step::ClearLabel);
  EXPECT(btn.accessibilityLabel == nil);

  NSButton *disabled = (NSButton *)[v nativeViewForNodeId:LiveCheckboxApp::kDisabled];
  EXPECT([disabled isKindOfClass:[NSButton class]]);
  EXPECT(!disabled.enabled);
  [disabled performClick:nil];
  EXPECT(LiveCheckboxApp::pressed_nodes.size() == 4u);

  // 5. Visual children guard + dynamic child removal & display:none swap.
  NSView *composite = [v nativeViewForNodeId:LiveCheckboxApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSButton class]]);
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilityCheckBoxRole]);
  EXPECT(nv::apple::takes_node_presses(composite));

  step_live_app(v, LiveCheckboxApp::Step::RemoveCompositeChild);
  EXPECT([[v nativeViewForNodeId:LiveCheckboxApp::kComposite] isKindOfClass:[NSButton class]]);

  EXPECT([[v nativeViewForNodeId:LiveCheckboxApp::kHiddenChildBox] isKindOfClass:[NSButton class]]);
  step_live_app(v, LiveCheckboxApp::Step::ShowHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveCheckboxApp::kHiddenChildBox] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveCheckboxApp::Step::RehideHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveCheckboxApp::kHiddenChildBox] isKindOfClass:[NSButton class]]);

  // 6. Teardown detaches targets cleanly.
  [v.nvHost clearNativeNodeViews];
  EXPECT(btn.target == nil);
  EXPECT(btn.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_native_checkbox_tri_state_props_opacity_focusable_and_a11y();
    test_live_checkbox_dedup_snapback_tristate_and_child_swaps();
    std::printf("apple_checkbox_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
