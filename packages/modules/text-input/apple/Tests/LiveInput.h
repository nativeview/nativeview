#pragma once

#import "Support.h"

#include <algorithm>
#include <array>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace {

struct RecordedSelectionEvent {
  uint64_t table;
  uint32_t kind;
  std::string text;
  std::array<uint32_t, 6> payload;
};

struct SelectionTestApp {
  static constexpr uint32_t kInput = 2u, kPrevious = 3u;
  // Optional second field that lends the window's field editor to the input.
  static inline std::optional<bool> previous_disabled, disabled;
  static inline std::vector<std::vector<RecordedSelectionEvent>> batches;
  static inline std::vector<uint32_t> focus_events;  // NV_INTERACTION_EVENT_FOCUS / _BLUR
  static inline bool listen_selection = true;
  static inline bool multiline = false;
  static inline bool read_only = false;
  static inline bool reject_change = false;  // answer `Change` by keeping `value` (controlled rejection)
  static inline std::string value = "a\xF0\x9F\x9A\x80\xE4\xBD\xA0" "b";
  static inline uint32_t max_length = 0u;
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
      if (previous_disabled) {
        b.create_nodes({kPrevious});
        b.set_children(1u, {kPrevious, kInput});
        std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> previous{};
        std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), previous.begin());
        b.patch(kTextInputSlot, kPrevious, set_field(previous, NV_TABLE_TEXT_INPUT_MULTILINE, !multiline), previous);
        b.set_string(kTextInputSlot, kPrevious, NV_TABLE_TEXT_INPUT_VALUE.word, "First");
      } else {
        b.set_children(1u, {kInput});
      }
    }
    const auto set_disabled = [&](uint32_t node, std::optional<bool> flag) {
      if (!flag) return;
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> interaction{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), interaction.begin());
      b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), node,
              set_field(interaction, NV_TABLE_INTERACTION_DISABLED, *flag), interaction);
    };
    set_disabled(kPrevious, previous_disabled);
    set_disabled(kInput, disabled);
    std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), row.begin());
    row[NV_TABLE_TEXT_INPUT_EVENTS_WORD] =
        NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SUBMIT | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START |
        NV_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END |
        (listen_selection ? NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE : 0u);
    const uint32_t mask = (1u << NV_TABLE_TEXT_INPUT_EVENTS_WORD) |
                          set_field(row, NV_TABLE_TEXT_INPUT_MULTILINE, multiline ? 1u : 0u) |
                          set_field(row, NV_TABLE_TEXT_INPUT_MAX_LENGTH, max_length) |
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
  SelectionTestApp::previous_disabled.reset();
  SelectionTestApp::disabled.reset();
  SelectionTestApp::listen_selection = true;
  SelectionTestApp::multiline = false;
  SelectionTestApp::read_only = false;
  SelectionTestApp::reject_change = false;
  SelectionTestApp::value = std::move(value);
  SelectionTestApp::max_length = 0u;
  SelectionTestApp::value_gen = 0u;
  SelectionTestApp::sel_start = 0u;
  SelectionTestApp::sel_end = 0u;
  SelectionTestApp::sel_gen = 0u;
  SelectionTestApp::sync_reply_sel = false;
}

/// A live surface hosting the app's text input inside an `NSWindow`.
struct LiveInput {
  RCTNvMacComponentView *view = nil;
  NSWindow *window = nil;
  NSTextField *field = nil;

  LiveInput(uint32_t surface_id, Class windowClass = NSWindow.class) {
    view = make_view();
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    CHECK([view attachNvInterface:&SelectionTestApp::get_interface surfaceId:surface_id]);
    field = (NSTextField *)[view nativeViewForNodeId:SelectionTestApp::kInput];
    CHECK([field isKindOfClass:[NvInputTextField class]]);
    window = [[windowClass alloc] initWithContentRect:NSMakeRect(0, 0, 320, 120)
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
    CHECK([window makeFirstResponder:field]);
    NSTextView *editor = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
    CHECK(editor != nil && window.firstResponder == editor);
    return editor;
  }
  void key(NSString *characters, unsigned short code) {
    [window sendEvent:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
                                       timestamp:0 windowNumber:window.windowNumber context:nil
                                      characters:characters charactersIgnoringModifiers:characters
                                       isARepeat:NO keyCode:code]];
    drain_editor_callbacks();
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

void expect_commit(std::string_view committed, std::string_view text, std::optional<uint32_t> caret) {
  auto &batches = SelectionTestApp::batches;
  CHECK(batches.size() == 1u && batches.front().size() == 2u);
  if (batches.size() == 1u && batches.front().size() == 2u) {
    const auto &events = batches.front();
    CHECK(events[0].kind == NV_TEXT_INPUT_EVENT_COMPOSITION_END && events[0].text == committed);
    CHECK(events[1].kind == NV_TEXT_INPUT_EVENT_CHANGE && events[1].text == text);
    if (caret) CHECK(is_selection(events[1], *caret, *caret));
  }
  batches.clear();
}

void expect_event(uint32_t kind, std::string_view text, uint32_t anchor, uint32_t focus, int line) {
  auto &batches = SelectionTestApp::batches;
  const bool carries_range = kind == NV_TEXT_INPUT_EVENT_CHANGE || kind == NV_TEXT_INPUT_EVENT_SELECTION_CHANGE;
  const bool one = batches.size() == 1u && batches.front().size() == 1u;
  const auto *event = one ? &batches.front().front() : nullptr;
  if (!event || event->kind != kind || event->text != text || (carries_range && !is_selection(*event, anchor, focus))) {
    std::fprintf(stderr, "FAIL (field editor line %d) expected event %u '%.*s' [%u,%u], got %zu batches\n",
                 line, kind, static_cast<int>(text.size()), text.data(), anchor, focus, batches.size());
    for (const auto &batch : batches) {
      for (const auto &ev : batch) {
        std::fprintf(stderr, "  event %u '%s' [%u,%u]\n", ev.kind, ev.text.c_str(), ev.payload[0], ev.payload[1]);
      }
    }
    ++::g_failures;
  }
  batches.clear();
}

void expect_edit(std::string_view text, uint32_t caret, int line = __builtin_LINE()) {
  expect_event(NV_TEXT_INPUT_EVENT_CHANGE, text, caret, caret, line);
}

void expect_move(uint32_t anchor, uint32_t focus, int line = __builtin_LINE()) {
  expect_event(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, "", anchor, focus, line);
}

void expect_composition(uint32_t kind, std::string_view text, int line = __builtin_LINE()) {
  expect_event(kind, text, 0u, 0u, line);
}

}  // namespace
