// Standalone Apple (`nv::button_apple`) plugin verification:
// - Real `NSButton` mounted for standalone `nv.button` across all 5 variants (`Primary`,
//   `Secondary`, `Ghost`, `Destructive` with `hasDestructiveAction`, `Outline` with policy stroke/radius),
//   all 3 sizes (`Sm`/`Md`/`Lg` -> `NSControlSizeSmall`/`Regular`/`Large`), `Submit` never binds
//   global `keyEquivalent == "\r"`, `disabled`, `loading` (`NSProgressIndicator` + busy a11y),
//   `focusable = false` (`refusesFirstResponder`), and `tint`.
// - `Visual` (`background`, `border_color`, `border_width`, `border_radius`, `opacity`) and
//   `Typography` (`color`, `font_size`, `font_weight`) forwarding onto `NSButton` without double-
//   drawing push bezel + CALayer border.
// - Live pointer-event dedup: raw pointer release + NSButton action dispatches a SINGLE `Press`.
// - Visual children guard: dynamic child remove (`remove_composite_child`) and child `display: none`
//   toggles swap `NvAppleContainerView` <-> `NSButton` cleanly; incremental `Visual`/`Typography`/
//   `Interaction.disabled`/`loading` updates apply and clear stale state.
// - `nv.pressable` runs on the standard `NvAppleContainerView` path (preserving children, button
//   a11y, `focusable`, disabled guards, and press dispatch).

#import <nv/button/apple/plugin.h>
#import <nv/apple/node_press.h>
#import <nv/apple/top_layer.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/button/nv_button_tables.generated.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <string>
#include <vector>

@interface NvAppleComponentHost (ButtonPluginRawPointerTesting)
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

constexpr uint8_t kButtonSlot = 21u;
constexpr uint8_t kPressableSlot = 22u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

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

  // Node 2: Primary, Sm, Submit, custom Visual + Typography overrides, focusable=false.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_PRIMARY) |
                       set_field(row, NV_TABLE_BUTTON_SIZE, NV_BUTTON_SIZE_SM) |
                       set_field(row, NV_TABLE_BUTTON_ROLE, NV_BUTTON_ROLE_SUBMIT);
    b.patch(kButtonSlot, 2u, m, row);
    b.set_string(kButtonSlot, 2u, NV_TABLE_BUTTON_LABEL.word, "Submit");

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

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    const uint32_t im = set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u);
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u, im, inter);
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

  // Node 5: Secondary, loading=true -> disabled + spinner + busy a11y value.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_SECONDARY) |
                       set_field(row, NV_TABLE_BUTTON_LOADING, 1u);
    b.patch(kButtonSlot, 5u, m, row);
    b.set_string(kButtonSlot, 5u, NV_TABLE_BUTTON_LABEL.word, "Saving");
  }

  // Node 6: Outline, disabled=true, tint -> borderless NSButton with policy outline stroke/radius.
  {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    uint32_t m = set_field(row, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_OUTLINE) |
                 set_field(row, NV_TABLE_BUTTON_DISABLED, 1u);
    m |= set_field(row, NV_TABLE_BUTTON_TINT, 1u);
    row[NV_TABLE_BUTTON_TINT.val_word] = 0xFFEB6325u;
    m |= (1u << NV_TABLE_BUTTON_TINT.val_word);
    b.patch(kButtonSlot, 6u, m, row);
    b.set_string(kButtonSlot, 6u, NV_TABLE_BUTTON_LABEL.word, "Outline");
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    const uint32_t lm = set_field(lay, NV_TABLE_LAYOUT_WIDTH, f32_bits(120.0f)) |
                        set_field(lay, NV_TABLE_LAYOUT_HEIGHT, f32_bits(36.0f));
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 6u, lm, lay);
  }

  b.set_children(1u, {2u, 3u, 4u, 5u, 6u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_button_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSView *v2 = [v nativeViewForNodeId:2u];
  EXPECT([v2 isKindOfClass:[NSButton class]]);
  NSButton *b2 = (NSButton *)v2;
  EXPECT(b2.controlSize == NSControlSizeSmall);
  EXPECT([b2.keyEquivalent isEqualToString:@""]);  // never hijacks Return behind modals
  EXPECT(b2.enabled);
  EXPECT(!b2.bordered);  // custom border disables push bezel so they never double-draw
  EXPECT(b2.layer.masksToBounds);
  EXPECT(b2.refusesFirstResponder);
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
  EXPECT([b5.accessibilityValue isEqual:@"busy"]);

  NSButton *b6 = (NSButton *)[v nativeViewForNodeId:6u];
  EXPECT([b6 isKindOfClass:[NSButton class]]);
  EXPECT(!b6.enabled);
  EXPECT(!b6.bordered);
  EXPECT(b6.layer.backgroundColor == nil);
  EXPECT(b6.layer.borderWidth > 0.0);
  EXPECT(b6.layer.borderColor != nil);
  EXPECT(b6.layer.cornerRadius > 0.0);
  EXPECT([b6.title isEqualToString:@"Outline"]);

  // Inert content container blocks performKeyEquivalent:.
  NvAppleContentContainerView *content = (NvAppleContentContainerView *)[v.nvHost contentContainerView];
  if ([content isKindOfClass:[NvAppleContentContainerView class]]) {
    NSEvent *ret = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
                                   timestamp:1.0 windowNumber:0 context:nil characters:@"\r"
                 charactersIgnoringModifiers:@"\r" isARepeat:NO keyCode:36];
    content.nvInert = YES;
    EXPECT(![content performKeyEquivalent:ret]);
    content.nvInert = NO;
  }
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

  enum class Step : uint8_t {
    Initial = 0,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
    IncrementalUpdates,
    ClearLoadingAndStyle,
  };

  static inline LiveButtonApp *current = nullptr;
  static inline std::vector<uint32_t> pressed_nodes;

  bool dirty = true;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveButtonApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveButtonApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveButtonApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (app->step == Step::Initial) {
      declare_tables_with_button(b);
      b.create_nodes({1u, kStandalone, kDisabled, kComposite, kCompositeChild, kHiddenChildBtn, kHiddenChild,
                      kPressable, kPressableChild, kDisabledPressable});

      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> root_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), root_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), 1u,
              set_field(root_lay, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN), root_lay);

      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> btn_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), btn_lay.begin());
      const uint32_t blm = set_field(btn_lay, NV_TABLE_LAYOUT_WIDTH, f32_bits(120.0f)) |
                           set_field(btn_lay, NV_TABLE_LAYOUT_HEIGHT, f32_bits(40.0f));
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kStandalone, blm, btn_lay);

      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> press_inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), press_inter.begin());
      press_inter[NV_TABLE_INTERACTION_EVENTS_WORD] =
          (1u << NV_INTERACTION_EVENT_POINTER_DOWN) | (1u << NV_INTERACTION_EVENT_POINTER_UP) |
          (1u << NV_INTERACTION_EVENT_PRESS);
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kStandalone,
              (1u << NV_TABLE_INTERACTION_EVENTS_WORD) | set_field(press_inter, NV_TABLE_INTERACTION_FOCUSABLE, 1u),
              press_inter);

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
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild, hm, hidden_layout);
      b.set_children(kHiddenChildBtn, {kHiddenChild});

      // Standard Pressable path: nv.pressable + AriaRole::Button + Interaction (as emitted by nativeview-ui::Pressable).
      std::array<uint32_t, NV_TABLE_PRESSABLE_WORDS> press{};
      std::copy(std::begin(NV_TABLE_PRESSABLE_DEFAULTS), std::end(NV_TABLE_PRESSABLE_DEFAULTS), press.begin());
      b.patch(kPressableSlot, kPressable, 0u, press);
      std::array<uint32_t, NV_TABLE_ACCESSIBILITY_WORDS> a11y{};
      std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
      const uint32_t am = set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON);
      b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), kPressable, am, a11y);
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> p_inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), p_inter.begin());
      p_inter[NV_TABLE_INTERACTION_EVENTS_WORD] = (1u << NV_INTERACTION_EVENT_PRESS);
      const uint32_t pim = (1u << NV_TABLE_INTERACTION_EVENTS_WORD) |
                           set_field(p_inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u);
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kPressable, pim, p_inter);
      b.set_children(kPressable, {kPressableChild});

      std::array<uint32_t, NV_TABLE_PRESSABLE_WORDS> dis_press = press;
      const uint32_t dpm = set_field(dis_press, NV_TABLE_PRESSABLE_LOADING, 1u);
      b.patch(kPressableSlot, kDisabledPressable, dpm, dis_press);
      b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), kDisabledPressable, am, a11y);
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> dp_inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), dp_inter.begin());
      const uint32_t dpim = set_field(dp_inter, NV_TABLE_INTERACTION_DISABLED, 1u);
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kDisabledPressable, dpim, dp_inter);

      b.set_children(1u, {kStandalone, kDisabled, kComposite, kHiddenChildBtn, kPressable, kDisabledPressable});
    } else if (app->step == Step::RemoveCompositeChild) {
      b.set_children(kComposite, {}).remove_nodes({kCompositeChild});
    } else if (app->step == Step::ShowHiddenChild) {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
      const uint32_t m = set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild, m, lay);
    } else if (app->step == Step::RehideHiddenChild) {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
      const uint32_t m = set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild, m, lay);
    } else if (app->step == Step::IncrementalUpdates) {
      std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
      std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
      const uint32_t vm = set_field(vis, NV_TABLE_VISUAL_BACKGROUND, 0xFF336699u) |
                          set_field(vis, NV_TABLE_VISUAL_BORDER_COLOR, 0xFF112233u) |
                          set_field(vis, NV_TABLE_VISUAL_BORDER_WIDTH, f32_bits(3.0f)) |
                          set_field(vis, NV_TABLE_VISUAL_BORDER_RADIUS, f32_bits(10.0f));
      b.patch(slot(NV_TABLE_VISUAL_KEY), kStandalone, vm, vis);

      std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> typo{};
      std::copy(std::begin(NV_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NV_TABLE_TYPOGRAPHY_DEFAULTS), typo.begin());
      const uint32_t tm = set_field(typo, NV_TABLE_TYPOGRAPHY_FONT_SIZE, f32_bits(22.0f));
      typo[0] |= (1u << NV_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit);
      b.patch(slot(NV_TABLE_TYPOGRAPHY_KEY), kStandalone, tm | 1u, typo);

      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kStandalone, set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);

      std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
      std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
      b.patch(kButtonSlot, kStandalone, set_field(row, NV_TABLE_BUTTON_LOADING, 1u), row);
      b.set_string(kButtonSlot, kStandalone, NV_TABLE_BUTTON_LABEL.word, "Tap Me");
    } else if (app->step == Step::ClearLoadingAndStyle) {
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kStandalone, set_field(inter, NV_TABLE_INTERACTION_DISABLED, 0u), inter);

      std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
      std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
      b.patch(kButtonSlot, kStandalone, set_field(row, NV_TABLE_BUTTON_LOADING, 0u), row);
      b.set_string(kButtonSlot, kStandalone, NV_TABLE_BUTTON_LABEL.word, "Ready");
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<LiveButtonApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_INTERACTION && ev.event == NV_INTERACTION_EVENT_PRESS) {
        pressed_nodes.push_back(ev.node & 0x00FFFFFFu);
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveButtonApp::Step next) {
  LiveButtonApp::current->step = next;
  LiveButtonApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_press_dedup_children_swaps_incremental_and_pressable() {
  LiveButtonApp::pressed_nodes.clear();
  RCTNvMacComponentView *v = make_button_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveButtonApp::get_interface surfaceId:91u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  // 1. Live raw pointer click + NSButton action fires a SINGLE Press (never doubled).
  NSButton *standalone = (NSButton *)[v nativeViewForNodeId:LiveButtonApp::kStandalone];
  EXPECT([standalone isKindOfClass:[NSButton class]]);
  NSView *overlay = [v.nvHost overlayContainerView];
  const NSPoint click_pt = [overlay convertPoint:NSMakePoint(40.0, 20.0) toView:nil];
  NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:click_pt modifierFlags:0
                                    timestamp:1.0 windowNumber:window.windowNumber context:nil
                                  eventNumber:1 clickCount:1 pressure:1.0f];
  NSEvent *up = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:click_pt modifierFlags:0
                                  timestamp:1.05 windowNumber:window.windowNumber context:nil
                                eventNumber:1 clickCount:1 pressure:0.0f];
  (void)[v.nvHost _forwardMouseEvent:down];
  const BOOL swallowed = [v.nvHost _forwardMouseEvent:up];
  if (!swallowed) {
    [standalone performClick:nil];  // AppKit target-action firing on the same release
  }
  EXPECT(LiveButtonApp::pressed_nodes.size() == 1u &&
         LiveButtonApp::pressed_nodes[0] == LiveButtonApp::kStandalone);

  // After a runloop tick, programmatic/a11y performClick still dispatches cleanly.
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
  [standalone performClick:nil];
  EXPECT(LiveButtonApp::pressed_nodes.size() == 2u &&
         LiveButtonApp::pressed_nodes[1] == LiveButtonApp::kStandalone);

  // 2. Disabled NSButton does not dispatch press.
  NSButton *disabled = (NSButton *)[v nativeViewForNodeId:LiveButtonApp::kDisabled];
  EXPECT([disabled isKindOfClass:[NSButton class]]);
  EXPECT(!disabled.enabled);
  [disabled performClick:nil];
  EXPECT(LiveButtonApp::pressed_nodes.size() == 2u);

  // 3. Visual children guard + dynamic child removal swaps NvAppleContainerView -> NSButton.
  NSView *composite = [v nativeViewForNodeId:LiveButtonApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSButton class]]);
  NSView *child = [v nativeViewForNodeId:LiveButtonApp::kCompositeChild];
  EXPECT(child != nil && child.superview == composite);
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilityButtonRole]);

  step_live_app(v, LiveButtonApp::Step::RemoveCompositeChild);
  NSView *compositeAfterRemove = [v nativeViewForNodeId:LiveButtonApp::kComposite];
  EXPECT([compositeAfterRemove isKindOfClass:[NSButton class]]);

  // 4. Child display:none toggle dynamically swaps NSButton -> NvAppleContainerView -> NSButton.
  NSView *hiddenBtnInitial = [v nativeViewForNodeId:LiveButtonApp::kHiddenChildBtn];
  EXPECT([hiddenBtnInitial isKindOfClass:[NSButton class]]);
  step_live_app(v, LiveButtonApp::Step::ShowHiddenChild);
  NSView *hiddenBtnShown = [v nativeViewForNodeId:LiveButtonApp::kHiddenChildBtn];
  EXPECT([hiddenBtnShown isKindOfClass:[NvAppleContainerView class]]);
  NSView *shownChild = [v nativeViewForNodeId:LiveButtonApp::kHiddenChild];
  EXPECT(shownChild != nil && shownChild.superview == hiddenBtnShown && !shownChild.hidden);

  step_live_app(v, LiveButtonApp::Step::RehideHiddenChild);
  NSView *hiddenBtnRehidden = [v nativeViewForNodeId:LiveButtonApp::kHiddenChildBtn];
  EXPECT([hiddenBtnRehidden isKindOfClass:[NSButton class]]);

  // 5. Incremental Visual / Typography / Interaction.disabled / loading updates + clearing busy a11y value.
  step_live_app(v, LiveButtonApp::Step::IncrementalUpdates);
  EXPECT(!standalone.enabled);
  EXPECT(!standalone.bordered);
  EXPECT(standalone.layer.borderWidth == 3.0);
  EXPECT(standalone.layer.masksToBounds);
  EXPECT(std::abs(standalone.font.pointSize - 22.0) < 0.5);
  EXPECT([standalone.accessibilityValue isEqual:@"busy"]);
  EXPECT(find_spinner(standalone) != nil && !find_spinner(standalone).hidden);

  step_live_app(v, LiveButtonApp::Step::ClearLoadingAndStyle);
  EXPECT(standalone.enabled);
  EXPECT(standalone.accessibilityValue == nil);  // cleared when !loading
  EXPECT(find_spinner(standalone) == nil || find_spinner(standalone).hidden);
  EXPECT([standalone.title isEqualToString:@"Ready"]);

  // 6. Standard NvAppleContainerView path for nv.pressable: preserves children, a11y, focusable, disabled guard.
  NSView *pressable = [v nativeViewForNodeId:LiveButtonApp::kPressable];
  EXPECT([pressable isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![pressable isKindOfClass:[NSButton class]]);
  EXPECT(((NvAppleContainerView *)pressable).nvFocusable);
  NSView *pressChild = [v nativeViewForNodeId:LiveButtonApp::kPressableChild];
  EXPECT(pressChild != nil && pressChild.superview == pressable);
  EXPECT([pressable.accessibilityRole isEqualToString:NSAccessibilityButtonRole]);
  EXPECT(pressable.accessibilityEnabled == YES);
  EXPECT(nv::apple::takes_node_presses(pressable));

  NSView *disPressable = [v nativeViewForNodeId:LiveButtonApp::kDisabledPressable];
  EXPECT([disPressable isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(!((NvAppleContainerView *)disPressable).nvFocusable);
  EXPECT(disPressable.accessibilityEnabled == NO);
  EXPECT(!nv::apple::takes_node_presses(disPressable));

  // 7. Teardown cleanly detaches targets with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(standalone.target == nil);
  EXPECT(standalone.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_variants_sizes_roles_loading_and_style_forwarding();
    test_live_press_dedup_children_swaps_incremental_and_pressable();
    std::printf("apple_button_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
