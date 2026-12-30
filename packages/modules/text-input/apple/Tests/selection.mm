// Apple (`nv::text_input_apple`) selection tracking (`SelectionChange` + `Change` selection
// payload) and controlled `selection_gen` sync tests (UTF-8 <-> UTF-16 clamping, emoji/CJK,
// echo suppression, listener bitmask gating, IME deferral) driven through a live `NSWindow`:
// focus via `makeFirstResponder:` attaches the field editor exactly as a click or Tab does.

#import "Newlines.h"

#include <limits>

// Emulate a single-line control that replaces line breaks even on macOS versions
// where the default field accepts them verbatim.
@interface SingleLineFormatter : NSFormatter
@end

@implementation SingleLineFormatter
- (NSString *)stringForObjectValue:(id)value {
  return [value description];
}
- (BOOL)getObjectValue:(id *)object forString:(NSString *)string errorDescription:(NSString **)error {
  (void)error;
  if (object != nullptr) *object = [string stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
  return YES;
}
@end

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL (selection) line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

void test_utf8_utf16_nsrange_clamping_and_surrogates() {
  using namespace nv::text_input;
  using namespace nv::text_input::apple;

  // "a🚀你b": 'a' [0..1, u16 0..1], '🚀' [1..5, u16 1..3], '你' [5..8, u16 3..4], 'b' [8..9, u16 4..5]
  const std::string mixed = "a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b";

  // Forward, mid-emoji, mid-CJK, out-of-bounds, and backward UTF-8 -> UTF-16 NSRange.
  EXPECT(NSEqualRanges(nsrange_from_utf8_selection(mixed, TextSelection{0u, 9u}), NSMakeRange(0u, 5u)));
  EXPECT(NSEqualRanges(nsrange_from_utf8_selection(mixed, TextSelection{1u, 5u}), NSMakeRange(1u, 2u)));
  EXPECT(NSEqualRanges(nsrange_from_utf8_selection(mixed, TextSelection{2u, 4u}), NSMakeRange(1u, 0u)));
  EXPECT(NSEqualRanges(nsrange_from_utf8_selection(mixed, TextSelection{8u, 2u}), NSMakeRange(1u, 3u)));
  EXPECT(NSEqualRanges(nsrange_from_utf8_selection(mixed, TextSelection{99u, 99u}), NSMakeRange(5u, 0u)));

  // UTF-16 NSRange -> UTF-8 TextSelection (including mid-surrogate clamping and NSNotFound).
  EXPECT(!utf8_selection_from_nsrange(mixed, NSMakeRange(NSNotFound, 0u)).has_value());
  const auto mid_surrogate = utf8_selection_from_nsrange(mixed, NSMakeRange(2u, 0u));
  EXPECT(mid_surrogate.has_value() && *mid_surrogate == (TextSelection{1u, 1u}));
  const auto trail_surrogate = utf8_selection_from_nsrange(mixed, NSMakeRange(2u, 1u));
  EXPECT(trail_surrogate.has_value() && *trail_surrogate == (TextSelection{1u, 5u}));
  const auto full_emoji_cjk = utf8_selection_from_nsrange(mixed, NSMakeRange(1u, 3u));
  EXPECT(full_emoji_cjk.has_value() && *full_emoji_cjk == (TextSelection{1u, 8u}));
  const auto overflow = utf8_selection_from_nsrange(mixed, NSMakeRange(3u, std::numeric_limits<NSUInteger>::max()));
  EXPECT(overflow.has_value() && *overflow == (TextSelection{5u, 9u}));
}

// The field editor can announce its new range before controlTextDidChange. The edit must
// carry that range itself so a mask still knows the selection the user edited.
void test_field_editor_reports_edits_atomically_and_moves_separately() {
  reset_app("1234");
  LiveInput live(107u);
  NSTextView *editor = live.focus();
  SelectionTestApp::batches.clear();
  editor.selectedRange = NSMakeRange(2u, 0u);
  expect_move(2u, 2u);
  [editor insertText:@"5" replacementRange:NSMakeRange(NSNotFound, 0u)];
  expect_edit("12534", 3u);
  [editor deleteBackward:nil];
  expect_edit("1234", 2u);
  [editor deleteForward:nil];
  expect_edit("124", 2u);
  [editor moveLeft:nil];
  expect_move(1u, 1u);
  editor.selectedRange = NSMakeRange(1u, 2u);
  expect_move(1u, 3u);
  [editor deleteForward:nil];
  expect_edit("1", 1u);
  [editor moveLeft:nil];
  expect_move(0u, 0u);
}

void test_field_editor_undo_redo_and_reuse() {
  reset_app("12");
  LiveInput live(108u);
  NSTextView *editor = live.focus();
  NSUndoManager *history = editor.undoManager;
  EXPECT(history != nil);
  history.groupsByEvent = NO;
  SelectionTestApp::batches.clear();
  editor.selectedRange = NSMakeRange(2u, 0u);
  expect_move(2u, 2u);
  auto type = [&](NSString *text) {
    [history beginUndoGrouping];
    [editor insertText:text replacementRange:NSMakeRange(NSNotFound, 0u)];
    [editor breakUndoCoalescing];
    [history endUndoGrouping];
  };
  type(@"3");
  expect_edit("123", 3u);
  editor.selectedRange = NSMakeRange(0u, 0u);
  expect_move(0u, 0u);
  type(@"7");
  expect_edit("7123", 1u);

  EXPECT(history.canUndo);
  [history undo];
  EXPECT([editor.string isEqualToString:@"123"]);
  expect_edit("123", 0u);
  editor.selectedRange = NSMakeRange(2u, 0u);
  expect_move(2u, 2u);
  // Undo the "3" with the caret already at the final position.
  [history undo];
  EXPECT([editor.string isEqualToString:@"12"]);
  expect_edit("12", 2u);
  EXPECT(history.canRedo);
  [history redo];
  expect_edit("123", 3u);
  [history redo];
  // TextKit may restore the insertion point or move it to the end of the field.
  EXPECT([editor.string isEqualToString:@"7123"]);
  expect_edit("7123", static_cast<uint32_t>(editor.selectedRange.location));
  editor.selectedRange = NSMakeRange(0u, 0u);
  expect_move(0u, 0u);
  history.groupsByEvent = YES;

  // The window lends its editor to another field. Its edits must stay private.
  NSTextField *other = [[NSTextField alloc] initWithFrame:live.view.bounds];
  [live.view addSubview:other];
  EXPECT([live.window makeFirstResponder:other]);
  EXPECT(live.field.currentEditor == nil && other.currentEditor == editor);
  SelectionTestApp::batches.clear();
  [editor insertText:@"9" replacementRange:NSMakeRange(NSNotFound, 0u)];
  [editor.undoManager undo];
  EXPECT(SelectionTestApp::batches.empty());
  editor = live.focus();
  expect_move(0u, 4u);
  [editor moveRight:nil];
  expect_move(4u, 4u);
  [editor insertText:@"4" replacementRange:NSMakeRange(NSNotFound, 0u)];
  expect_edit("71234", 5u);
  [editor.undoManager undo];
  expect_edit("7123", 4u);
}

void test_marked_text_commit_and_deferred_reset_on_blur() {
  // A deferred reset may already equal the visible preedit, requiring no native write.
  for (NSString *reset : {@"RESET", @"abéx", @"", (NSString *)nil}) {
    reset_app("abx");
    LiveInput live(109u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(2u, 0u);
    auto &batches = SelectionTestApp::batches;
    batches.clear();
    [editor setMarkedText:@"e" selectedRange:NSMakeRange(1u, 0u) replacementRange:editor.selectedRange];
    EXPECT(editor.hasMarkedText);
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "e");
    // Same UTF-16 length, unchanged selection.
    [editor setMarkedText:@"é" selectedRange:NSMakeRange(1u, 0u) replacementRange:editor.markedRange];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "é");
    if (reset != nil) {
      SelectionTestApp::value = reset.UTF8String;
      ++SelectionTestApp::value_gen;
      live.rerender();
      EXPECT(editor.hasMarkedText && [editor.string isEqualToString:@"abéx"]);
      EXPECT(batches.empty());
      [live.window makeFirstResponder:nil];
      expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
      EXPECT([live.field.stringValue isEqualToString:reset]);
      EXPECT(SelectionTestApp::value == reset.UTF8String);
      editor = live.focus();
      EXPECT([editor.string isEqualToString:reset]);
      expect_move(0u, static_cast<uint32_t>(SelectionTestApp::value.size()));
      if (reset.length > 0) {
        [editor moveLeft:nil];
        expect_move(0u, 0u);
      }
    } else {
      [editor insertText:@"é" replacementRange:editor.markedRange];
      EXPECT(!editor.hasMarkedText);
      expect_commit("é", "abéx", 4u);
      [editor moveRight:nil];
      expect_move(5u, 5u);
    }
  }
}

void test_blur_preserves_native_commit_without_a_reset() {
  reset_app("abx");
  LiveInput live(113u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(2u, 0u);
  SelectionTestApp::batches.clear();
  [editor setMarkedText:@"é" selectedRange:NSMakeRange(1u, 0u) replacementRange:editor.selectedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "é");
  live.rerender();  // A frame repeating "abx" is not a reset.
  [live.window makeFirstResponder:nil];
  EXPECT([live.field.stringValue isEqualToString:@"abéx"]);
  EXPECT(SelectionTestApp::value == "abéx");
  expect_commit("é", "abéx", std::nullopt);
  editor = live.focus();
  expect_move(0u, 5u);
  [editor moveLeft:nil];
  expect_move(0u, 0u);
}

void test_length_changing_preedit_and_cancel() {
  reset_app("abxyz");
  LiveInput live(112u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(2u, 0u);
  SelectionTestApp::batches.clear();
  [editor setMarkedText:@"a" selectedRange:NSMakeRange(1u, 0u) replacementRange:editor.selectedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "a");
  [editor setMarkedText:@"abc" selectedRange:NSMakeRange(3u, 0u) replacementRange:editor.markedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "abc");
  [editor setMarkedText:@"你" selectedRange:NSMakeRange(1u, 0u) replacementRange:editor.markedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "你");
  SelectionTestApp::value = "first";
  live.rerender();
  SelectionTestApp::value = "last";
  live.rerender();
  [editor setMarkedText:@"" selectedRange:NSMakeRange(0u, 0u) replacementRange:editor.markedRange];
  [editor unmarkText];
  // Cancellation can clear hasMarkedText only after the final selection notification.
  drain_editor_callbacks();
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
  EXPECT([editor.string isEqualToString:@"last"]);
}

void test_clamped_edit_reports_only_the_new_caret() {
  reset_app("1111");
  SelectionTestApp::max_length = 4u;
  LiveInput live(110u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(2u, 0u);
  SelectionTestApp::batches.clear();
  [editor insertText:@"1" replacementRange:NSMakeRange(NSNotFound, 0u)];
  EXPECT([editor.string isEqualToString:@"1111"]);
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(3u, 0u)));
  expect_move(3u, 3u);
  [editor moveRight:nil];
  expect_move(4u, 4u);
  [editor insertText:@"1" replacementRange:NSMakeRange(NSNotFound, 0u)];
  EXPECT(SelectionTestApp::batches.empty());
}

void test_normalized_value_accepts_selection_changes() {
  reset_app("abc");
  LiveInput live(111u);
  live.field.formatter = [SingleLineFormatter new];
  SelectionTestApp::value = "a\nb";
  ++SelectionTestApp::value_gen;
  live.rerender();
  NSTextView *editor = live.focus();
  EXPECT([editor.string isEqualToString:@"a b"]);
  expect_move(0u, 3u);
  editor.selectedRange = NSMakeRange(1u, 0u);
  expect_move(1u, 1u);
}

void test_appkit_selection_tracking_controlled_gen_and_echo_suppression() {
  reset_app("a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b");
  SelectionTestApp::sel_start = 1u;
  SelectionTestApp::sel_end = 8u;
  SelectionTestApp::sel_gen = 1u;  // set while unfocused -> deferred until the field editor attaches

  LiveInput live(101u);
  NSTextField *field = live.field;
  RCTNvMacComponentView *v = live.view;
  EXPECT(field.currentEditor == nil);

  // 1. Focus alone (no keystroke) flushes the pending selection (1..8 -> UTF-16 [1, 3]) without echo.
  SelectionTestApp::batches.clear();
  NSTextView *editor = live.focus();
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(1u, 3u)));
  EXPECT(SelectionTestApp::batches.empty());
  EXPECT(SelectionTestApp::focus_events == std::vector<uint32_t>{NV_INTERACTION_EVENT_FOCUS});

  // 2. Posting duplicate notification for same range (1..8) is echo-suppressed.
  [[NSNotificationCenter defaultCenter] postNotificationName:NSTextViewDidChangeSelectionNotification object:editor];
  EXPECT(SelectionTestApp::batches.empty());

  // 3. Genuine user caret move to UTF-16 offset 3 (after emoji, UTF-8 byte 5) emits SelectionChange(5, 5).
  editor.selectedRange = NSMakeRange(3u, 0u);
  EXPECT(SelectionTestApp::batches.size() == 1u);
  if (SelectionTestApp::batches.size() == 1u) {
    const auto &ev = SelectionTestApp::batches[0][0];
    EXPECT(ev.kind == NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
    EXPECT(ev.payload[0] == 5u && ev.payload[1] == 5u && ev.payload[2] == 1u);
  }

  // 4. Controlled selection_gen=2 with backward mid-emoji selection (8, 2 -> ordered [1, 8], UTF-16 [1, 3])
  //    applies atomically and suppresses echo.
  SelectionTestApp::batches.clear();
  SelectionTestApp::sel_start = 8u;
  SelectionTestApp::sel_end = 2u;
  SelectionTestApp::sel_gen = 2u;
  [v.nvHost dispatchCustomEvent:@"sync" onNodeId:1u];
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(1u, 3u)));
  EXPECT(SelectionTestApp::batches.empty());
  [[NSNotificationCenter defaultCenter] postNotificationName:NSTextViewDidChangeSelectionNotification object:editor];
  EXPECT(SelectionTestApp::batches.empty());

  // 5. Same selection_gen=2 does NOT clobber user caret move; atomic value + selection_gen=3 applies after value!
  editor.selectedRange = NSMakeRange(4u, 1u);  // 'b' -> UTF-8 [8, 9]
  EXPECT(SelectionTestApp::batches.size() == 1u);
  EXPECT(SelectionTestApp::batches[0][0].payload[0] == 8u && SelectionTestApp::batches[0][0].payload[1] == 9u);

  SelectionTestApp::batches.clear();
  SelectionTestApp::value = "a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b!";
  SelectionTestApp::value_gen = 1u;
  SelectionTestApp::sel_start = 9u;
  SelectionTestApp::sel_end = 10u;  // '!' -> UTF-16 [5, 1]
  SelectionTestApp::sel_gen = 3u;
  [v.nvHost dispatchCustomEvent:@"sync" onNodeId:1u];
  EXPECT([field.stringValue isEqualToString:@"a🚀你b!"]);
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(5u, 1u)));
  EXPECT(SelectionTestApp::batches.empty());

  // 6. User edit attaches canonical UTF-8 selection payload [anchor, focus, 1, 0, 0, 0] atomically on Change.
  editor.string = @"a🚀你b!?";
  editor.selectedRange = NSMakeRange(6u, 1u);  // '?' -> UTF-8 [10, 11]
  SelectionTestApp::batches.clear();
  fire_did_change(field, editor);
  EXPECT(SelectionTestApp::batches.size() == 1u);
  if (SelectionTestApp::batches.size() == 1u) {
    const auto &ev = SelectionTestApp::batches[0][0];
    EXPECT(ev.kind == NV_TEXT_INPUT_EVENT_CHANGE);
    EXPECT(ev.text == "a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b!?");
    EXPECT(ev.payload[0] == 10u && ev.payload[1] == 11u && ev.payload[2] == 1u);
  }
  // Subsequent notification with identical selection after edit is suppressed (no duplicate SelectionChange).
  SelectionTestApp::batches.clear();
  [[NSNotificationCenter defaultCenter] postNotificationName:NSTextViewDidChangeSelectionNotification object:editor];
  EXPECT(SelectionTestApp::batches.empty());

  // 7. IME composition suppresses SelectionChange and defers controlled selection_gen=4 until cancel.
  SelectionTestApp::batches.clear();
  [editor setMarkedText:@"ni" selectedRange:NSMakeRange(2u, 0u) replacementRange:NSMakeRange(7u, 0u)];
  EXPECT(editor.hasMarkedText);
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "ni");
  SelectionTestApp::sel_start = 0u;
  SelectionTestApp::sel_end = 1u;
  SelectionTestApp::sel_gen = 4u;
  [v.nvHost dispatchCustomEvent:@"sync" onNodeId:1u];
  EXPECT(SelectionTestApp::batches.empty());
  // Cancel IME back to pre-composition text -> deferred selection_gen=4 applies [0, 1].
  [editor setMarkedText:@"" selectedRange:NSMakeRange(0u, 0u) replacementRange:editor.markedRange];
  [editor unmarkText];
  drain_editor_callbacks();
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(0u, 1u)));

  // 8. When NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE listener bit is OFF, SelectionChange is NOT emitted.
  SelectionTestApp::listen_selection = false;
  SelectionTestApp::sel_gen = 0u;
  [v.nvHost dispatchCustomEvent:@"sync" onNodeId:1u];
  SelectionTestApp::batches.clear();
  editor.selectedRange = NSMakeRange(3u, 0u);
  EXPECT(SelectionTestApp::batches.empty());

  [live.window makeFirstResponder:nil];
  EXPECT(SelectionTestApp::focus_events.back() == NV_INTERACTION_EVENT_BLUR);
}

// Focus by click / Tab / `makeFirstResponder:` reports the caret before any keystroke: AppKit's
// `controlTextDidBeginEditing:` only fires on the first text mutation.
void test_focus_before_typing_emits_selection_change() {
  reset_app("hello");
  LiveInput live(102u);
  NSTextView *editor = live.focus();
  EXPECT(SelectionTestApp::focus_events == std::vector<uint32_t>{NV_INTERACTION_EVENT_FOCUS});
  // Focus selects all; the app learns the live selection.
  auto changes = selection_changes();
  EXPECT(changes.size() == 1u && is_selection(changes[0], 0u, 5u));

  SelectionTestApp::batches.clear();
  editor.selectedRange = NSMakeRange(2u, 0u);
  changes = selection_changes();
  EXPECT(changes.size() == 1u && is_selection(changes[0], 2u, 2u));
  EXPECT(SelectionTestApp::batches.size() == 1u);  // no `Change`: nothing was typed

  // Blur and refocus: the shared field editor is observed again and reports select-all anew.
  [live.window makeFirstResponder:nil];
  EXPECT(SelectionTestApp::focus_events.back() == NV_INTERACTION_EVENT_BLUR);
  SelectionTestApp::batches.clear();
  editor = live.focus();
  changes = selection_changes();
  EXPECT(changes.size() == 1u && is_selection(changes[0], 0u, 5u));
  SelectionTestApp::batches.clear();
  editor.selectedRange = NSMakeRange(5u, 0u);
  changes = selection_changes();
  EXPECT(changes.size() == 1u && is_selection(changes[0], 5u, 5u));
}

// A `readOnly` field accepts first responder like a web `readonly` input: its text is selectable
// (emitting `SelectionChange`) but never editable.
void test_read_only_field_focus_emits_selection_change() {
  reset_app("world");
  SelectionTestApp::read_only = true;
  LiveInput live(103u);
  EXPECT(!live.field.editable && live.field.selectable);
  EXPECT(live.field.acceptsFirstResponder);
  NSTextView *editor = live.focus();
  EXPECT(editor != nil && !editor.editable);
  EXPECT(SelectionTestApp::focus_events == std::vector<uint32_t>{NV_INTERACTION_EVENT_FOCUS});

  SelectionTestApp::batches.clear();
  editor.selectedRange = NSMakeRange(1u, 2u);
  auto changes = selection_changes();
  EXPECT(changes.size() == 1u && is_selection(changes[0], 1u, 3u));

  SelectionTestApp::batches.clear();
  [editor insertText:@"zz" replacementRange:editor.selectedRange];
  EXPECT([live.field.stringValue isEqualToString:@"world"]);
  EXPECT(SelectionTestApp::batches.empty());

  [live.window makeFirstResponder:nil];
  EXPECT(SelectionTestApp::focus_events.back() == NV_INTERACTION_EVENT_BLUR);
}

// A controlled `selection_gen` published while unfocused applies the moment focus attaches the
// field editor (again after a blur), without a keystroke and without echoing `SelectionChange`.
void test_unfocused_selection_gen_flushes_on_focus() {
  reset_app("hello world");
  SelectionTestApp::sel_start = 6u;
  SelectionTestApp::sel_end = 11u;
  SelectionTestApp::sel_gen = 1u;
  LiveInput live(104u);
  NSTextView *editor = live.focus();
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(6u, 5u)));
  EXPECT(selection_changes().empty());

  [live.window makeFirstResponder:nil];
  SelectionTestApp::sel_start = 2u;
  SelectionTestApp::sel_end = 2u;
  SelectionTestApp::sel_gen = 2u;
  live.rerender();
  EXPECT(live.field.currentEditor == nil);
  SelectionTestApp::batches.clear();
  editor = live.focus();
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(2u, 0u)));
  EXPECT(selection_changes().empty());
}

// A synchronous app rejects an edit (keeps `value`, same `value_gen`) and requests a caret in
// the same answer: the caret clamps against the restored text, not the rejected empty text.
void test_sync_rejected_edit_applies_requested_selection() {
  reset_app("hello");
  LiveInput live(105u);
  NSTextView *editor = live.focus();
  SelectionTestApp::reject_change = true;
  SelectionTestApp::sync_reply_sel = true;
  SelectionTestApp::sync_reply_start = 3u;
  SelectionTestApp::sync_reply_end = 3u;
  SelectionTestApp::sync_reply_gen = 1u;
  SelectionTestApp::batches.clear();
  [editor selectAll:nil];
  [editor deleteBackward:nil];
  bool saw_empty_change = false;
  for (const auto &batch : SelectionTestApp::batches) {
    for (const auto &ev : batch) saw_empty_change |= ev.kind == NV_TEXT_INPUT_EVENT_CHANGE && ev.text.empty();
  }
  EXPECT(saw_empty_change);
  EXPECT([live.field.stringValue isEqualToString:@"hello"]);
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(3u, 0u)));
  // The applied caret is the echo baseline: re-posting it emits nothing.
  SelectionTestApp::batches.clear();
  [[NSNotificationCenter defaultCenter] postNotificationName:NSTextViewDidChangeSelectionNotification object:editor];
  EXPECT(selection_changes().empty());
}

// A programmatic `value` write (`selection_gen == 0`) moves the native caret in UTF-8 terms: the
// echo baseline follows it, so a user move back to the old offset is reported.
void test_programmatic_value_write_resets_echo_baseline() {
  reset_app("hello");
  LiveInput live(106u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(2u, 0u);  // "he|llo" -> UTF-8 2
  SelectionTestApp::batches.clear();
  SelectionTestApp::value = "\xC3\xA9" "ello";  // "éello": UTF-16 2 is now UTF-8 3
  SelectionTestApp::value_gen = 1u;
  live.rerender();
  EXPECT([live.field.stringValue isEqualToString:@"\u00E9ello"]);
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(2u, 0u)));
  EXPECT(selection_changes().empty());
  // UTF-16 1 ("é|") is UTF-8 2, the pre-write offset: still a genuine move.
  editor.selectedRange = NSMakeRange(1u, 0u);
  const auto changes = selection_changes();
  EXPECT(changes.size() == 1u && is_selection(changes[0], 2u, 2u));
}

// Return after a silently ended IME composition commits `Change` + `Submit`: that user edit
// consumes the controlled `selection_gen` deferred during composition (with or without a live
// selection), so it is never applied afterwards.
void test_submit_after_silent_ime_end_consumes_pending_selection_gen() {
  using nv::text_input::TextSelection;
  for (const bool with_selection : {true, false}) {
    nv::text_input::apple::TextInputPluginState state;
    auto &st = state.nodes[7u];
    st.composing = true;
    st.last_committed = "ab";
    st.last_selection_gen = 4u;
    st.pending_selection = TextSelection{0u, 0u};
    st.pending_selection_gen = 5u;
    const auto sel = with_selection ? std::optional<TextSelection>{TextSelection{3u, 3u}} : std::nullopt;
    EXPECT(state.handle_submit(7u, @"abx", NO, sel));
    const auto &after = state.nodes[7u];
    EXPECT(!after.composing && after.last_committed == "abx");
    EXPECT(after.last_selection_gen == 5u);
    EXPECT(!after.pending_selection.has_value() && !after.pending_selection_gen.has_value());
    EXPECT(after.last_selection == (with_selection ? sel : std::nullopt));
  }
}

// Preserving the caret across a text write never splits a surrogate pair or grapheme.
void test_preserving_selection_clamps_to_composed_characters() {
  NSTextField *field = nv::text_input::apple::make_input_field(false);
  field.frame = NSMakeRect(0, 0, 200, 24);
  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 240, 60)
                                              styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
  win.releasedWhenClosed = NO;
  [win.contentView addSubview:field];
  field.stringValue = @"abcdef";
  EXPECT([win makeFirstResponder:field]);
  NSTextView *editor = (NSTextView *)field.currentEditor;
  const auto rewrite = [&](NSString *before, NSRange sel, NSString *after) {
    field.stringValue = before;
    editor.selectedRange = sel;
    nv::text_input::apple::write_text_input_preserving_selection(field, after);
    EXPECT([field.stringValue isEqualToString:after]);
    return editor.selectedRange;
  };
  // Caret between the surrogates of "a🚀" snaps back to the emoji's start.
  EXPECT(NSEqualRanges(rewrite(@"abcd", NSMakeRange(2u, 0u), @"a🚀"), NSMakeRange(1u, 0u)));
  // A selection starting and ending mid-emoji widens to the whole emojis.
  EXPECT(NSEqualRanges(rewrite(@"abcdef", NSMakeRange(2u, 2u), @"a🚀🚀"), NSMakeRange(1u, 4u)));
  // Out of bounds clamps to the end; an emoji-aligned caret stays put.
  EXPECT(NSEqualRanges(rewrite(@"abcdef", NSMakeRange(6u, 0u), @"🚀"), NSMakeRange(2u, 0u)));
  EXPECT(NSEqualRanges(rewrite(@"abcdef", NSMakeRange(3u, 0u), @"a🚀b"), NSMakeRange(3u, 0u)));
  // Inside a combining sequence ("e" + U+0301) the caret snaps before the grapheme.
  EXPECT(NSEqualRanges(rewrite(@"abc", NSMakeRange(1u, 0u), @"e\u0301x"), NSMakeRange(0u, 0u)));
  [win makeFirstResponder:nil];
}

}  // namespace

void run_apple_text_input_selection_tests() {
  test_utf8_utf16_nsrange_clamping_and_surrogates();
  test_appkit_selection_tracking_controlled_gen_and_echo_suppression();
  test_return_in_field_editor();
  test_field_editor_line_breaks();
  test_submit_unchanged_over_limit_value();
  test_ime_commit_includes_repeated_characters();
  test_limit_recounts_across_joined_suffix();
  test_rejected_keystroke_preserves_undo();
  test_partially_accepted_edit_undo();
  test_tab_closes_preedit_without_losing_focus();
  test_ime_at_length_limit();
  test_tab_reselects_only_field();
  test_ime_replaces_text_across_marked_range();
  test_max_length_preserves_unedited_text();
  test_limit_on_silent_ime_commit();
  test_field_editor_reports_edits_atomically_and_moves_separately();
  test_field_editor_undo_redo_and_reuse();
  test_marked_text_commit_and_deferred_reset_on_blur();
  test_blur_preserves_native_commit_without_a_reset();
  test_length_changing_preedit_and_cancel();
  test_clamped_edit_reports_only_the_new_caret();
  test_normalized_value_accepts_selection_changes();
  test_focus_before_typing_emits_selection_change();
  test_read_only_field_focus_emits_selection_change();
  test_unfocused_selection_gen_flushes_on_focus();
  test_sync_rejected_edit_applies_requested_selection();
  test_programmatic_value_write_resets_echo_baseline();
  test_submit_after_silent_ime_end_consumes_pending_selection_gen();
  test_preserving_selection_clamps_to_composed_characters();
  test_blur_at_length_limit();
  test_paste_keeps_whole_clusters();
  test_limit_counts_joins_at_the_selection();
  test_large_paste_preserves_both_sides();
  test_rejected_composition_keeps_previous_undo();
  test_rejected_preedit_never_undoes_an_intervening_action();
  test_over_limit_history();
  test_mixed_grapheme_history();
  test_multiline_crlf_boundaries();
  test_backspace_during_rejected_commit();
  test_newline_history();
  test_full_storage_edit_does_not_hide_the_mark();
  test_ime_newline_history();
  for (bool styled : {false, true}) {
    test_disabled_field_releases_shared_editor(true, styled);
    test_disabled_field_releases_shared_editor(false, styled);
    test_reenabled_field_reclaims_the_editor(styled);
  }
  test_disable_commits_the_live_text();
  test_disable_cancels_the_mark_but_normal_blur_commits();
  test_ime_newlines_with_host_storage_delegate();
}
