// Apple (`nv::text_input_apple`) selection tracking (`SelectionChange` + `Change` selection
// payload) and controlled `selection_gen` sync tests (UTF-8 <-> UTF-16 clamping, emoji/CJK,
// echo suppression, listener bitmask gating, IME deferral) driven through a live `NSWindow`:
// focus via `makeFirstResponder:` attaches the field editor exactly as a click or Tab does.

#import <nv/text_input/apple/plugin.h>
#import <nv/text_input/apple/mac_input_field.h>
#import "../State.h"
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/text_input/nv_text_input_tables.generated.h>

#include <algorithm>
#include <array>
#include <cstdio>
#include <limits>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

/// Focuses `field` as a click or Tab does: `makeFirstResponder:` in its window (one is created
/// around the field's root view on first use) attaches the field editor. A no-op when focused.
void focus_text_field(NSTextField *field) {
  NSWindow *win = field.window;
  if (win == nil) {
    static NSMutableArray<NSWindow *> *windows = [NSMutableArray array];
    NSView *root = field;
    while (root.superview != nil) root = root.superview;
    win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 320, 120)
                                      styleMask:NSWindowStyleMaskTitled
                                        backing:NSBackingStoreBuffered
                                          defer:NO];
    win.releasedWhenClosed = NO;
    win.contentView = root;
    [windows addObject:win];
  }
  if (field.currentEditor != nil && win.firstResponder == field.currentEditor) return;
  [win makeFirstResponder:field];
}

void blur_text_field(NSTextField *field) { [field.window makeFirstResponder:nil]; }

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL (selection) line %d: %s\n", line, expr);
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

void fire_did_change(NSTextField *field, NSTextView *editor = nil) {
  NSDictionary *info = editor != nil ? @{@"NSFieldEditor" : editor} : nil;
  [field.delegate controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification
                                                                     object:field
                                                                   userInfo:info]];
}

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

struct RecordedSelectionEvent {
  uint64_t table;
  uint32_t kind;
  std::string text;
  std::array<uint32_t, 6> payload;
};

struct SelectionTestApp {
  static constexpr uint32_t kInput = 2u;
  static inline std::vector<std::vector<RecordedSelectionEvent>> batches;
  static inline std::vector<uint32_t> focus_events;  // NV_INTERACTION_EVENT_FOCUS / _BLUR
  static inline bool listen_selection = true;
  static inline bool read_only = false;
  static inline bool reject_change = false;  // answer `Change` by keeping `value` (controlled rejection)
  static inline std::string value = "a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b";
  static inline uint32_t value_gen = 0u;
  static inline uint32_t sel_start = 0u;
  static inline uint32_t sel_end = 0u;
  static inline uint32_t sel_gen = 0u;
  static inline bool sync_reply_sel = false;
  static inline uint32_t sync_reply_start = 0u;
  static inline uint32_t sync_reply_end = 0u;
  static inline uint32_t sync_reply_gen = 0u;

  bool built = false;
  bool dirty = true;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) { return new SelectionTestApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<SelectionTestApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<SelectionTestApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    if (!app->built) {
      app->built = true;
      declare_tables_with_text_input(b);
      b.create_nodes({1u, kInput});
      b.set_children(1u, {kInput});
    }
    std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    row[NV_TABLE_TEXT_INPUT_EVENTS_WORD] =
        NV_TEXT_INPUT_EVENT_SET_CHANGE | (listen_selection ? NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE : 0u);
    const uint32_t mask = (1u << NV_TABLE_TEXT_INPUT_EVENTS_WORD) |
                          set_field(row, NV_TABLE_TEXT_INPUT_VALUE_GEN, value_gen) |
                          set_field(row, NV_TABLE_TEXT_INPUT_SELECTION_START, sel_start) |
                          set_field(row, NV_TABLE_TEXT_INPUT_SELECTION_END, sel_end) |
                          set_field(row, NV_TABLE_TEXT_INPUT_SELECTION_GEN, sel_gen) |
                          set_field(row, NV_TABLE_TEXT_INPUT_READ_ONLY, read_only ? 1u : 0u);
    b.patch(kTextInputSlot, kInput, mask, row);
    b.set_string(kTextInputSlot, kInput, NV_TABLE_TEXT_INPUT_VALUE.word, value);
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<SelectionTestApp *>(h);
    std::vector<RecordedSelectionEvent> rec;
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_CUSTOM) {
        app->dirty = true;
        continue;
      }
      if (ev.table == NV_TABLE_INTERACTION &&
          (ev.event == NV_INTERACTION_EVENT_FOCUS || ev.event == NV_INTERACTION_EVENT_BLUR)) {
        focus_events.push_back(ev.event);
        continue;
      }
      if (ev.table != NV_TABLE_TEXT_INPUT_KEY) continue;
      std::array<uint32_t, 6> p{};
      std::copy(std::begin(ev.payload), std::end(ev.payload), p.begin());
      const std::string text(nv::host::event_text(ev, batch));
      rec.push_back({ev.table, ev.event, text, p});
      if (ev.event == NV_TEXT_INPUT_EVENT_CHANGE) {
        if (!reject_change) value = text;
        if (sync_reply_sel) {
          sel_start = sync_reply_start;
          sel_end = sync_reply_end;
          sel_gen = sync_reply_gen;
          sync_reply_sel = false;
        }
        app->dirty = true;
      }
    }
    if (!rec.empty()) batches.push_back(std::move(rec));
    return app->dirty ? 1u : 0u;
  }
};

/// Resets the app to `value` with no controlled selection and every flag off.
void reset_app(std::string value) {
  SelectionTestApp::batches.clear();
  SelectionTestApp::focus_events.clear();
  SelectionTestApp::listen_selection = true;
  SelectionTestApp::read_only = false;
  SelectionTestApp::reject_change = false;
  SelectionTestApp::value = std::move(value);
  SelectionTestApp::value_gen = 0u;
  SelectionTestApp::sel_start = 0u;
  SelectionTestApp::sel_end = 0u;
  SelectionTestApp::sel_gen = 0u;
  SelectionTestApp::sync_reply_sel = false;
}

/// A live surface hosting the app's single text input inside an `NSWindow`.
struct LiveInput {
  RCTNvMacComponentView *view = nil;
  NSWindow *window = nil;
  NSTextField *field = nil;

  LiveInput(uint32_t surface_id) {
    view = make_view();
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    EXPECT([view attachNvInterface:&SelectionTestApp::get_interface surfaceId:surface_id]);
    field = (NSTextField *)[view nativeViewForNodeId:SelectionTestApp::kInput];
    EXPECT([field isKindOfClass:[NvInputTextField class]]);
    window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 320, 120)
                                         styleMask:NSWindowStyleMaskTitled
                                           backing:NSBackingStoreBuffered
                                             defer:NO];
    window.releasedWhenClosed = NO;
    window.contentView = view;
  }
  ~LiveInput() {
    [window makeFirstResponder:nil];
    window.contentView = nil;
  }

  /// Focuses the field the way a click or Tab does and returns its attached field editor.
  NSTextView *focus() {
    EXPECT([window makeFirstResponder:field]);
    NSTextView *editor = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
    EXPECT(editor != nil && window.firstResponder == editor);
    return editor;
  }
  void rerender() { [view.nvHost dispatchCustomEvent:@"sync" onNodeId:1u]; }
};

/// The `SelectionChange` events recorded since the last `batches.clear()`.
std::vector<RecordedSelectionEvent> selection_changes() {
  std::vector<RecordedSelectionEvent> out;
  for (const auto &batch : SelectionTestApp::batches) {
    for (const auto &ev : batch) {
      if (ev.kind == NV_TEXT_INPUT_EVENT_SELECTION_CHANGE) out.push_back(ev);
    }
  }
  return out;
}

bool is_selection(const RecordedSelectionEvent &ev, uint32_t anchor, uint32_t focus) {
  return ev.payload[0] == anchor && ev.payload[1] == focus && ev.payload[2] == 1u;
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
  fire_did_change(field, editor);
  SelectionTestApp::batches.clear();
  SelectionTestApp::sel_start = 0u;
  SelectionTestApp::sel_end = 1u;
  SelectionTestApp::sel_gen = 4u;
  [v.nvHost dispatchCustomEvent:@"sync" onNodeId:1u];
  EXPECT(SelectionTestApp::batches.empty());
  // Cancel IME back to pre-composition text -> deferred selection_gen=4 applies [0, 1].
  [editor setMarkedText:@"" selectedRange:NSMakeRange(7u, 0u) replacementRange:editor.markedRange];
  [editor unmarkText];
  fire_did_change(field, editor);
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

// The field editor can announce its new range before controlTextDidChange. The edit must
// carry that range itself so a mask still knows the selection the user edited.
void test_field_editor_reports_edits_atomically_and_moves_separately() {
  reset_app("1234");
  LiveInput live(107u);
  NSTextView *editor = live.focus();
  auto &batches = SelectionTestApp::batches;
  const auto expect_change = [&](std::string_view text, uint32_t caret) {
    EXPECT(batches.size() == 1u && batches.front().size() == 1u);
    if (!batches.empty() && !batches.front().empty()) {
      const auto &ev = batches.front().front();
      EXPECT(ev.kind == NV_TEXT_INPUT_EVENT_CHANGE && ev.text == text && is_selection(ev, caret, caret));
    }
    batches.clear();
  };
  const auto expect_move = [&](uint32_t anchor, uint32_t focus) {
    const auto changes = selection_changes();
    EXPECT(batches.size() == 1u && changes.size() == 1u && is_selection(changes.front(), anchor, focus));
    batches.clear();
  };

  batches.clear();
  editor.selectedRange = NSMakeRange(2u, 0u);
  expect_move(2u, 2u);
  [editor insertText:@"5" replacementRange:NSMakeRange(NSNotFound, 0u)];
  expect_change("12534", 3u);
  [editor deleteBackward:nil];
  expect_change("1234", 2u);
  [editor deleteForward:nil];
  expect_change("124", 2u);
  [editor moveLeft:nil];
  expect_move(1u, 1u);
  editor.selectedRange = NSMakeRange(1u, 2u);
  expect_move(1u, 3u);
  [editor deleteForward:nil];
  expect_change("1", 1u);
  [editor moveLeft:nil];
  expect_move(0u, 0u);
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
    st.pre_comp = "ab";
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
  test_field_editor_reports_edits_atomically_and_moves_separately();
  test_focus_before_typing_emits_selection_change();
  test_read_only_field_focus_emits_selection_change();
  test_unfocused_selection_gen_flushes_on_focus();
  test_sync_rejected_edit_applies_requested_selection();
  test_programmatic_value_write_resets_echo_baseline();
  test_submit_after_silent_ime_end_consumes_pending_selection_gen();
  test_preserving_selection_clamps_to_composed_characters();
}
