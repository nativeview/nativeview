// Standalone Apple (`nve::text_input_apple`) plugin & hints verification:
// - All 16 autofill hints, QuickType autocorrect rule, inputMode precedence, secure PIN keypad,
//   and grapheme-safe maxLength replacement guard.
// - Decoupled `read_only` vs `disabled`, `placeholder`, `secure` (`NveSecureInputTextField`) and
//   `multiline` subtag view recreation, and CSS content-box placement.
// - Real AppKit `NSTextField` delegate controlled-edit echo suppression (`A -> B -> A`),
//   transform/reject snap-back, caret preservation, IME composition (`CompositionStart` ->
//   `CompositionUpdate` -> atomic `[CompositionEnd, Change]`, zero UAF on sync node removal,
//   strict prefix deletion, silent IME end on update), `max_length` clamping, submit guards
//   (suppressed during IME and when `read_only`/`disabled`), focus/blur lifecycle, and detach cleanup.

#import "NveAppleTextInputHints.h"
#import "NveAppleTextInputPlugin.h"
#import "NveMacInputField.h"
#import "macos_test_support.hpp"

#include <nve/text_input/nve_text_input_tables.generated.h>

#include <algorithm>
#include <array>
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

RCTNveMacComponentView *make_text_input_view() {
  RCTNveMacComponentView *v = make_view();
  [v registerTablePlugin:nve::text_input::apple::make_text_input_view_component()];
  return v;
}

void fire_did_begin(NSTextField *field) {
  [field.delegate controlTextDidBeginEditing:[NSNotification notificationWithName:NSControlTextDidBeginEditingNotification
                                                                           object:field]];
}

void fire_did_end(NSTextField *field) {
  [field.delegate controlTextDidEndEditing:[NSNotification notificationWithName:NSControlTextDidEndEditingNotification
                                                                         object:field]];
}

void fire_did_change(NSTextField *field, NSTextView *editor = nil) {
  NSDictionary *info = editor != nil ? @{@"NSFieldEditor" : editor} : nil;
  [field.delegate controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification
                                                                     object:field
                                                                   userInfo:info]];
}

BOOL fire_submit(NSTextField *field, NSTextView *editor = nil) {
  return [field.delegate control:field textView:editor doCommandBySelector:@selector(insertNewline:)];
}

void test_all_16_autofill_hints_and_quicktype_autocorrect() {
  using namespace nve::text_input::apple;
  {
    TextInputHintsInput absent{};
    const ResolvedTextInputHints h = resolve_text_input_hints(absent);
    EXPECT(!h.autofill_hint.has_value());
    EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
    EXPECT(!h.suppress_inline_prediction);
    EXPECT(mac_content_type_for_autofill(h.autofill_hint) == nil);
  }
  for (uint8_t hint = NVE_AUTOFILL_HINT_OFF; hint <= NVE_AUTOFILL_HINT_CC_CSC; ++hint) {
    TextInputHintsInput in{};
    in.autofill_hint = hint;
    const ResolvedTextInputHints h = resolve_text_input_hints(in);
    EXPECT(h.autofill_hint.has_value() && *h.autofill_hint == hint);
    if (hint == NVE_AUTOFILL_HINT_OFF) {
      EXPECT(mac_content_type_for_autofill(hint) == nil);
      EXPECT(h.autocorrect == ResolvedAutocorrect::No);
      EXPECT(h.suppress_inline_prediction);
    } else {
      if (@available(macOS 14.0, *)) EXPECT(mac_content_type_for_autofill(hint) != nil);
      EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
      EXPECT(!h.suppress_inline_prediction);
    }
  }
  EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_USERNAME) == NSTextContentTypeUsername);
  EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CURRENT_PASSWORD) == NSTextContentTypePassword);
  EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_ONE_TIME_CODE) == NSTextContentTypeOneTimeCode);
  if (@available(macOS 14.0, *)) {
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_EMAIL) == NSTextContentTypeEmailAddress);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_NEW_PASSWORD) == NSTextContentTypeNewPassword);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CC_NUMBER) == NSTextContentTypeCreditCardNumber);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CC_EXP) == NSTextContentTypeCreditCardExpiration);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CC_CSC) == NSTextContentTypeCreditCardSecurityCode);
  }
}

void test_input_mode_precedence_secure_pin_and_max_length_guard() {
  using namespace nve::text_input::apple;
  {
    TextInputHintsInput in{};
    in.input_kind = NVE_INPUT_KIND_TEXT;
    in.input_mode = NVE_INPUT_MODE_NUMERIC;
    const auto h = resolve_text_input_hints(in);
    EXPECT(h.keyboard == ResolvedKeyboardKind::NumberPad);
    EXPECT(h.return_key == ResolvedReturnKey::Done);
    EXPECT(h.autocap == ResolvedAutocap::None);
    EXPECT(h.autocorrect == ResolvedAutocorrect::No);
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NVE_INPUT_MODE_DECIMAL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::DecimalPad);
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NVE_INPUT_MODE_SEARCH;
    const auto h = resolve_text_input_hints(in);
    EXPECT(h.keyboard == ResolvedKeyboardKind::WebSearch);
    EXPECT(h.return_key == ResolvedReturnKey::Search);
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NVE_INPUT_MODE_SEARCH;
    in.multiline = true;
    EXPECT(resolve_text_input_hints(in).return_key == ResolvedReturnKey::Default);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NVE_INPUT_KIND_EMAIL;
    const auto h = resolve_text_input_hints(in);
    EXPECT(h.keyboard == ResolvedKeyboardKind::Email && h.autocap == ResolvedAutocap::None);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NVE_INPUT_KIND_TEL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::Phone);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NVE_INPUT_KIND_URL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::Url);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NVE_INPUT_KIND_NUMBER;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::DecimalPad);
  }
  {
    TextInputHintsInput in{};
    in.secure_text_entry = true;
    in.input_mode = NVE_INPUT_MODE_NUMERIC;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::NumberPad);
  }
  {
    TextInputHintsInput in{};
    in.secure_text_entry = true;
    in.input_mode = NVE_INPUT_MODE_EMAIL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::Default);
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NVE_INPUT_MODE_NUMERIC;
    in.autofill_hint = NVE_AUTOFILL_HINT_ONE_TIME_CODE;
    const auto h = resolve_text_input_hints(in);
    EXPECT(h.keyboard == ResolvedKeyboardKind::NumberPad);
    EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
    EXPECT(h.autocap == ResolvedAutocap::None);
  }

  EXPECT(should_allow_text_input_replacement(@"12345", NSMakeRange(5, 0), @"6", 6, NO) == YES);
  EXPECT(should_allow_text_input_replacement(@"123456", NSMakeRange(6, 0), @"7", 6, NO) == NO);
  EXPECT(should_allow_text_input_replacement(@"123456", NSMakeRange(5, 1), @"", 6, NO) == YES);
  EXPECT(should_allow_text_input_replacement(@"123456", NSMakeRange(6, 0), @"あ", 6, YES) == YES);
  NSString *emoji = @"\U0001F468\u200D\U0001F469\u200D\U0001F467";
  EXPECT(should_allow_text_input_replacement(@"ab", NSMakeRange(2, 0), emoji, 3, NO) == YES);
  EXPECT(should_allow_text_input_replacement(@"abc", NSMakeRange(3, 0), emoji, 3, NO) == NO);
  EXPECT(should_allow_text_input_replacement(@"", NSMakeRange(0, 0), @"12345678", 6, NO) == YES);
  EXPECT(should_allow_text_input_replacement(@"1234", NSMakeRange(4, 0), @"5678", 6, NO) == YES);
}

void test_mounted_props_subtag_recreation_and_async_echo_suppression() {
  // 1. Decoupled read_only vs disabled, placeholder, autofill contentType, and secure/multiline subtag switching.
  Nve2FrameBuilder b(1u);
  declare_tables_with_text_input(b);
  b.create_nodes({1u, 2u, 3u});
  std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> ro{};
  std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), ro.begin());
  const uint32_t roMask = set_field(ro, NVE_TABLE_TEXT_INPUT_READ_ONLY, 1u) |
                          set_field(ro, NVE_TABLE_TEXT_INPUT_AUTOFILL, NVE_AUTOFILL_HINT_USERNAME);
  b.patch(kTextInputSlot, 2u, roMask, ro);
  b.set_string(kTextInputSlot, 2u, NVE_TABLE_TEXT_INPUT_VALUE.word, "readonly-val");
  b.set_string(kTextInputSlot, 2u, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, "User");

  std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> rw{};
  std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), rw.begin());
  b.patch(kTextInputSlot, 3u, 0u, rw);
  b.set_string(kTextInputSlot, 3u, NVE_TABLE_TEXT_INPUT_VALUE.word, "a");
  b.set_children(1u, {2u, 3u});
  const std::vector<uint8_t> raw1 = b.finish();

  RCTNveMacComponentView *v = make_text_input_view();
  EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);
  NSTextField *roField = (NSTextField *)[v nativeViewForNodeId:2u];
  EXPECT([roField isKindOfClass:[NveInputTextField class]]);
  EXPECT(roField.enabled && !roField.editable && roField.selectable);
  EXPECT([roField.stringValue isEqualToString:@"readonly-val"]);
  EXPECT([roField.placeholderString isEqualToString:@"User"]);
  EXPECT(roField.contentType == NSTextContentTypeUsername);
  EXPECT(!fire_submit(roField));  // readOnly blocks submit

  NSTextField *rwField = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([rwField isKindOfClass:[NveInputTextField class]]);
  EXPECT([rwField.stringValue isEqualToString:@"a"]);

  // 2. Async `A -> B -> A` echo suppression + IME guard + deferred reset flush on cancel.
  rwField.stringValue = @"ab";
  fire_did_change(rwField);
  rwField.stringValue = @"a";
  fire_did_change(rwField);

  auto publish_rw = [&](uint64_t rev, const char *val, bool secure = false, bool multiline = false,
                        uint32_t value_gen = 0u) {
    Nve2FrameBuilder f(rev);
    std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    const uint32_t mask = set_field(row, NVE_TABLE_TEXT_INPUT_SECURE, secure ? 1u : 0u) |
                          set_field(row, NVE_TABLE_TEXT_INPUT_MULTILINE, multiline ? 1u : 0u) |
                          set_field(row, NVE_TABLE_TEXT_INPUT_VALUE_GEN, value_gen);
    f.patch(kTextInputSlot, 3u, mask, row);
    f.set_string(kTextInputSlot, 3u, NVE_TABLE_TEXT_INPUT_VALUE.word, val);
    const std::vector<uint8_t> bytes = f.finish();
    EXPECT([v.nveHost submitNve2Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]]);
  };

  // Unrelated frame still carrying "a", then delayed echo "ab", then "a": never clobbers shown "a".
  publish_rw(2u, "a");
  EXPECT([rwField.stringValue isEqualToString:@"a"]);
  publish_rw(3u, "ab");
  EXPECT([rwField.stringValue isEqualToString:@"a"]);
  publish_rw(4u, "a");
  EXPECT([rwField.stringValue isEqualToString:@"a"]);

  // Explicit `value_gen` bump resets the widget even when `value` matches last published "a".
  rwField.stringValue = @"local-edit";
  fire_did_change(rwField);
  publish_rw(41u, "a", /*secure=*/false, /*multiline=*/false, /*value_gen=*/1u);
  EXPECT([rwField.stringValue isEqualToString:@"a"]);

  // IME composition guard with real NSTextView marked text: server reset deferred until cancel.
  NSTextView *imeEditor = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 100, 24)];
  imeEditor.string = @"a";
  [imeEditor setMarkedText:@"ni" selectedRange:NSMakeRange(2, 0) replacementRange:NSMakeRange(1, 0)];
  rwField.stringValue = @"ani";
  fire_did_change(rwField, imeEditor);
  EXPECT(!fire_submit(rwField, imeEditor));  // Return suppressed during IME

  // Genuine non-IME publish overwrites when not composing; cancel IME back to "a" flushes deferred reset.
  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 300, 120)
                                              styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
  win.releasedWhenClosed = NO;
  win.contentView = v;
  EXPECT([win makeFirstResponder:rwField]);
  NSTextView *realEditor = (NSTextView *)rwField.currentEditor;
  EXPECT([realEditor isKindOfClass:[NSTextView class]]);
  realEditor.string = @"a";
  [realEditor setMarkedText:@"ni" selectedRange:NSMakeRange(2, 0) replacementRange:NSMakeRange(1, 0)];
  EXPECT(realEditor.hasMarkedText);
  fire_did_change(rwField, realEditor);
  publish_rw(5u, "reset");
  EXPECT([rwField.stringValue isEqualToString:@"ani"]);  // active IME preedit NOT clobbered
  // Cancel IME preedit back to "a" (matching Escape: replace marked range with empty, then unmark).
  [realEditor setMarkedText:@"" selectedRange:NSMakeRange(1, 0) replacementRange:realEditor.markedRange];
  [realEditor unmarkText];
  fire_did_change(rwField, realEditor);
  EXPECT([rwField.stringValue isEqualToString:@"reset"]);  // deferred reset flushed on IME cancel

  // 3. Subtag toggles recreate `NveSecureInputTextField` and multiline `usesSingleLineMode == NO`.
  publish_rw(6u, "secret", /*secure=*/true, /*multiline=*/false);
  NSTextField *secField = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([secField isKindOfClass:[NveSecureInputTextField class]]);
  EXPECT([secField.stringValue isEqualToString:@"secret"]);

  publish_rw(7u, "line1\nline2", /*secure=*/false, /*multiline=*/true);
  NSTextField *multiField = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([multiField isKindOfClass:[NveInputTextField class]]);
  EXPECT(!multiField.usesSingleLineMode && multiField.cell.wraps);
  EXPECT([multiField.stringValue isEqualToString:@"line1\nline2"]);
}

struct RecordedEvent {
  uint64_t table;
  uint32_t kind;
  std::string text;
};

struct LiveTextInputApp {
  static constexpr uint32_t kInput = 2u;
  static inline std::vector<std::vector<RecordedEvent>> batches;
  static inline bool remove_on_comp_end = false;
  static inline std::string override_answer;

  bool dirty = true;
  bool built = false;
  bool alive = true;
  std::string value = "hello";
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch};
    return id == NVE_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NveAppHandle create(uint32_t) { return new LiveTextInputApp(); }
  static void destroy(NveAppHandle h) { delete static_cast<LiveTextInputApp *>(h); }

  static NveBufferSlice render(NveAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveTextInputApp *>(h);
    if (!app->dirty) return NveBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nve2FrameBuilder b(frame_id);
    if (!app->built) {
      app->built = true;
      declare_tables_with_text_input(b);
      b.create_nodes({1u, kInput});
      std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> row{};
      std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
      const uint32_t m = set_field(row, NVE_TABLE_TEXT_INPUT_MAX_LENGTH, 6u);
      b.patch(kTextInputSlot, kInput, m, row);
      b.set_string(kTextInputSlot, kInput, NVE_TABLE_TEXT_INPUT_VALUE.word, app->value);
      b.set_children(1u, {kInput});
    } else if (!app->alive) {
      b.set_children(1u, {}).remove_nodes({kInput});
    } else {
      b.set_string(kTextInputSlot, kInput, NVE_TABLE_TEXT_INPUT_VALUE.word, app->value);
    }
    app->frame = b.finish();
    return NveBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NveAppHandle h, NveEventBatch batch) {
    auto *app = static_cast<LiveTextInputApp *>(h);
    std::vector<RecordedEvent> rec;
    for (const NveEvent &ev : nve::host::batch_events(batch)) {
      if (ev.table != NVE_TABLE_TEXT_INPUT_KEY && ev.table != NVE_TABLE_INTERACTION) continue;
      const std::string_view payload = nve::host::event_text(ev, batch);
      rec.push_back({ev.table, ev.event, std::string(payload)});
      if (ev.table == NVE_TABLE_TEXT_INPUT_KEY && ev.event == NVE_TEXT_INPUT_EVENT_COMPOSITION_END &&
          remove_on_comp_end) {
        app->alive = false;
        app->dirty = true;
      } else if (ev.table == NVE_TABLE_TEXT_INPUT_KEY && ev.event == NVE_TEXT_INPUT_EVENT_CHANGE && app->alive) {
        app->value = override_answer.empty() ? std::string(payload) : override_answer;
        app->dirty = true;
      }
    }
    if (!rec.empty()) batches.push_back(std::move(rec));
    return app->dirty ? 1u : 0u;
  }
};

void test_live_app_ime_uaf_transform_submit_focus_and_detach() {
  // 1. Node destroyed synchronously inside CompositionEnd -> atomic [CompositionEnd, Change], zero UAF!
  LiveTextInputApp::batches.clear();
  LiveTextInputApp::remove_on_comp_end = true;
  LiveTextInputApp::override_answer.clear();
  RCTNveMacComponentView *v1 = make_text_input_view();
  EXPECT([v1 attachNveInterface:&LiveTextInputApp::get_interface surfaceId:81u]);
  NSTextField *f1 = (NSTextField *)[v1 nativeViewForNodeId:LiveTextInputApp::kInput];
  EXPECT([f1 isKindOfClass:[NveInputTextField class]]);

  NSTextView *ed = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 120, 24)];
  ed.string = @"hello";
  [ed setMarkedText:@"k" selectedRange:NSMakeRange(6, 0) replacementRange:NSMakeRange(5, 0)];
  f1.stringValue = @"hellok";
  fire_did_change(f1, ed);
  LiveTextInputApp::batches.clear();
  [ed unmarkText];
  f1.stringValue = @"hello!";
  fire_did_change(f1, ed);
  EXPECT(LiveTextInputApp::batches.size() == 1u);
  EXPECT(LiveTextInputApp::batches[0].size() == 2u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END &&
         LiveTextInputApp::batches[0][0].text == "!");
  EXPECT(LiveTextInputApp::batches[0][1].kind == NVE_TEXT_INPUT_EVENT_CHANGE &&
         LiveTextInputApp::batches[0][1].text == "hello!");
  EXPECT([v1 nativeViewForNodeId:LiveTextInputApp::kInput] == nil);
  EXPECT(f1.delegate == nil);

  // 2. Prefix deletion in IME, max_length clamp, transform snap-back, submit, focus/blur, and detach cleanup.
  LiveTextInputApp::batches.clear();
  LiveTextInputApp::remove_on_comp_end = false;
  RCTNveMacComponentView *v2 = make_text_input_view();
  EXPECT([v2 attachNveInterface:&LiveTextInputApp::get_interface surfaceId:82u]);
  NSTextField *f2 = (NSTextField *)[v2 nativeViewForNodeId:LiveTextInputApp::kInput];
  EXPECT([f2 isKindOfClass:[NveInputTextField class]]);

  ed.string = @"hello";
  [ed setMarkedText:@"x" selectedRange:NSMakeRange(6, 0) replacementRange:NSMakeRange(5, 0)];
  f2.stringValue = @"hellox";
  fire_did_change(f2, ed);
  LiveTextInputApp::batches.clear();
  [ed unmarkText];
  f2.stringValue = @"he";
  fire_did_change(f2, ed);
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0].size() == 2u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END &&
         LiveTextInputApp::batches[0][0].text.empty());
  EXPECT(LiveTextInputApp::batches[0][1].kind == NVE_TEXT_INPUT_EVENT_CHANGE &&
         LiveTextInputApp::batches[0][1].text == "he");

  // max_length = 6 clamps "12345678" -> "123456".
  LiveTextInputApp::batches.clear();
  f2.stringValue = @"12345678";
  fire_did_change(f2);
  EXPECT([f2.stringValue isEqualToString:@"123456"]);
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0][0].text == "123456");

  // App transform/reject snaps back synchronously.
  LiveTextInputApp::override_answer = "SNAP";
  LiveTextInputApp::batches.clear();
  f2.stringValue = @"abcd";
  fire_did_change(f2);
  EXPECT([f2.stringValue isEqualToString:@"SNAP"]);
  LiveTextInputApp::override_answer.clear();

  // Submit after silent IME end with diverged text emits [CompositionEnd, Change, Submit] in one batch.
  ed.string = @"SNAP";
  [ed setMarkedText:@"z" selectedRange:NSMakeRange(5, 0) replacementRange:NSMakeRange(4, 0)];
  f2.stringValue = @"SNAPz";
  fire_did_change(f2, ed);
  [ed unmarkText];
  LiveTextInputApp::batches.clear();
  f2.stringValue = @"SNAP!";
  EXPECT(fire_submit(f2, ed));
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0].size() == 3u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END);
  EXPECT(LiveTextInputApp::batches[0][1].kind == NVE_TEXT_INPUT_EVENT_CHANGE &&
         LiveTextInputApp::batches[0][1].text == "SNAP!");
  EXPECT(LiveTextInputApp::batches[0][2].kind == NVE_TEXT_INPUT_EVENT_SUBMIT &&
         LiveTextInputApp::batches[0][2].text == "SNAP!");

  // Focus + blur mid-composition emits atomic [CompositionEnd(""), Blur] in one batch.
  LiveTextInputApp::batches.clear();
  fire_did_begin(f2);
  EXPECT(LiveTextInputApp::batches.size() == 1u &&
         LiveTextInputApp::batches[0][0].table == NVE_TABLE_INTERACTION &&
         LiveTextInputApp::batches[0][0].kind == NVE_INTERACTION_EVENT_FOCUS);
  ed.string = @"SNAP!";
  [ed setMarkedText:@"q" selectedRange:NSMakeRange(6, 0) replacementRange:NSMakeRange(5, 0)];
  f2.stringValue = @"SNAP!q";
  fire_did_change(f2, ed);
  LiveTextInputApp::batches.clear();
  fire_did_end(f2);
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0].size() == 2u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END);
  EXPECT(LiveTextInputApp::batches[0][1].table == NVE_TABLE_INTERACTION &&
         LiveTextInputApp::batches[0][1].kind == NVE_INTERACTION_EVENT_BLUR);

  // Detach while focused + composing defers atomic [CompositionEnd(""), Blur] off-reconcile.
  fire_did_begin(f2);
  [ed setMarkedText:@"w" selectedRange:NSMakeRange(6, 0) replacementRange:NSMakeRange(5, 0)];
  f2.stringValue = @"SNAP!w";
  fire_did_change(f2, ed);
  LiveTextInputApp::batches.clear();
  [v2.nveHost clearNativeNodeViews];
  EXPECT(f2.delegate == nil);
  EXPECT(LiveTextInputApp::batches.empty());
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0].size() == 2u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NVE_TEXT_INPUT_EVENT_COMPOSITION_END);
  EXPECT(LiveTextInputApp::batches[0][1].kind == NVE_INTERACTION_EVENT_BLUR);
}

}  // namespace

void run_apple_text_input_lifecycle_tests();

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_all_16_autofill_hints_and_quicktype_autocorrect();
    test_input_mode_precedence_secure_pin_and_max_length_guard();
    test_mounted_props_subtag_recreation_and_async_echo_suppression();
    test_live_app_ime_uaf_transform_submit_focus_and_detach();
    run_apple_text_input_lifecycle_tests();
    std::printf("apple_text_input_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
