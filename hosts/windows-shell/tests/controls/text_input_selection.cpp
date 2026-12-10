// Windows-only live `nv.text_input` selection suite on a hidden `NvWinHostWindow`: controlled
// `selection_gen` through `EM_SETSEL` / `EM_EXSETSEL` (UTF-8 bytes <-> UTF-16, CRLF on multiline
// `EDIT`), `EN_SELCHANGE` and keyboard caret moves reported as `SelectionChange`, post-edit carets
// on `Change`, edit verdicts that reject an edit while publishing `selection_gen`, and the caret
// surviving control recreation (`EDIT` -> multiline `EDIT` -> `RICHEDIT50W`) unless the same frame
// publishes a new `selection_gen`.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/windows/host_window.hpp>

#if NV_MOD_TEXT_INPUT
#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>
#include <nv/text_input/windows/component.hpp>
#include <richedit.h>
#endif

#include <string>
#include <utility>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

#if NV_MOD_TEXT_INPUT
namespace ti = nv::text_input;

constexpr uint32_t kSpansRes = 710u;

void pump() {
  MSG msg{};
  for (int i = 0; i < 200 && ::PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
}

void sync(NvWinHostWindow& window) {
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  pump();
}

std::pair<DWORD, DWORD> edit_sel(HWND edit) {
  DWORD s0 = 0u, s1 = 0u;
  ::SendMessageW(edit, EM_GETSEL, reinterpret_cast<WPARAM>(&s0), reinterpret_cast<LPARAM>(&s1));
  return {s0, s1};
}

std::pair<LONG, LONG> rich_sel(HWND rich) {
  CHARRANGE cr{-1, -1};
  ::SendMessageW(rich, EM_EXGETSEL, 0, reinterpret_cast<LPARAM>(&cr));
  return {cr.cpMin, cr.cpMax};
}

void add_input(h::Nv02Writer& w, uint32_t id, std::string_view value) {
  w.create(id);
  sized(w, id, 220.0f, 60.0f);
  (void)w.set_str(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, value);
  events(w, id, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE});
}

void publish_selection(h::Nv02Writer& w, uint32_t id, uint32_t anchor, uint32_t focus, uint32_t gen) {
  w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, anchor);
  w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, focus);
  w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, gen);
}

void bind_spans(h::Nv02Writer& w, uint32_t id) {
  const ti::TextInputSpan spans[1] = {ti::TextInputSpan{.start_byte = 0u, .end_byte = 2u, .font_weight = 700u}};
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(spans));
  w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);
}

size_t count(const ScriptedApp& app, NvTextInputEvent kind, uint32_t id) {
  return app.count(NV_TABLE_TEXT_INPUT_KEY, kind, id);
}

bool payload_is(const h::testing::RecordedEvent* e, uint32_t anchor, uint32_t focus) {
  return e != nullptr && e->ev.payload[0] == anchor && e->ev.payload[1] == focus &&
         e->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT;
}

void test_edit_and_richedit_selection_round_trips() {
  constexpr uint32_t kLine = 2u, kRich = 3u, kNotes = 4u;
  // "Hi 🚀 code": bytes [3, 7) = U+1F680 = UTF-16 [3, 5); 12 bytes = 10 UTF-16 units.
  const std::string kText = "Hi \xF0\x9F\x9A\x80 code";
  ScriptedApp app;
  app.w.create(1u);
  add_input(app.w, kLine, kText);
  add_input(app.w, kRich, kText);
  bind_spans(app.w, kRich);
  add_input(app.w, kNotes, "ab\ncd");
  app.w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  const uint32_t kids[] = {kLine, kRich, kNotes};
  app.w.set_children(1u, kids);
  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };
  NvWinHostWindow window(WinHostWindowOptions{.title = "ti-sel", .width = 320, .height = 240, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump();
  const NvWinVisualTree& tree = window.host().visual_tree();
  HWND line = nv::text_input_windows::control_for_node(tree, kLine);
  HWND rich = nv::text_input_windows::control_for_node(tree, kRich);
  HWND notes = nv::text_input_windows::control_for_node(tree, kNotes);
  NV_CHECK(line != nullptr && rich != nullptr && notes != nullptr);
  wchar_t cls[32]{};
  ::GetClassNameW(rich, cls, 32);
  const bool is_rich = std::wstring(cls) == L"RICHEDIT50W";

  // 1. `selection_gen` (anchor 12, focus 3 — backward, through the emoji) lands as UTF-16 [3, 10);
  //    byte 4 on "ab\ncd" is UTF-16 5 on the CRLF `EDIT`. No echo is reported.
  app.events.clear();
  publish_selection(app.w, kLine, 12u, 3u, 1u);
  publish_selection(app.w, kRich, 12u, 3u, 1u);
  publish_selection(app.w, kNotes, 4u, 4u, 1u);
  sync(window);
  NV_CHECK(edit_sel(line) == std::make_pair(DWORD{3}, DWORD{10}));
  if (is_rich) NV_CHECK(rich_sel(rich) == std::make_pair(LONG{3}, LONG{10}));
  NV_CHECK(edit_sel(notes) == std::make_pair(DWORD{5}, DWORD{5}));
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kRich) == 0u);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);

  // 2. A user selection on RichEdit arrives as `EN_SELCHANGE` and is reported in UTF-8 bytes.
  if (is_rich) {
    CHARRANGE cr{0, 5};  // "Hi " + U+1F680 -> bytes [0, 7)
    ::SendMessageW(rich, EM_EXSETSEL, 0, reinterpret_cast<LPARAM>(&cr));
    NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kRich) == 1u);
    NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 0u, 7u));
  }

  // 3. Keyboard caret moves on plain `EDIT` (single line, then CRLF multiline).
  ::SendMessageW(line, EM_SETSEL, 0, 0);
  ::SendMessageW(line, WM_KEYDOWN, VK_END, 0);
  NV_CHECK(edit_sel(line) == std::make_pair(DWORD{10}, DWORD{10}));
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 12u, 12u));
  ::SendMessageW(notes, EM_SETSEL, 0, 0);
  ::SendMessageW(notes, WM_KEYDOWN, VK_END, 0);  // end of the first line: before "\r\n"
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 2u, 2u));

  // 4. A user edit carries its CRLF-mapped caret on `Change`, with no trailing `SelectionChange`.
  const size_t sel_before = count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes);
  ::SendMessageW(notes, EM_SETSEL, 6, 6);
  ::SendMessageW(notes, EM_REPLACESEL, TRUE, reinterpret_cast<LPARAM>(L"\r\nX"));
  pump();
  const auto* ch = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(ch != nullptr && ch->ev.node == kNotes && ch->text == "ab\ncd\nX" && payload_is(ch, 7u, 7u));
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == sel_before);
}

void test_rejected_edit_selection_gen_and_control_recreation() {
  constexpr uint32_t kLine = 2u;
  ScriptedApp app;
  app.w.create(1u);
  add_input(app.w, kLine, "hello");
  const uint32_t kids[] = {kLine};
  app.w.set_children(1u, kids);
  uint32_t gen = 0u;
  bool reject = true;
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) return;
    if (reject) {
      publish_selection(a.w, kLine, 3u, 3u, ++gen);  // keeps `value`, moves the caret
    } else {
      (void)a.w.set_str(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };
  NvWinHostWindow window(WinHostWindowOptions{.title = "ti-verdict", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump();
  const NvWinVisualTree& tree = window.host().visual_tree();
  HWND line = nv::text_input_windows::control_for_node(tree, kLine);
  NV_CHECK(line != nullptr);

  // The user clears the field; the app rejects it and moves the caret in the same frame.
  app.events.clear();
  ::SendMessageW(line, EM_SETSEL, 0, -1);
  ::SendMessageW(line, EM_REPLACESEL, TRUE, reinterpret_cast<LPARAM>(L""));
  pump();
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_CHANGE, kLine) == 1u);
  NV_CHECK(nv::text_input_windows::control_text(line) == "hello");
  NV_CHECK(edit_sel(line) == std::make_pair(DWORD{3}, DWORD{3}));
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);

  // Recreating the control keeps the text and the user's selection.
  reject = false;
  ::SendMessageW(line, EM_SETSEL, 1, 4);
  app.w.set_bool(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  sync(window);
  HWND multi = nv::text_input_windows::control_for_node(tree, kLine);
  NV_CHECK(multi != nullptr && multi != line && !::IsWindow(line));
  NV_CHECK(nv::text_input_windows::control_text(multi) == "hello");
  NV_CHECK(edit_sel(multi) == std::make_pair(DWORD{1}, DWORD{4}));

  bind_spans(app.w, kLine);
  sync(window);
  HWND rich = nv::text_input_windows::control_for_node(tree, kLine);
  NV_CHECK(rich != nullptr && nv::text_input_windows::control_text(rich) == "hello");
  wchar_t cls[32]{};
  ::GetClassNameW(rich, cls, 32);
  if (std::wstring(cls) == L"RICHEDIT50W") {
    NV_CHECK(rich != multi && rich_sel(rich) == std::make_pair(LONG{1}, LONG{4}));
  }
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_CHANGE, kLine) == 1u);

  // A `selection_gen` bump in the same frame as a recreation wins over the carried selection
  // (backward anchor 5 -> focus 0 lands as the ordered range [0, 5)), without an echo.
  ::SendMessageW(rich, EM_SETSEL, 1, 4);
  pump();
  const size_t sel_changes = count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine);
  app.w.set_bool(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, false);
  publish_selection(app.w, kLine, 5u, 0u, ++gen);
  sync(window);
  HWND single = nv::text_input_windows::control_for_node(tree, kLine);
  NV_CHECK(single != nullptr && single != rich && !::IsWindow(rich));
  NV_CHECK(nv::text_input_windows::control_text(single) == "hello");
  NV_CHECK(edit_sel(single) == std::make_pair(DWORD{0}, DWORD{5}));
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == sel_changes);
}
#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_win_text_input_selection() {
#if NV_MOD_TEXT_INPUT
  test_edit_and_richedit_selection_round_trips();
  test_rejected_edit_selection_gen_and_control_recreation();
#endif
}
