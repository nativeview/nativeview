// Apple (`nv::text_input_apple`) selection tracking (`SelectionChange` + `Change` selection
// payload) and controlled `selection_gen` sync tests (UTF-8 <-> UTF-16 clamping, emoji/CJK,
// echo suppression, listener bitmask gating, IME deferral, and live AppKit field editor).

#import <nv/text_input/apple/plugin.h>
#import <nv/text_input/apple/mac_input_field.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/text_input/nv_text_input_tables.generated.h>

#include <algorithm>
#include <array>
#include <cstdio>
#include <limits>
#include <string>
#include <vector>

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

void fire_did_begin(NSTextField *field, NSTextView *editor = nil) {
  NSDictionary *info = editor != nil ? @{@"NSFieldEditor" : editor} : nil;
  [field.delegate controlTextDidBeginEditing:[NSNotification notificationWithName:NSControlTextDidBeginEditingNotification
                                                                           object:field
                                                                         userInfo:info]];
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
  static inline bool listen_selection = true;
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
                          set_field(row, NV_TABLE_TEXT_INPUT_SELECTION_GEN, sel_gen);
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
      if (ev.table != NV_TABLE_TEXT_INPUT_KEY) continue;
      std::array<uint32_t, 6> p{};
      std::copy(std::begin(ev.payload), std::end(ev.payload), p.begin());
      const std::string text(nv::host::event_text(ev, batch));
      rec.push_back({ev.table, ev.event, text, p});
      if (ev.event == NV_TEXT_INPUT_EVENT_CHANGE) {
        value = text;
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

void test_appkit_selection_tracking_controlled_gen_and_echo_suppression() {
  SelectionTestApp::batches.clear();
  SelectionTestApp::listen_selection = true;
  SelectionTestApp::value = "a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b";
  SelectionTestApp::value_gen = 0u;
  SelectionTestApp::sel_start = 1u;
  SelectionTestApp::sel_end = 8u;
  SelectionTestApp::sel_gen = 1u;  // set while unfocused -> deferred until field editor attaches!
  SelectionTestApp::sync_reply_sel = false;

  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  EXPECT([v attachNvInterface:&SelectionTestApp::get_interface surfaceId:101u]);

  NSTextField *field = (NSTextField *)[v nativeViewForNodeId:SelectionTestApp::kInput];
  EXPECT([field isKindOfClass:[NvInputTextField class]]);

  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 320, 120)
                                              styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
  win.releasedWhenClosed = NO;
  win.contentView = v;
  EXPECT([win makeFirstResponder:field]);
  NSTextView *editor = (NSTextView *)field.currentEditor;
  EXPECT([editor isKindOfClass:[NSTextView class]]);

  // 1. Pending unfocused selection (1..8 -> UTF-16 [1, 3]) applies on begin editing without echo!
  SelectionTestApp::batches.clear();
  fire_did_begin(field, editor);
  EXPECT(NSEqualRanges(editor.selectedRange, NSMakeRange(1u, 3u)));
  EXPECT(SelectionTestApp::batches.empty());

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

  fire_did_end(field);
}

}  // namespace

void run_apple_text_input_selection_tests() {
  test_utf8_utf16_nsrange_clamping_and_surrogates();
  test_appkit_selection_tracking_controlled_gen_and_echo_suppression();
}
