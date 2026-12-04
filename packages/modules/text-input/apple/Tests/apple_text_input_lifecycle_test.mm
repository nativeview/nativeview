// Extended Apple (`nve::text_input_apple`) lifecycle, chrome-only incremental update, silent-IME,
// VoiceOver/NSAccessibility, `nve.text_input.value_gen`, and teardown safety tests.

#import "NveAppleTextInputPlugin.h"
#import "NveMacInputField.h"
#import "macos_test_support.hpp"

#include <nve/text_input/nve_text_input_tables.generated.h>

#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <memory>
#include <string>
#include <vector>

namespace {

uint32_t f32_bits(float v) noexcept { return std::bit_cast<uint32_t>(v); }

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL (lifecycle) line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

uint8_t core_slot(uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); }

constexpr uint8_t kTextInputSlot = 20u;

void declare_tables_with_text_input(Nve2FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NVE_TABLE_TEXT_INPUT_KEY},
      Key64{NVE_TABLE_TEXT_INPUT_SCHEMA_HASH},
      kTextInputSlot,
      NVE_TABLE_TEXT_INPUT_DENSE == 0,
      static_cast<uint16_t>(NVE_TABLE_TEXT_INPUT_FLAGS),
      NVE_TABLE_TEXT_INPUT_DEFAULTS,
      NVE_TABLE_TEXT_INPUT_WORD_EFFECTS,
      NVE_TABLE_TEXT_INPUT_STR_WORDS,
      NVE_TABLE_TEXT_INPUT_RESOURCE_WORDS,
      "nve.text_input",
      static_cast<uint8_t>(NVE_TABLE_TEXT_INPUT_REALIZATION_PRIORITY),
  });
}

/// Counting decorator over `make_text_input_view_component()` proving each mount / chrome-only /
/// table-only / combined update invokes `update_view` at most once per sync pass.
class CountingTextInputPlugin final : public nve::apple::NativeViewComponent {
 public:
  explicit CountingTextInputPlugin(std::shared_ptr<nve::apple::NativeViewComponent> inner)
      : inner_(std::move(inner)) {}
  uint64_t table_key() const noexcept override { return inner_->table_key(); }
  int32_t priority() const noexcept override { return inner_->priority(); }
  void bind(const nve::host::SceneReader &scene) noexcept override { inner_->bind(scene); }
  void clear() noexcept override { inner_->clear(); }
  uint8_t subtag(uint32_t idx) const noexcept override { return inner_->subtag(idx); }
  bool needs_view_data() const noexcept override { return inner_->needs_view_data(); }
  uint32_t resource_id(uint32_t idx) const noexcept override { return inner_->resource_id(idx); }
  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    ++create_count;
    return inner_->create_view(ctx);
  }
  void update_view(NvePlatformView *_Nonnull view, const nve::apple::TablePluginContext &ctx) override {
    ++update_count;
    inner_->update_view(view, ctx);
  }
  void destroy_view(NvePlatformView *_Nonnull view, uint32_t id) override { inner_->destroy_view(view, id); }
  bool focus_view(NvePlatformView *_Nonnull view) override { return inner_->focus_view(view); }
  bool blur_view(NvePlatformView *_Nonnull view) override { return inner_->blur_view(view); }
  bool is_view_focused(NvePlatformView *_Nonnull view) const override { return inner_->is_view_focused(view); }

  uint32_t create_count = 0u;
  uint32_t update_count = 0u;

 private:
  std::shared_ptr<nve::apple::NativeViewComponent> inner_;
};

void fire_did_begin(NSTextField *field) {
  [field.delegate controlTextDidBeginEditing:[NSNotification notificationWithName:NSControlTextDidBeginEditingNotification
                                                                           object:field]];
}

void fire_did_change(NSTextField *field, NSTextView *editor = nil) {
  NSDictionary *info = editor != nil ? @{@"NSFieldEditor" : editor} : nil;
  [field.delegate controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification
                                                                     object:field
                                                                   userInfo:info]];
}

bool color_close(NSColor *color, CGFloat r, CGFloat g, CGFloat b) {
  NSColor *srgb = [color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (srgb == nil) return false;
  return std::fabs(srgb.redComponent - r) < 0.02 && std::fabs(srgb.greenComponent - g) < 0.02 &&
         std::fabs(srgb.blueComponent - b) < 0.02;
}

void test_chrome_only_incremental_updates_and_single_update_view() {
  auto counter = std::make_shared<CountingTextInputPlugin>(nve::text_input::apple::make_text_input_view_component());
  RCTNveMacComponentView *v = make_view();
  [v registerTablePlugin:counter];

  // Frame 1: root(1) -> container(2, typography #112233, 18pt) -> input(3, no own typography).
  {
    Nve2FrameBuilder b(1u);
    declare_tables_with_text_input(b);
    b.create_nodes({1u, 2u, 3u});
    std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> typ{};
    std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), typ.begin());
    const uint32_t tMask = set_field(typ, NVE_TABLE_TYPOGRAPHY_COLOR, 0xFF332211u) |
                           set_field(typ, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, f32_bits(18.0f));
    typ[0] |= (1u << NVE_TABLE_TYPOGRAPHY_COLOR.explicit_bit) | (1u << NVE_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit);
    b.patch(core_slot(NVE_TABLE_TYPOGRAPHY_KEY), 2u, tMask | 1u, typ);

    std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> ti{};
    std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), ti.begin());
    b.patch(kTextInputSlot, 3u, 0u, ti);
    b.set_string(kTextInputSlot, 3u, NVE_TABLE_TEXT_INPUT_VALUE.word, "hello");
    b.set_string(kTextInputSlot, 3u, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, "Name");
    b.set_children(1u, {2u}).set_children(2u, {3u});
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  NSTextField *field = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([field isKindOfClass:[NveInputTextField class]]);
  EXPECT(counter->create_count == 1u);
  EXPECT(counter->update_count == 1u);
  EXPECT(std::fabs(field.font.pointSize - 18.0) < 0.1);
  EXPECT(color_close(field.textColor, 0x11 / 255.0, 0x22 / 255.0, 0x33 / 255.0));

  // Frame 2: ancestor-only `nve.typography` mutation (NO `nve.text_input` patch) cascades to mounted input.
  counter->update_count = 0u;
  {
    Nve2FrameBuilder b(2u);
    std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> typ{};
    std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), typ.begin());
    const uint32_t tMask = set_field(typ, NVE_TABLE_TYPOGRAPHY_COLOR, 0xFF0000CCu) |
                           set_field(typ, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, f32_bits(24.0f));
    typ[0] |= (1u << NVE_TABLE_TYPOGRAPHY_COLOR.explicit_bit) | (1u << NVE_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit);
    b.patch(core_slot(NVE_TABLE_TYPOGRAPHY_KEY), 2u, tMask | 1u, typ);
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(counter->update_count == 1u);
  EXPECT(std::fabs(field.font.pointSize - 24.0) < 0.1);
  EXPECT(color_close(field.textColor, 0xCC / 255.0, 0.0, 0.0));

  // Frame 3: direct `nve.typography` on input (NO `nve.text_input` patch) overrides size while keeping inherited color.
  counter->update_count = 0u;
  {
    Nve2FrameBuilder b(3u);
    std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> typ{};
    std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), typ.begin());
    const uint32_t tMask = set_field(typ, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, f32_bits(30.0f)) |
                           set_field(typ, NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);
    typ[0] |= (1u << NVE_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit) | (1u << NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT.explicit_bit);
    b.patch(core_slot(NVE_TABLE_TYPOGRAPHY_KEY), 3u, tMask | 1u, typ);
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(counter->update_count == 1u);
  EXPECT(std::fabs(field.font.pointSize - 30.0) < 0.1);
  EXPECT(color_close(field.textColor, 0xCC / 255.0, 0.0, 0.0));

  // Frame 4: chrome-only `disabled` + `visual` + `accessibility` (NO `nve.text_input` patch).
  counter->update_count = 0u;
  {
    Nve2FrameBuilder b(4u);
    std::array<uint32_t, NVE_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NVE_TABLE_INTERACTION_DEFAULTS), std::end(NVE_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(core_slot(NVE_TABLE_INTERACTION_KEY), 3u, set_field(inter, NVE_TABLE_INTERACTION_DISABLED, 1u), inter);

    std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), vis.begin());
    const uint32_t vMask = set_field(vis, NVE_TABLE_VISUAL_BORDER_RADIUS, f32_bits(6.0f)) |
                           set_field(vis, NVE_TABLE_VISUAL_BACKGROUND, 0xFF664422u);
    b.patch(core_slot(NVE_TABLE_VISUAL_KEY), 3u, vMask, vis);

    std::array<uint32_t, NVE_TABLE_ACCESSIBILITY_WORDS> a11y{};
    std::copy(std::begin(NVE_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NVE_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    b.patch(core_slot(NVE_TABLE_ACCESSIBILITY_KEY), 3u, 0u, a11y);
    b.set_string(core_slot(NVE_TABLE_ACCESSIBILITY_KEY), 3u, NVE_TABLE_ACCESSIBILITY_LABEL.word, "Custom Label");
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(counter->update_count == 1u);
  EXPECT(!field.enabled && !field.editable && !field.selectable);
  EXPECT([field.accessibilityLabel isEqualToString:@"Custom Label"]);

  // Frame 5: combined `visual` + `text_input` update still invokes `update_view` strictly once (Finding #2).
  counter->update_count = 0u;
  {
    Nve2FrameBuilder b(5u);
    std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(core_slot(NVE_TABLE_VISUAL_KEY), 3u, set_field(vis, NVE_TABLE_VISUAL_OPACITY, f32_bits(0.8f)), vis);
    b.set_string(kTextInputSlot, 3u, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, "Updated");
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(counter->update_count == 1u);
  EXPECT([field.placeholderString isEqualToString:@"Updated"]);
}

struct SilentImeApp {
  static constexpr uint32_t kInput = 2u;
  static inline std::vector<std::pair<uint32_t, std::string>> events;
  static inline bool dirty_next = false;

  bool built = false;
  bool dirty = true;
  std::string value = "hello";
  std::string placeholder = "Type";
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch};
    return id == NVE_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NveAppHandle create(uint32_t) { return new SilentImeApp(); }
  static void destroy(NveAppHandle h) { delete static_cast<SilentImeApp *>(h); }

  static NveBufferSlice render(NveAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<SilentImeApp *>(h);
    if (!app->dirty) return NveBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nve2FrameBuilder b(frame_id);
    if (!app->built) {
      app->built = true;
      declare_tables_with_text_input(b);
      b.create_nodes({1u, kInput});
      std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> ti{};
      std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), ti.begin());
      b.patch(kTextInputSlot, kInput, 0u, ti);
      b.set_string(kTextInputSlot, kInput, NVE_TABLE_TEXT_INPUT_VALUE.word, app->value);
      b.set_string(kTextInputSlot, kInput, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, app->placeholder);
      b.set_children(1u, {kInput});
    } else {
      b.set_string(kTextInputSlot, kInput, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, app->placeholder);
      b.set_string(kTextInputSlot, kInput, NVE_TABLE_TEXT_INPUT_VALUE.word, app->value);
    }
    app->frame = b.finish();
    return NveBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NveAppHandle h, NveEventBatch batch) {
    auto *app = static_cast<SilentImeApp *>(h);
    for (const NveEvent &ev : nve::host::batch_events(batch)) {
      if (ev.table == NVE_TABLE_TEXT_INPUT_KEY) {
        const std::string text(nve::host::event_text(ev, batch));
        events.emplace_back(ev.event, text);
        if (ev.event == NVE_TEXT_INPUT_EVENT_CHANGE) {
          app->value = text;
          app->dirty = true;
        }
      } else if (ev.table == NVE_TABLE_CUSTOM) {
        app->placeholder = "Refreshed";
        app->dirty = true;
      }
    }
    if (dirty_next) {
      dirty_next = false;
      app->dirty = true;
    }
    return app->dirty ? 1u : 0u;
  }
};

void test_silent_ime_end_during_frame_update_preserves_commit() {
  SilentImeApp::events.clear();
  RCTNveMacComponentView *v = make_view();
  auto counter = std::make_shared<CountingTextInputPlugin>(nve::text_input::apple::make_text_input_view_component());
  [v registerTablePlugin:counter];
  EXPECT([v attachNveInterface:&SilentImeApp::get_interface surfaceId:91u]);

  NSTextField *field = (NSTextField *)[v nativeViewForNodeId:SilentImeApp::kInput];
  EXPECT([field isKindOfClass:[NveInputTextField class]]);
  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 300, 120)
                                              styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
  win.releasedWhenClosed = NO;
  win.contentView = v;
  EXPECT([win makeFirstResponder:field]);
  NSTextView *ed = (NSTextView *)field.currentEditor;
  EXPECT([ed isKindOfClass:[NSTextView class]]);

  // Start IME composition ("hello" + marked "ni").
  ed.string = @"hello";
  [ed setMarkedText:@"ni" selectedRange:NSMakeRange(7, 0) replacementRange:NSMakeRange(5, 0)];
  fire_did_change(field, ed);
  SilentImeApp::events.clear();

  // End IME silently WITHOUT firing controlTextDidChange: committed text is "hello你".
  [ed setMarkedText:@"你" selectedRange:NSMakeRange(6, 0) replacementRange:ed.markedRange];
  [ed unmarkText];
  EXPECT(!ed.hasMarkedText);
  EXPECT([field.stringValue isEqualToString:@"hello你"]);

  // Trigger a combined frame update carrying the pre-commit app value ("hello") + new placeholder.
  counter->update_count = 0u;
  [v.nveHost dispatchCustomEvent:@"ping" onNodeId:1u];
  EXPECT(counter->update_count == 1u);
  // Committed text MUST be preserved (not clobbered back to "hello" by a double update_view!).
  EXPECT([field.stringValue isEqualToString:@"hello你"]);

  // Pumping the main run loop delivers the deferred [CompositionEnd("你"), Change("hello你")].
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
  EXPECT([field.stringValue isEqualToString:@"hello你"]);
  EXPECT(SilentImeApp::events.size() == 2u);
  if (SilentImeApp::events.size() == 2u) {
    EXPECT(SilentImeApp::events[0].first == NVE_TEXT_INPUT_EVENT_COMPOSITION_END &&
           SilentImeApp::events[0].second == "你");
    EXPECT(SilentImeApp::events[1].first == NVE_TEXT_INPUT_EVENT_CHANGE &&
           SilentImeApp::events[1].second == "hello你");
  }
}

void test_accessibility_voiceover_password_and_multiline() {
  RCTNveMacComponentView *v = make_view();
  [v registerTablePlugin:nve::text_input::apple::make_text_input_view_component()];

  Nve2FrameBuilder b(1u);
  declare_tables_with_text_input(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u});

  auto add_ti = [&](uint32_t id, const char *ph, bool sec, bool multi, uint32_t kind) {
    std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    const uint32_t mask = set_field(row, NVE_TABLE_TEXT_INPUT_SECURE, sec ? 1u : 0u) |
                          set_field(row, NVE_TABLE_TEXT_INPUT_MULTILINE, multi ? 1u : 0u) |
                          set_field(row, NVE_TABLE_TEXT_INPUT_INPUT_KIND, kind);
    b.patch(kTextInputSlot, id, mask, row);
    b.set_string(kTextInputSlot, id, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, ph);
  };
  add_ti(2u, "Email", false, false, NVE_INPUT_KIND_EMAIL);
  add_ti(3u, "Email", false, false, NVE_INPUT_KIND_EMAIL);
  std::array<uint32_t, NVE_TABLE_ACCESSIBILITY_WORDS> a11y{};
  std::copy(std::begin(NVE_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NVE_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
  b.patch(core_slot(NVE_TABLE_ACCESSIBILITY_KEY), 3u, 0u, a11y);
  b.set_string(core_slot(NVE_TABLE_ACCESSIBILITY_KEY), 3u, NVE_TABLE_ACCESSIBILITY_LABEL.word, "Work Email");

  add_ti(4u, "Notes", false, true, NVE_INPUT_KIND_TEXT);
  // input_kind == PASSWORD with secure=false && multiline=true MUST be masked & single-line (Finding #5).
  add_ti(5u, "Passphrase", false, true, NVE_INPUT_KIND_PASSWORD);
  b.set_children(1u, {2u, 3u, 4u, 5u});
  const auto raw = b.finish();
  EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSTextField *f2 = (NSTextField *)[v nativeViewForNodeId:2u];
  EXPECT(f2.accessibilityElement == YES);
  EXPECT([f2.accessibilityRole isEqualToString:NSAccessibilityTextFieldRole]);
  EXPECT([f2.accessibilityLabel isEqualToString:@"Email"]);

  NSTextField *f3 = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([f3.accessibilityLabel isEqualToString:@"Work Email"]);

  NSTextField *f4 = (NSTextField *)[v nativeViewForNodeId:4u];
  EXPECT(f4.accessibilityElement == YES);
  EXPECT([f4.accessibilityRole isEqualToString:NSAccessibilityTextAreaRole]);
  EXPECT(!f4.usesSingleLineMode);

  NSTextField *f5 = (NSTextField *)[v nativeViewForNodeId:5u];
  EXPECT([f5 isKindOfClass:[NveSecureInputTextField class]]);
  EXPECT(f5.usesSingleLineMode == YES);
  EXPECT([f5.accessibilityRole isEqualToString:NSAccessibilityTextFieldRole]);
  EXPECT([f5.accessibilityLabel isEqualToString:@"Passphrase"]);
}

void test_value_generation_app_reset_roundtrip() {
  RCTNveMacComponentView *v = make_view();
  [v registerTablePlugin:nve::text_input::apple::make_text_input_view_component()];

  // Frame 1: initial publish value="abc", value_gen=1.
  {
    Nve2FrameBuilder b(1u);
    declare_tables_with_text_input(b);
    b.create_nodes({1u, 2u});
    std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    const uint32_t mask = set_field(row, NVE_TABLE_TEXT_INPUT_VALUE_GEN, 1u);
    b.patch(kTextInputSlot, 2u, mask, row);
    b.set_string(kTextInputSlot, 2u, NVE_TABLE_TEXT_INPUT_VALUE.word, "abc");
    b.set_children(1u, {2u});
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  NSTextField *field = (NSTextField *)[v nativeViewForNodeId:2u];
  EXPECT([field.stringValue isEqualToString:@"abc"]);

  // User types "abcd" locally (app has not answered yet; app_value is still "abc").
  field.stringValue = @"abcd";
  fire_did_change(field);

  // Frame 2: non-value edit (placeholder only) keeps value_gen == 1 -> must NOT clobber "abcd".
  {
    Nve2FrameBuilder b(2u);
    b.set_string(kTextInputSlot, 2u, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, "Hint");
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT([field.stringValue isEqualToString:@"abcd"]);

  // Frame 3: bumping `nve.text_input.value_gen` (1 -> 2) with the SAME string "abc" without
  // recreating the view MUST snap the native field back to "abc".
  {
    Nve2FrameBuilder b(3u);
    std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    const uint32_t mask = set_field(row, NVE_TABLE_TEXT_INPUT_VALUE_GEN, 2u);
    b.patch(kTextInputSlot, 2u, mask, row);
    const auto raw = b.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  __block uint32_t gen3 = 0u;
  EXPECT([v.nveHost withSceneReader:^(const nve::host::SceneReader &scene) {
    nve::host::BoundTable tbl;
    tbl.bind(scene, NVE_TABLE_TEXT_INPUT_DESC);
    if (tbl.has(2u)) gen3 = tbl.at(2u).bits(NVE_TABLE_TEXT_INPUT_VALUE_GEN);
  }]);
  EXPECT(gen3 == 2u);
  EXPECT([v nativeViewForNodeId:2u] == field);
  EXPECT([field.stringValue isEqualToString:@"abc"]);
}

struct DirtyOnBlurApp {
  static constexpr uint32_t kInputA = 2u;
  static constexpr uint32_t kInputB = 3u;
  static inline int blur_events = 0;
  static inline int comp_end_events = 0;
  static inline int batch_count = 0;
  static inline int render_after_blur = 0;

  bool built = false;
  bool dirty = true;
  int blur_seq = 0;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch};
    return id == NVE_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NveAppHandle create(uint32_t) { return new DirtyOnBlurApp(); }
  static void destroy(NveAppHandle h) { delete static_cast<DirtyOnBlurApp *>(h); }

  static NveBufferSlice render(NveAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<DirtyOnBlurApp *>(h);
    if (!app->dirty) return NveBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nve2FrameBuilder b(frame_id);
    if (!app->built) {
      app->built = true;
      declare_tables_with_text_input(b);
      b.create_nodes({1u, kInputA, kInputB});
      std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> row{};
      std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
      b.patch(kTextInputSlot, kInputA, 0u, row);
      b.patch(kTextInputSlot, kInputB, 0u, row);
      b.set_string(kTextInputSlot, kInputA, NVE_TABLE_TEXT_INPUT_VALUE.word, "a");
      b.set_string(kTextInputSlot, kInputB, NVE_TABLE_TEXT_INPUT_VALUE.word, "b");
      b.set_children(1u, {kInputA, kInputB});
    } else {
      ++render_after_blur;
      b.set_string(kTextInputSlot, kInputB, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word,
                   "blur-" + std::to_string(app->blur_seq));
    }
    app->frame = b.finish();
    return NveBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NveAppHandle h, NveEventBatch batch) {
    auto *app = static_cast<DirtyOnBlurApp *>(h);
    ++batch_count;
    for (const NveEvent &ev : nve::host::batch_events(batch)) {
      if (ev.table == NVE_TABLE_TEXT_INPUT_KEY && ev.event == NVE_TEXT_INPUT_EVENT_COMPOSITION_END) {
        ++comp_end_events;
      } else if (ev.table == NVE_TABLE_INTERACTION && ev.event == NVE_INTERACTION_EVENT_BLUR) {
        ++blur_events;
        ++app->blur_seq;
        app->dirty = true;  // forces renderFrame -> syncNativeViewsFromHost!
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void test_clear_native_views_dirty_on_blur_teardown_and_mac_blur_guard() {
  DirtyOnBlurApp::blur_events = 0;
  DirtyOnBlurApp::comp_end_events = 0;
  DirtyOnBlurApp::batch_count = 0;
  DirtyOnBlurApp::render_after_blur = 0;

  auto plugin = nve::text_input::apple::make_text_input_view_component();
  RCTNveMacComponentView *v = make_view();
  [v registerTablePlugin:plugin];
  EXPECT([v attachNveInterface:&DirtyOnBlurApp::get_interface surfaceId:92u]);

  NSTextField *fA = (NSTextField *)[v nativeViewForNodeId:DirtyOnBlurApp::kInputA];
  NSTextField *fB = (NSTextField *)[v nativeViewForNodeId:DirtyOnBlurApp::kInputB];
  EXPECT([fA isKindOfClass:[NveInputTextField class]] && [fB isKindOfClass:[NveInputTextField class]]);

  // Finding #9: macOS blur_view on an unfocused field returns false and keeps the focused field focused.
  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 300, 120)
                                              styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
  win.releasedWhenClosed = NO;
  win.contentView = v;
  EXPECT(plugin->focus_view(fA));
  EXPECT(plugin->is_view_focused(fA) && !plugin->is_view_focused(fB));
  EXPECT(!plugin->blur_view(fB));
  EXPECT(plugin->is_view_focused(fA));

  // Focus + compose on fA, then clearNativeNodeViews while app dirties on blur (Finding #3).
  fire_did_begin(fA);
  NSTextView *ed = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 100, 24)];
  ed.string = @"a";
  [ed setMarkedText:@"x" selectedRange:NSMakeRange(2, 0) replacementRange:NSMakeRange(1, 0)];
  fA.stringValue = @"ax";
  fire_did_change(fA, ed);

  DirtyOnBlurApp::blur_events = 0;
  DirtyOnBlurApp::comp_end_events = 0;
  DirtyOnBlurApp::batch_count = 0;
  DirtyOnBlurApp::render_after_blur = 0;

  // Must NOT re-enter `_tree.sync()` synchronously inside `_tree.clear()`!
  [v.nveHost clearNativeNodeViews];
  EXPECT(DirtyOnBlurApp::batch_count == 0);
  EXPECT(DirtyOnBlurApp::blur_events == 0);
  EXPECT([v nativeViewForNodeId:DirtyOnBlurApp::kInputA] == nil);

  // Next main-queue turn delivers the atomic [CompositionEnd, Blur] batch cleanly.
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
  EXPECT(DirtyOnBlurApp::batch_count == 1);
  EXPECT(DirtyOnBlurApp::comp_end_events == 1);
  EXPECT(DirtyOnBlurApp::blur_events == 1);
  EXPECT(DirtyOnBlurApp::render_after_blur >= 1);

  // Teardown suppresses deferred events so a destroyed session never ticks (Finding #3).
  NSTextField *fA2 = (NSTextField *)[v nativeViewForNodeId:DirtyOnBlurApp::kInputA];
  EXPECT(fA2 != nil);
  fire_did_begin(fA2);
  DirtyOnBlurApp::blur_events = 0;
  DirtyOnBlurApp::batch_count = 0;
  [v.nveHost teardownSession];
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
  EXPECT(DirtyOnBlurApp::batch_count == 0);
  EXPECT(DirtyOnBlurApp::blur_events == 0);
}

}  // namespace

void run_apple_text_input_lifecycle_tests() {
  test_chrome_only_incremental_updates_and_single_update_view();
  test_silent_ime_end_during_frame_update_preserves_commit();
  test_accessibility_voiceover_password_and_multiline();
  test_value_generation_app_reset_roundtrip();
  test_clear_native_views_dirty_on_blur_teardown_and_mac_blur_guard();
}
