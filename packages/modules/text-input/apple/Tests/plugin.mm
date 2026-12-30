// Standalone Apple (`nv::text_input_apple`) plugin & hints verification:
// - All 16 autofill hints, QuickType autocorrect rule, inputMode precedence, secure PIN keypad,
//   and grapheme-safe maxLength replacement guard.
// - Decoupled `read_only` vs `disabled`, `placeholder`, `secure` (`NvSecureInputTextField`) and
//   `multiline` subtag view recreation, and CSS content-box placement.
// - Real AppKit `NSTextField` delegate controlled-edit echo suppression (`A -> B -> A`),
//   transform/reject snap-back, caret preservation, IME composition (`CompositionStart` ->
//   `CompositionUpdate` -> atomic `[CompositionEnd, Change]`, zero UAF on sync node removal,
//   strict prefix deletion, silent IME end on update), `max_length` clamping, submit guards
//   (suppressed during IME and when `read_only`/`disabled`), focus/blur lifecycle, and detach cleanup.

#import <nv/text_input/apple/hints.h>
#import <nv/text_input/apple/plugin.h>
#import <nv/text_input/apple/mac_input_field.h>
#import "../Spans.h"
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/text_input/nv_text_input_tables.generated.h>

#include <algorithm>
#include <array>
#include <string>
#include <vector>

/// Focus helpers driving a live `NSWindow` (defined in `selection.mm`).
void focus_text_field(NSTextField *field);
void blur_text_field(NSTextField *field);

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kTextInputSlot = 20u;

void declare_tables_with_text_input(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_TEXT_INPUT_KEY},
      Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH},
      kTextInputSlot,
      NV_TABLE_TEXT_INPUT_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
      NV_TABLE_TEXT_INPUT_DEFAULTS,
      NV_TABLE_TEXT_INPUT_WORD_EFFECTS,
      NV_TABLE_TEXT_INPUT_STR_WORDS,
      NV_TABLE_TEXT_INPUT_RESOURCE_WORDS,
      "nv.text_input",
      static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_text_input_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  return v;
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
  using namespace nv::text_input::apple;
  {
    TextInputHintsInput absent{};
    const ResolvedTextInputHints h = resolve_text_input_hints(absent);
    EXPECT(!h.autofill_hint.has_value());
    EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
    EXPECT(!h.suppress_inline_prediction);
    EXPECT(mac_content_type_for_autofill(h.autofill_hint) == nil);
  }
  for (uint8_t hint = NV_AUTOFILL_HINT_OFF; hint <= NV_AUTOFILL_HINT_CC_CSC; ++hint) {
    TextInputHintsInput in{};
    in.autofill_hint = hint;
    const ResolvedTextInputHints h = resolve_text_input_hints(in);
    EXPECT(h.autofill_hint.has_value() && *h.autofill_hint == hint);
    if (hint == NV_AUTOFILL_HINT_OFF) {
      EXPECT(mac_content_type_for_autofill(hint) == nil);
      EXPECT(h.autocorrect == ResolvedAutocorrect::No);
      EXPECT(h.suppress_inline_prediction);
    } else {
      if (@available(macOS 14.0, *)) EXPECT(mac_content_type_for_autofill(hint) != nil);
      EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
      EXPECT(!h.suppress_inline_prediction);
    }
  }
  EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_USERNAME) == NSTextContentTypeUsername);
  EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_CURRENT_PASSWORD) == NSTextContentTypePassword);
  EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_ONE_TIME_CODE) == NSTextContentTypeOneTimeCode);
  if (@available(macOS 14.0, *)) {
    EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_EMAIL) == NSTextContentTypeEmailAddress);
    EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_NEW_PASSWORD) == NSTextContentTypeNewPassword);
    EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_CC_NUMBER) == NSTextContentTypeCreditCardNumber);
    EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_CC_EXP) == NSTextContentTypeCreditCardExpiration);
    EXPECT(mac_content_type_for_autofill(NV_AUTOFILL_HINT_CC_CSC) == NSTextContentTypeCreditCardSecurityCode);
  }
}

void test_input_mode_precedence_secure_pin_and_max_length_guard() {
  using namespace nv::text_input::apple;
  {
    TextInputHintsInput in{};
    in.input_kind = NV_INPUT_KIND_TEXT;
    in.input_mode = NV_INPUT_MODE_NUMERIC;
    const auto h = resolve_text_input_hints(in);
    EXPECT(h.keyboard == ResolvedKeyboardKind::NumberPad);
    EXPECT(h.return_key == ResolvedReturnKey::Done);
    EXPECT(h.autocap == ResolvedAutocap::None);
    EXPECT(h.autocorrect == ResolvedAutocorrect::No);
  }
  // An address or a code has no spelling, with and without a hint for autofill. A text and a name do.
  for (const bool is_mail : {false, true}) {
    TextInputHintsInput in{};
    in.input_mode = is_mail ? NV_INPUT_MODE_EMAIL : NV_INPUT_MODE_TEXT;
    EXPECT(resolve_text_input_hints(in).checks_spelling == !is_mail);
    in.autofill_hint = NV_AUTOFILL_HINT_NAME;
    EXPECT(resolve_text_input_hints(in).checks_spelling == !is_mail);
    for (const uint8_t hint : {NV_AUTOFILL_HINT_OFF, NV_AUTOFILL_HINT_EMAIL, NV_AUTOFILL_HINT_USERNAME, NV_AUTOFILL_HINT_ONE_TIME_CODE}) {
      in.autofill_hint = hint;
      EXPECT(!resolve_text_input_hints(in).checks_spelling);
    }
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NV_INPUT_MODE_DECIMAL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::DecimalPad);
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NV_INPUT_MODE_SEARCH;
    const auto h = resolve_text_input_hints(in);
    EXPECT(h.keyboard == ResolvedKeyboardKind::WebSearch);
    EXPECT(h.return_key == ResolvedReturnKey::Search);
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NV_INPUT_MODE_SEARCH;
    in.multiline = true;
    EXPECT(resolve_text_input_hints(in).return_key == ResolvedReturnKey::Default);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NV_INPUT_KIND_EMAIL;
    const auto h = resolve_text_input_hints(in);
    EXPECT(h.keyboard == ResolvedKeyboardKind::Email && h.autocap == ResolvedAutocap::None);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NV_INPUT_KIND_TEL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::Phone);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NV_INPUT_KIND_URL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::Url);
  }
  {
    TextInputHintsInput in{};
    in.input_kind = NV_INPUT_KIND_NUMBER;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::DecimalPad);
  }
  {
    TextInputHintsInput in{};
    in.secure_text_entry = true;
    in.input_mode = NV_INPUT_MODE_NUMERIC;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::NumberPad);
  }
  {
    TextInputHintsInput in{};
    in.secure_text_entry = true;
    in.input_mode = NV_INPUT_MODE_EMAIL;
    EXPECT(resolve_text_input_hints(in).keyboard == ResolvedKeyboardKind::Default);
  }
  {
    TextInputHintsInput in{};
    in.input_mode = NV_INPUT_MODE_NUMERIC;
    in.autofill_hint = NV_AUTOFILL_HINT_ONE_TIME_CODE;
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
  Nv02FrameBuilder b(1u);
  declare_tables_with_text_input(b);
  b.create_nodes({1u, 2u, 3u});
  std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> ro{};
  std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), ro.begin());
  const uint32_t roMask = set_field(ro, NV_TABLE_TEXT_INPUT_READ_ONLY, 1u) |
                          set_field(ro, NV_TABLE_TEXT_INPUT_AUTOFILL, NV_AUTOFILL_HINT_USERNAME);
  b.patch(kTextInputSlot, 2u, roMask, ro);
  b.set_string(kTextInputSlot, 2u, NV_TABLE_TEXT_INPUT_VALUE.word, "readonly-val");
  b.set_string(kTextInputSlot, 2u, NV_TABLE_TEXT_INPUT_PLACEHOLDER.word, "User");

  std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> rw{};
  std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), rw.begin());
  b.patch(kTextInputSlot, 3u, 0u, rw);
  b.set_string(kTextInputSlot, 3u, NV_TABLE_TEXT_INPUT_VALUE.word, "a");
  b.set_children(1u, {2u, 3u});
  const std::vector<uint8_t> raw1 = b.finish();

  RCTNvMacComponentView *v = make_text_input_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);
  NSTextField *roField = (NSTextField *)[v nativeViewForNodeId:2u];
  EXPECT([roField isKindOfClass:[NvInputTextField class]]);
  EXPECT(roField.enabled && !roField.editable && roField.selectable);
  EXPECT([roField.stringValue isEqualToString:@"readonly-val"]);
  EXPECT([roField.placeholderString isEqualToString:@"User"]);
  EXPECT(roField.contentType == NSTextContentTypeUsername);
  EXPECT(!fire_submit(roField));  // readOnly blocks submit

  NSTextField *rwField = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([rwField isKindOfClass:[NvInputTextField class]]);
  EXPECT([rwField.stringValue isEqualToString:@"a"]);

  // 2. Async `A -> B -> A` echo suppression + IME guard + deferred reset flush on cancel.
  rwField.stringValue = @"ab";
  fire_did_change(rwField);
  rwField.stringValue = @"a";
  fire_did_change(rwField);

  auto publish_rw = [&](uint64_t rev, const char *val, bool secure = false, bool multiline = false,
                        uint32_t value_gen = 0u) {
    Nv02FrameBuilder f(rev);
    std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    const uint32_t mask = set_field(row, NV_TABLE_TEXT_INPUT_SECURE, secure ? 1u : 0u) |
                          set_field(row, NV_TABLE_TEXT_INPUT_MULTILINE, multiline ? 1u : 0u) |
                          set_field(row, NV_TABLE_TEXT_INPUT_VALUE_GEN, value_gen);
    f.patch(kTextInputSlot, 3u, mask, row);
    f.set_string(kTextInputSlot, 3u, NV_TABLE_TEXT_INPUT_VALUE.word, val);
    const std::vector<uint8_t> bytes = f.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]]);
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

  // 3. Subtag toggles recreate `NvSecureInputTextField` and multiline `usesSingleLineMode == NO`.
  publish_rw(6u, "secret", /*secure=*/true, /*multiline=*/false);
  NSTextField *secField = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([secField isKindOfClass:[NvSecureInputTextField class]]);
  EXPECT([secField.stringValue isEqualToString:@"secret"]);

  publish_rw(7u, "line1\nline2", /*secure=*/false, /*multiline=*/true);
  NSTextField *multiField = (NSTextField *)[v nativeViewForNodeId:3u];
  EXPECT([multiField isKindOfClass:[NvInputTextField class]]);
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
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) { return new LiveTextInputApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<LiveTextInputApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveTextInputApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    if (!app->built) {
      app->built = true;
      declare_tables_with_text_input(b);
      b.create_nodes({1u, kInput});
      std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> row{};
      std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
      const uint32_t m = set_field(row, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 6u);
      b.patch(kTextInputSlot, kInput, m, row);
      b.set_string(kTextInputSlot, kInput, NV_TABLE_TEXT_INPUT_VALUE.word, app->value);
      b.set_children(1u, {kInput});
    } else if (!app->alive) {
      b.set_children(1u, {}).remove_nodes({kInput});
    } else {
      b.set_string(kTextInputSlot, kInput, NV_TABLE_TEXT_INPUT_VALUE.word, app->value);
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<LiveTextInputApp *>(h);
    std::vector<RecordedEvent> rec;
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table != NV_TABLE_TEXT_INPUT_KEY && ev.table != NV_TABLE_INTERACTION) continue;
      const std::string_view payload = nv::host::event_text(ev, batch);
      rec.push_back({ev.table, ev.event, std::string(payload)});
      if (ev.table == NV_TABLE_TEXT_INPUT_KEY && ev.event == NV_TEXT_INPUT_EVENT_COMPOSITION_END &&
          remove_on_comp_end) {
        app->alive = false;
        app->dirty = true;
      } else if (ev.table == NV_TABLE_TEXT_INPUT_KEY && ev.event == NV_TEXT_INPUT_EVENT_CHANGE && app->alive) {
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
  RCTNvMacComponentView *v1 = make_text_input_view();
  EXPECT([v1 attachNvInterface:&LiveTextInputApp::get_interface surfaceId:81u]);
  NSTextField *f1 = (NSTextField *)[v1 nativeViewForNodeId:LiveTextInputApp::kInput];
  EXPECT([f1 isKindOfClass:[NvInputTextField class]]);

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
  EXPECT(LiveTextInputApp::batches[0][0].kind == NV_TEXT_INPUT_EVENT_COMPOSITION_END &&
         LiveTextInputApp::batches[0][0].text == "!");
  EXPECT(LiveTextInputApp::batches[0][1].kind == NV_TEXT_INPUT_EVENT_CHANGE &&
         LiveTextInputApp::batches[0][1].text == "hello!");
  EXPECT([v1 nativeViewForNodeId:LiveTextInputApp::kInput] == nil);
  EXPECT(f1.delegate == nil);

  // 2. Prefix deletion in IME, max_length clamp, transform snap-back, submit, focus/blur, and detach cleanup.
  LiveTextInputApp::batches.clear();
  LiveTextInputApp::remove_on_comp_end = false;
  RCTNvMacComponentView *v2 = make_text_input_view();
  EXPECT([v2 attachNvInterface:&LiveTextInputApp::get_interface surfaceId:82u]);
  NSTextField *f2 = (NSTextField *)[v2 nativeViewForNodeId:LiveTextInputApp::kInput];
  EXPECT([f2 isKindOfClass:[NvInputTextField class]]);

  ed.string = @"hello";
  [ed setMarkedText:@"x" selectedRange:NSMakeRange(6, 0) replacementRange:NSMakeRange(5, 0)];
  f2.stringValue = @"hellox";
  fire_did_change(f2, ed);
  LiveTextInputApp::batches.clear();
  [ed unmarkText];
  f2.stringValue = @"he";
  fire_did_change(f2, ed);
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0].size() == 2u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NV_TEXT_INPUT_EVENT_COMPOSITION_END &&
         LiveTextInputApp::batches[0][0].text.empty());
  EXPECT(LiveTextInputApp::batches[0][1].kind == NV_TEXT_INPUT_EVENT_CHANGE &&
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
  EXPECT(LiveTextInputApp::batches[0][0].kind == NV_TEXT_INPUT_EVENT_COMPOSITION_END);
  EXPECT(LiveTextInputApp::batches[0][1].kind == NV_TEXT_INPUT_EVENT_CHANGE &&
         LiveTextInputApp::batches[0][1].text == "SNAP!");
  EXPECT(LiveTextInputApp::batches[0][2].kind == NV_TEXT_INPUT_EVENT_SUBMIT &&
         LiveTextInputApp::batches[0][2].text == "SNAP!");

  // Focus + blur mid-composition emits atomic [CompositionEnd(""), Blur] in one batch.
  LiveTextInputApp::batches.clear();
  focus_text_field(f2);
  EXPECT(LiveTextInputApp::batches.size() == 1u &&
         LiveTextInputApp::batches[0][0].table == NV_TABLE_INTERACTION &&
         LiveTextInputApp::batches[0][0].kind == NV_INTERACTION_EVENT_FOCUS);
  ed.string = @"SNAP!";
  [ed setMarkedText:@"q" selectedRange:NSMakeRange(6, 0) replacementRange:NSMakeRange(5, 0)];
  f2.stringValue = @"SNAP!q";
  fire_did_change(f2, ed);
  LiveTextInputApp::batches.clear();
  blur_text_field(f2);
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0].size() == 2u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NV_TEXT_INPUT_EVENT_COMPOSITION_END);
  EXPECT(LiveTextInputApp::batches[0][1].table == NV_TABLE_INTERACTION &&
         LiveTextInputApp::batches[0][1].kind == NV_INTERACTION_EVENT_BLUR);

  // Detach while focused + composing defers atomic [CompositionEnd(""), Blur] off-reconcile.
  focus_text_field(f2);
  [ed setMarkedText:@"w" selectedRange:NSMakeRange(6, 0) replacementRange:NSMakeRange(5, 0)];
  f2.stringValue = @"SNAP!w";
  fire_did_change(f2, ed);
  LiveTextInputApp::batches.clear();
  [v2.nvHost clearNativeNodeViews];
  EXPECT(f2.delegate == nil);
  EXPECT(LiveTextInputApp::batches.empty());
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
  EXPECT(LiveTextInputApp::batches.size() == 1u && LiveTextInputApp::batches[0].size() == 2u);
  EXPECT(LiveTextInputApp::batches[0][0].kind == NV_TEXT_INPUT_EVENT_COMPOSITION_END);
  EXPECT(LiveTextInputApp::batches[0][1].kind == NV_INTERACTION_EVENT_BLUR);
}

void test_styled_spans_clamping_appkit_and_password_suppression() {
  using namespace nv::text_input::apple;
  // UTF-8 -> UTF-16 clamping with 4-byte emoji + CJK.
  const std::string utf8 = "Hi \xF0\x9F\x91\x8B **bold**";  // "Hi 👋 **bold**"
  EXPECT(NSEqualRanges(clamp_utf8_span_to_nsrange(utf8, 0u, 2u), NSMakeRange(0u, 2u)));
  EXPECT(NSEqualRanges(clamp_utf8_span_to_nsrange(utf8, 3u, 7u), NSMakeRange(3u, 2u)));
  EXPECT(NSEqualRanges(clamp_utf8_span_to_nsrange(utf8, 8u, 16u), NSMakeRange(6u, 8u)));
  // Mid-emoji byte range clamps to empty.
  EXPECT(clamp_utf8_span_to_nsrange(utf8, 4u, 6u).length == 0u);

  const uint32_t red_rgba = 0xFF2626DCu;  // R=220, G=38, B=38, A=255
  const uint32_t bg_rgba = 0xFFC7F3FEu;   // R=254, G=243, B=199, A=255
  const uint32_t flags =
      static_cast<uint32_t>(NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE);
  std::array<uint32_t, 8> words = {
      1u, 0u, 0u,
      8u, 16u, red_rgba, bg_rgba, 700u | (flags << 16u),
  };
  const uint64_t payload_hash = nv::host::xxh64(
      std::span<const uint8_t>(reinterpret_cast<const uint8_t *>(words.data() + 3u), 5u * sizeof(uint32_t)),
      NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND);
  words[1u] = static_cast<uint32_t>(payload_hash & 0xFFFFFFFFu);
  words[2u] = static_cast<uint32_t>(payload_hash >> 32u);
  NSData *payload = [NSData dataWithBytes:words.data() length:words.size() * sizeof(uint32_t)];
  NvAppleResourceProvider provider = ^NSData *_Nullable(uint32_t res_id, uint64_t kind) {
    if (res_id == 7u && kind == NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND) return payload;
    return nil;
  };
  const auto decoded = decode_apple_spans_resource(provider, 7u, false);
  EXPECT(decoded.has_value() && decoded->spans.size() == 1u);
  EXPECT(!decode_apple_spans_resource(provider, 7u, true).has_value());

  NSTextField *field = make_input_field(false);
  field.stringValue = [NSString stringWithUTF8String:utf8.c_str()];
  nv::apple::NodeStyle style{};
  style.font_size = 15.0f;
  style.font_weight = 400u;
  style.text_rgba = 0xFF141414u;
  AppleSpansCacheKey cache{};

  apply_text_input_spans(field, style, &*decoded, false, cache);
  NSAttributedString *attr = field.attributedStringValue;
  EXPECT(attr.length == 14u);
  NSNumber *ul = [attr attribute:NSUnderlineStyleAttributeName atIndex:8u effectiveRange:nullptr];
  EXPECT(ul != nil && ul.integerValue == NSUnderlineStyleSingle);
  EXPECT([attr attribute:NSBackgroundColorAttributeName atIndex:8u effectiveRange:nullptr] != nil);

  // Clearing spans removes styled attributes cleanly.
  apply_text_input_spans(field, style, nullptr, false, cache);
  EXPECT([field.attributedStringValue attribute:NSUnderlineStyleAttributeName atIndex:8u effectiveRange:nullptr] == nil);

  // Password field suppresses spans completely.
  NSTextField *sec = make_input_field(true);
  sec.stringValue = [NSString stringWithUTF8String:utf8.c_str()];
  AppleSpansCacheKey sec_cache{};
  apply_text_input_spans(sec, style, &*decoded, true, sec_cache);
  EXPECT(!sec_cache.has_spans);
  EXPECT([sec.attributedStringValue attribute:NSUnderlineStyleAttributeName atIndex:8u effectiveRange:nullptr] == nil);

  // Alpha == 0 with non-zero RGB inherits foreground and omits background (#5).
  std::array<uint32_t, 8> zero_alpha_words = {1u, 0u, 0u, 0u, 2u, 0x00112233u, 0x00AABBCCu, 700u};
  const uint64_t za_hash = nv::host::xxh64(
      std::span<const uint8_t>(reinterpret_cast<const uint8_t *>(zero_alpha_words.data() + 3u), 5u * sizeof(uint32_t)),
      NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND);
  zero_alpha_words[1u] = static_cast<uint32_t>(za_hash & 0xFFFFFFFFu);
  zero_alpha_words[2u] = static_cast<uint32_t>(za_hash >> 32u);
  const auto za_dec = nv::text_input::decode_text_input_spans(
      std::span<const uint8_t>(reinterpret_cast<const uint8_t *>(zero_alpha_words.data()),
                               zero_alpha_words.size() * sizeof(uint32_t)));
  EXPECT(za_dec.has_value());
  apply_text_input_spans(field, style, &*za_dec, false, cache);
  EXPECT([field.attributedStringValue attribute:NSBackgroundColorAttributeName atIndex:0u effectiveRange:nullptr] == nil);

  // End-to-end `TextInputViewComponent::update_view` (#1, #10, #14b): spans survive non-span updates,
  // update on in-place resource mutation under the same ID, and re-apply cleanly after blur.
  RCTNvMacComponentView *host_view = make_text_input_view();
  const auto make_span_bytes = [](uint32_t s, uint32_t e, uint32_t fg, uint32_t bg, uint32_t wf) {
    std::array<uint32_t, 8> w = {1u, 0u, 0u, s, e, fg, bg, wf};
    const uint64_t h = nv::host::xxh64(
        std::span<const uint8_t>(reinterpret_cast<const uint8_t *>(w.data() + 3u), 5u * sizeof(uint32_t)),
        NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND);
    w[1u] = static_cast<uint32_t>(h & 0xFFFFFFFFu);
    w[2u] = static_cast<uint32_t>(h >> 32u);
    std::vector<uint8_t> out(w.size() * sizeof(uint32_t));
    std::memcpy(out.data(), w.data(), out.size());
    return out;
  };
  {
    Nv02FrameBuilder f1(1u);
    declare_tables_with_text_input(f1);
    f1.create_nodes({1u, 2u});
    f1.define_resource(77u, Key64{NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND},
                       make_span_bytes(8u, 16u, red_rgba, bg_rgba, 700u | (flags << 16u)));
    std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    f1.patch(kTextInputSlot, 2u, set_field(row, NV_TABLE_TEXT_INPUT_SPANS, 77u), row);
    f1.set_string(kTextInputSlot, 2u, NV_TABLE_TEXT_INPUT_VALUE.word, utf8);
    f1.set_string(kTextInputSlot, 2u, NV_TABLE_TEXT_INPUT_PLACEHOLDER.word, "P1");
    f1.set_children(1u, {2u});
    const auto bytes = f1.finish();
    EXPECT([host_view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]]);
  }
  NSTextField *live_field = (NSTextField *)[host_view nativeViewForNodeId:2u];
  EXPECT(live_field != nil);
  EXPECT([live_field.attributedStringValue attribute:NSUnderlineStyleAttributeName atIndex:8u effectiveRange:nullptr] != nil);
  // Frame 2: non-span update (placeholder + placeholder_color) MUST NOT wipe styled spans (#1)!
  {
    Nv02FrameBuilder f2(2u);
    std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> row2{};
    std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), row2.begin());
    const uint32_t ph_rgba = 0xCC332211u;
    const uint8_t ph_w = NV_TABLE_TEXT_INPUT_PLACEHOLDER_COLOR.word;
    const uint8_t ph_vw = NV_TABLE_TEXT_INPUT_PLACEHOLDER_COLOR.val_word;
    row2[ph_w] = 1u;
    row2[ph_vw] = ph_rgba;
    f2.patch(kTextInputSlot, 2u, (1ull << ph_w) | (1ull << ph_vw), row2);
    f2.set_string(kTextInputSlot, 2u, NV_TABLE_TEXT_INPUT_PLACEHOLDER.word, "P2");
    const auto bytes = f2.finish();
    EXPECT([host_view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]]);
  }
  EXPECT([live_field.placeholderAttributedString.string isEqualToString:@"P2"]);
  EXPECT([live_field.placeholderAttributedString attribute:NSForegroundColorAttributeName atIndex:0u effectiveRange:nullptr] != nil);
  EXPECT([live_field.attributedStringValue attribute:NSUnderlineStyleAttributeName atIndex:8u effectiveRange:nullptr] != nil);
  EXPECT([live_field.attributedStringValue attribute:NSBackgroundColorAttributeName atIndex:8u effectiveRange:nullptr] != nil);
  // Frame 3: in-place mutation of resource 77 moves underline from [8,16) to [0,2).
  {
    Nv02FrameBuilder f3(3u);
    f3.define_resource(77u, Key64{NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND},
                       make_span_bytes(0u, 2u, red_rgba, 0u, static_cast<uint32_t>(NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE) << 16u));
    const auto bytes = f3.finish();
    EXPECT([host_view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]]);
  }
  EXPECT([live_field.attributedStringValue attribute:NSUnderlineStyleAttributeName atIndex:0u effectiveRange:nullptr] != nil);
  EXPECT([live_field.attributedStringValue attribute:NSUnderlineStyleAttributeName atIndex:8u effectiveRange:nullptr] == nil);
  // Focus + simulate field editor wipe + blur -> blur re-applies styled spans cleanly (#10, #14b).
  focus_text_field(live_field);
  live_field.stringValue = [NSString stringWithUTF8String:utf8.c_str()];
  blur_text_field(live_field);
  EXPECT([live_field.attributedStringValue attribute:NSUnderlineStyleAttributeName atIndex:0u effectiveRange:nullptr] != nil);
}

}  // namespace

void run_apple_text_input_lifecycle_tests();
void run_apple_text_input_selection_tests();

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_all_16_autofill_hints_and_quicktype_autocorrect();
    test_input_mode_precedence_secure_pin_and_max_length_guard();
    test_mounted_props_subtag_recreation_and_async_echo_suppression();
    test_live_app_ime_uaf_transform_submit_focus_and_detach();
    test_styled_spans_clamping_appkit_and_password_suppression();
    run_apple_text_input_lifecycle_tests();
    run_apple_text_input_selection_tests();
    std::printf("apple_text_input_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
