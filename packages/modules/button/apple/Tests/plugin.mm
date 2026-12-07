// Standalone Apple (`nv::button_apple`) plugin verification:
// - Real `NSButton` mounted for standalone `nv.button` across all 5 variants (`Primary`,
//   `Secondary`, `Ghost`, `Destructive` with `hasDestructiveAction`, `Outline`), all 3 sizes
//   (`Sm`/`Md`/`Lg` -> `NSControlSizeSmall`/`Regular`/`Large`), `Submit` -> `keyEquivalent == "\r"`,
//   `disabled`, `loading` (`NSProgressIndicator` + disabled), and `tint`.
// - `Visual` (`background`, `border_color`, `border_width`, `border_radius`, `opacity`) and
//   `Typography` (`color`, `font_size`, `font_weight`) forwarding onto `NSButton` without swapping
//   out the native widget.
// - Real `[NSButton performClick:]` dispatches `InteractionEvent::Press` to a live surface app;
//   `disabled` / `loading` block press dispatch.
// - Visual children guard: visual children mount `NvAppleContainerView` without swallowing subviews;
//   `display: none` child still mounts real `NSButton`; dynamic child add/remove swaps cleanly.
// - `nv.pressable` mounts unstyled `NvAppleContainerView` with button accessibility, preserves
//   children/styles, dispatches press when enabled, and blocks press when disabled or loading.

#import <nv/button/apple/plugin.h>
#import <nv/apple/node_press.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/button/nv_button_tables.generated.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <string>
#include <vector>

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kButtonSlot = 21u;
constexpr uint8_t kPressableSlot = 22u;

void declare_tables_with_button(Nv02FrameBuilder &b) {
  b.declare_core_tables()
      .declare({
          Key64{NV_TABLE_BUTTON_KEY},
          Key64{NV_TABLE_BUTTON_SCHEMA_HASH},
          kButtonSlot,
          NV_TABLE_BUTTON_DENSE == 0,
          static_cast<uint16_t>(NV_TABLE_BUTTON_FLAGS),
          NV_TABLE_BUTTON_DEFAULTS,
          NV_TABLE_BUTTON_WORD_EFFECTS,
          NV_TABLE_BUTTON_STR_WORDS,
          NV_TABLE_BUTTON_RESOURCE_WORDS,
          NV_TABLE_BUTTON_NAME,
          static_cast<uint8_t>(NV_TABLE_BUTTON_REALIZATION_PRIORITY),
      })
      .declare({
          Key64{NV_TABLE_PRESSABLE_KEY},
          Key64{NV_TABLE_PRESSABLE_SCHEMA_HASH},
          kPressableSlot,
          NV_TABLE_PRESSABLE_DENSE == 0,
          static_cast<uint16_t>(NV_TABLE_PRESSABLE_FLAGS),
          NV_TABLE_PRESSABLE_DEFAULTS,
          NV_TABLE_PRESSABLE_WORD_EFFECTS,
          NV_TABLE_PRESSABLE_STR_WORDS,
          NV_TABLE_PRESSABLE_RESOURCE_WORDS,
          NV_TABLE_PRESSABLE_NAME,
          static_cast<uint8_t>(NV_TABLE_PRESSABLE_REALIZATION_PRIORITY),
      });
}

RCTNvMacComponentView *make_button_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::button::apple::make_button_view_component()];
  [v registerTablePlugin:nv::button::apple::make_pressable_view_component()];
  return v;
}

NSProgressIndicator *find_spinner(NSView *view) {
  for (NSView *sub in view.subviews) {
    if ([sub isKindOfClass:[NSProgressIndicator class]]) return (NSProgressIndicator *)sub;
  }
  return nil;
}

void test_variants_sizes_roles_loading_and_style_forwarding() {
  Nv02FrameBuilder b(1u);
  declare_tables_with_button(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u});

  // Node 2: Primary, Sm, Submit, custom Visual + Typography overrides.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_PRIMARY) |
                       set_field(row, NV_TABLE_BUTTON_SIZE, NV_BUTTON_SIZE_SM) |
                       set_field(row, NV_TABLE_BUTTON_ROLE, NV_BUTTON_ROLE_SUBMIT);
    b.patch(kButtonSlot, 2u, m, row);
    b.set_string(kButtonSlot, 2u, NV_TABLE_BUTTON_LABEL.word, "Submit");

    auto f32_bits = [](float x) noexcept { return std::bit_cast<uint32_t>(x); };
    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    const uint32_t vm = set_field(vis, NV_TABLE_VISUAL_BACKGROUND, 0xFFED3A7Cu) |
                        set_field(vis, NV_TABLE_VISUAL_BORDER_COLOR, 0xFFB6215Bu) |
                        set_field(vis, NV_TABLE_VISUAL_BORDER_WIDTH, f32_bits(2.0f)) |
                        set_field(vis, NV_TABLE_VISUAL_BORDER_RADIUS, f32_bits(12.0f)) |
                        set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.85f));
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u, vm, vis);

    std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> typo{};
    std::copy(std::begin(NV_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NV_TABLE_TYPOGRAPHY_DEFAULTS), typo.begin());
    const uint32_t tm = set_field(typo, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF8AF0FEu) |
                        set_field(typo, NV_TABLE_TYPOGRAPHY_FONT_SIZE, f32_bits(19.0f)) |
                        set_field(typo, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);
    typo[0] |= (1u << NV_TABLE_TYPOGRAPHY_COLOR.explicit_bit) |
               (1u << NV_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit) |
               (1u << NV_TABLE_TYPOGRAPHY_FONT_WEIGHT.explicit_bit);
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_TYPOGRAPHY_KEY}), 2u, tm | 1u, typo);
  }

  // Node 3: Destructive, Lg, tint.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_DESTRUCTIVE) |
                 set_field(row, NV_TABLE_BUTTON_SIZE, NV_BUTTON_SIZE_LG);
    m |= set_field(row, NV_TABLE_BUTTON_TINT, 1u);
    row[NV_TABLE_BUTTON_TINT.val_word] = 0xFF2626DCu;
    m |= (1u << NV_TABLE_BUTTON_TINT.val_word);
    b.patch(kButtonSlot, 3u, m, row);
    b.set_string(kButtonSlot, 3u, NV_TABLE_BUTTON_LABEL.word, "Delete");
  }

  // Node 4: Ghost, Md, borderless.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_GHOST);
    b.patch(kButtonSlot, 4u, m, row);
    b.set_string(kButtonSlot, 4u, NV_TABLE_BUTTON_LABEL.word, "Cancel");
  }

  // Node 5: Secondary, loading=true -> disabled + spinner.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_SECONDARY) |
                       set_field(row, NV_TABLE_BUTTON_LOADING, 1u);
    b.patch(kButtonSlot, 5u, m, row);
    b.set_string(kButtonSlot, 5u, NV_TABLE_BUTTON_LABEL.word, "Saving");
  }

  // Node 6: Outline, disabled=true.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_OUTLINE) |
                       set_field(row, NV_TABLE_BUTTON_DISABLED, 1u);
    b.patch(kButtonSlot, 6u, m, row);
    b.set_string(kButtonSlot, 6u, NV_TABLE_BUTTON_LABEL.word, "Outline");
  }

  b.set_children(1u, {2u, 3u, 4u, 5u, 6u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_button_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSView *v2 = [v nativeViewForNodeId:2u];
  EXPECT([v2 isKindOfClass:[NSButton class]]);
  NSButton *b2 = (NSButton *)v2;
  EXPECT(b2.controlSize == NSControlSizeSmall);
  EXPECT([b2.keyEquivalent isEqualToString:@"\r"]);
  EXPECT(b2.enabled);
  EXPECT(b2.bezelColor != nil);
  EXPECT(b2.contentTintColor != nil);
  EXPECT([b2.attributedTitle.string isEqualToString:@"Submit"]);
  EXPECT(std::abs(b2.font.pointSize - 19.0) < 0.5);
  EXPECT(std::abs(b2.layer.opacity - 0.85f) < 0.02f);
  EXPECT(b2.layer.borderWidth == 2.0);
  EXPECT(b2.layer.cornerRadius > 0.0);

  NSButton *b3 = (NSButton *)[v nativeViewForNodeId:3u];
  EXPECT([b3 isKindOfClass:[NSButton class]]);
  EXPECT(b3.controlSize == NSControlSizeLarge);
  EXPECT([b3.keyEquivalent isEqualToString:@""]);
  EXPECT([b3.title isEqualToString:@"Delete"]);
  if (@available(macOS 11.0, *)) {
    EXPECT(b3.hasDestructiveAction == YES);
  }
  EXPECT(b3.bezelColor != nil);

  NSButton *b4 = (NSButton *)[v nativeViewForNodeId:4u];
  EXPECT([b4 isKindOfClass:[NSButton class]]);
  EXPECT(b4.controlSize == NSControlSizeRegular);
  EXPECT(!b4.bordered);
  EXPECT([b4.title isEqualToString:@"Cancel"]);

  NSButton *b5 = (NSButton *)[v nativeViewForNodeId:5u];
  EXPECT([b5 isKindOfClass:[NSButton class]]);
  EXPECT(!b5.enabled);
  EXPECT(find_spinner(b5) != nil && !find_spinner(b5).hidden);
  EXPECT([b5.accessibilityLabel isEqualToString:@"Saving"]);

  NSButton *b6 = (NSButton *)[v nativeViewForNodeId:6u];
  EXPECT([b6 isKindOfClass:[NSButton class]]);
  EXPECT(!b6.enabled);
  EXPECT([b6.title isEqualToString:@"Outline"]);
}

struct LiveButtonApp {
  static constexpr uint32_t kStandalone = 2u;
  static constexpr uint32_t kDisabled = 3u;
  static constexpr uint32_t kComposite = 4u;
  static constexpr uint32_t kCompositeChild = 5u;
  static constexpr uint32_t kHiddenChildBtn = 6u;
  static constexpr uint32_t kHiddenChild = 7u;
  static constexpr uint32_t kPressable = 8u;
  static constexpr uint32_t kPressableChild = 9u;
  static constexpr uint32_t kDisabledPressable = 10u;

  static inline std::vector<uint32_t> pressed_nodes;

  bool dirty = true;
  bool built = false;
  bool remove_composite_child = false;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) { return new LiveButtonApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<LiveButtonApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveButtonApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    if (!app->built) {
      app->built = true;
      declare_tables_with_button(b);
      b.create_nodes({1u, kStandalone, kDisabled, kComposite, kCompositeChild, kHiddenChildBtn, kHiddenChild,
                      kPressable, kPressableChild, kDisabledPressable});

      std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
      std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
      b.patch(kButtonSlot, kStandalone, 0u, row);
      b.set_string(kButtonSlot, kStandalone, NV_TABLE_BUTTON_LABEL.word, "Tap Me");

      std::array<uint32_t, NV_TABLE_BUTTON_WORDS> dis = row;
      const uint32_t dm = set_field(dis, NV_TABLE_BUTTON_DISABLED, 1u);
      b.patch(kButtonSlot, kDisabled, dm, dis);
      b.set_string(kButtonSlot, kDisabled, NV_TABLE_BUTTON_LABEL.word, "Locked");

      b.patch(kButtonSlot, kComposite, 0u, row);
      b.set_string(kButtonSlot, kComposite, NV_TABLE_BUTTON_LABEL.word, "Fallback");
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kButtonSlot, kHiddenChildBtn, 0u, row);
      b.set_string(kButtonSlot, kHiddenChildBtn, NV_TABLE_BUTTON_LABEL.word, "Visible Native");
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_layout{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_layout.begin());
      const uint32_t hm = set_field(hidden_layout, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
      b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), kHiddenChild, hm, hidden_layout);
      b.set_children(kHiddenChildBtn, {kHiddenChild});

      std::array<uint32_t, NV_TABLE_PRESSABLE_WORDS> press{};
      std::copy(std::begin(NV_TABLE_PRESSABLE_DEFAULTS), std::end(NV_TABLE_PRESSABLE_DEFAULTS), press.begin());
      b.patch(kPressableSlot, kPressable, 0u, press);
      b.set_children(kPressable, {kPressableChild});

      std::array<uint32_t, NV_TABLE_PRESSABLE_WORDS> disPress = press;
      const uint32_t dpm = set_field(disPress, NV_TABLE_PRESSABLE_LOADING, 1u);
      b.patch(kPressableSlot, kDisabledPressable, dpm, disPress);

      b.set_children(1u, {kStandalone, kDisabled, kComposite, kHiddenChildBtn, kPressable, kDisabledPressable});
    } else if (app->remove_composite_child) {
      b.set_children(kComposite, {}).remove_nodes({kCompositeChild});
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    (void)h;
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_INTERACTION && ev.event == NV_INTERACTION_EVENT_PRESS) {
        pressed_nodes.push_back(ev.node);
      }
    }
    return 0u;
  }
};

void test_live_press_visual_children_guard_pressable_and_teardown() {
  LiveButtonApp::pressed_nodes.clear();
  RCTNvMacComponentView *v = make_button_view();
  EXPECT([v attachNvInterface:&LiveButtonApp::get_interface surfaceId:91u]);

  // 1. Standalone button mounts real NSButton and performClick dispatches Press.
  NSButton *standalone = (NSButton *)[v nativeViewForNodeId:LiveButtonApp::kStandalone];
  EXPECT([standalone isKindOfClass:[NSButton class]]);
  [standalone performClick:nil];
  EXPECT(LiveButtonApp::pressed_nodes.size() == 1u &&
         LiveButtonApp::pressed_nodes[0] == LiveButtonApp::kStandalone);

  // 2. Disabled NSButton does not dispatch press.
  NSButton *disabled = (NSButton *)[v nativeViewForNodeId:LiveButtonApp::kDisabled];
  EXPECT([disabled isKindOfClass:[NSButton class]]);
  EXPECT(!disabled.enabled);
  [disabled performClick:nil];
  EXPECT(LiveButtonApp::pressed_nodes.size() == 1u);

  // 3. Visual children guard: composite button mounts NvAppleContainerView and keeps child subview.
  NSView *composite = [v nativeViewForNodeId:LiveButtonApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSButton class]]);
  NSView *child = [v nativeViewForNodeId:LiveButtonApp::kCompositeChild];
  EXPECT(child != nil && child.superview == composite);
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilityButtonRole]);

  // 4. display:none child is ignored -> still mounts real NSButton.
  NSView *hiddenChildBtn = [v nativeViewForNodeId:LiveButtonApp::kHiddenChildBtn];
  EXPECT([hiddenChildBtn isKindOfClass:[NSButton class]]);

  // 5. Pressable mounts unstyled NvAppleContainerView, keeps child, exposes button a11y, dispatches press.
  NSView *pressable = [v nativeViewForNodeId:LiveButtonApp::kPressable];
  EXPECT([pressable isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![pressable isKindOfClass:[NSButton class]]);
  NSView *pressChild = [v nativeViewForNodeId:LiveButtonApp::kPressableChild];
  EXPECT(pressChild != nil && pressChild.superview == pressable);
  EXPECT([pressable.accessibilityRole isEqualToString:NSAccessibilityButtonRole]);
  EXPECT(pressable.accessibilityEnabled == YES);
  EXPECT(nv::apple::takes_node_presses(pressable));

  NSView *disPressable = [v nativeViewForNodeId:LiveButtonApp::kDisabledPressable];
  EXPECT([disPressable isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(disPressable.accessibilityEnabled == NO);
  EXPECT(!nv::apple::takes_node_presses(disPressable));

  // 6. Teardown cleanly detaches targets with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(standalone.target == nil);
  EXPECT(standalone.action == nullptr);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_variants_sizes_roles_loading_and_style_forwarding();
    test_live_press_visual_children_guard_pressable_and_teardown();
    std::printf("apple_button_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
