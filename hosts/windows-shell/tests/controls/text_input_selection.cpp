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
#include <nv/text_input/rect.hpp>
#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>
#include <nv/text_input/windows/component.hpp>
#include <richedit.h>
#endif

#include <cmath>
#include <string>
#include <utility>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

#if NV_MOD_TEXT_INPUT
namespace ti = nv::text_input;

constexpr uint32_t kSpansRes = 710u;

void sync(NvWinHostWindow& window) {
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  pump_win_messages();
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
  pump_win_messages();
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
  pump_win_messages();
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
  pump_win_messages();
  const NvWinVisualTree& tree = window.host().visual_tree();
  HWND line = nv::text_input_windows::control_for_node(tree, kLine);
  NV_CHECK(line != nullptr);

  // The user clears the field; the app rejects it and moves the caret in the same frame.
  app.events.clear();
  ::SendMessageW(line, EM_SETSEL, 0, -1);
  ::SendMessageW(line, EM_REPLACESEL, TRUE, reinterpret_cast<LPARAM>(L""));
  pump_win_messages();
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
  pump_win_messages();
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

void test_selection_rect_end_of_text_clusters() {
  constexpr uint32_t kLine = 30u;
  ScriptedApp app;
  app.w.create(1u);
  sized(app.w, 1u, 320.0f, 160.0f);
  app.w.create(kLine);
  sized(app.w, kLine, 260.0f, 40.0f);
  events(app.w, kLine, {NV_TEXT_INPUT_EVENT_SELECTION_RECT});
  const uint32_t kids[] = {kLine};
  app.w.set_children(1u, kids);

  NvWinHostWindow window(WinHostWindowOptions{.title = "ti-sel-rect", .width = 320, .height = 160, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  ::ShowWindow(window.hwnd(), SW_SHOW);
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_win_messages();

  const auto last_rect = [&](uint32_t want_gen) -> std::optional<ti::TextSelectionRect> {
    std::optional<ti::TextSelectionRect> found;
    for (const h::testing::RecordedEvent& rec : app.events) {
      if (rec.ev.table == NV_TABLE_TEXT_INPUT_KEY && rec.ev.node == kLine &&
          rec.ev.event == NV_TEXT_INPUT_EVENT_SELECTION_RECT) {
        std::array<uint32_t, 6> p{};
        for (size_t i = 0u; i < 6u; ++i) p[i] = rec.ev.payload[i];
        if (const auto r = ti::decode_selection_rect_payload(p); r && r->query_gen == want_gen) found = r;
      }
    }
    return found;
  };

  // 1) Exact native Uniscribe UTF-16 cluster boundary indices (including empty input, decomposed
  //    Hangul Jamo, Japanese combining dakuten `U+3099`, non-emoji ZWJ, US flag emoji, Indic
  //    Devanagari conjunct/matra, and forced `SCRIPT_ITEM` buffer growth past initial cap 16).
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(L"", 0u) == 0u);
  const std::wstring w_hangul = L"a\u1100\u1161\u11A8";
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(w_hangul.data(), w_hangul.size()) == 1u);
  const std::wstring w_dakuten = L"a\u304B\u3099";
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(w_dakuten.data(), w_dakuten.size()) == 1u);
  const std::wstring w_zwj_plain = L"a\u200D" L"b";
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(w_zwj_plain.data(), w_zwj_plain.size()) == 2u);
  const std::wstring w_flag = L"a\U0001F1FA\U0001F1F8";
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(w_flag.data(), w_flag.size()) == 1u);
  const std::wstring w_two_flags = L"\U0001F1FA\U0001F1F8\U0001F1EC\U0001F1E7";
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(w_two_flags.data(), w_two_flags.size()) == 4u);
  const std::wstring w_conjunct = L"a\u0915\u094D\u0937";
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(w_conjunct.data(), w_conjunct.size()) == 1u);
  const std::wstring w_matra = L"a\u0915\u093F";
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(w_matra.data(), w_matra.size()) == 1u);
  std::wstring many_runs;
  for (int i = 0; i < 6; ++i) many_runs += L"ab\u05D0\u0627\u0915\u4E2D";
  many_runs += L"a\u304B\u3099";  // > 24 alternating script runs forces `ScriptItemize` cap growth
  NV_CHECK(nv::text_input_windows::win32_final_cluster_start(many_runs.data(), many_runs.size()) == many_runs.size() - 2u);

  // 2) Live unfocused plain `EDIT` end-of-text queries compared directly against focused native
  //    caret position (`GetCaretPos`).
  const std::string_view samples[] = {
      "a\xE1\x84\x80\xE1\x85\xA1\xE1\x86\xA8",  // decomposed Hangul Jamo
      "a\xE3\x81\x8B\xE3\x82\x99",              // Japanese combining dakuten U+3099
      "a\xE2\x80\x8D" "b",                      // non-emoji ZWJ
      "a\xF0\x9F\x87\xBA\xF0\x9F\x87\xB8",      // US flag emoji
      "a\xE0\xA4\x95\xE0\xA5\x8D\xE0\xA4\xB7",  // Devanagari conjunct क्ष
      "a\xE0\xA4\x95\xE0\xA4\xBF",              // Devanagari vowel sign कि
  };
  uint32_t vgen = 1u, qgen = 1u;
  for (const std::string_view text : samples) {
    app.events.clear();
    (void)app.w.set_str(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, text);
    app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, ++vgen);
    app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_RECT_QUERY_START, 1u);
    app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_RECT_QUERY_END, 1u);
    app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_RECT_QUERY_GEN, ++qgen);
    sync(window);
    const auto mid_rect = last_rect(qgen);
    NV_CHECK(mid_rect.has_value() && !mid_rect->is_range);

    app.events.clear();
    const auto end_u8 = static_cast<uint32_t>(text.size());
    app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_RECT_QUERY_START, end_u8);
    app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_RECT_QUERY_END, end_u8);
    app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_RECT_QUERY_GEN, ++qgen);
    sync(window);
    const auto end_rect = last_rect(qgen);
    NV_CHECK(end_rect.has_value() && !end_rect->is_range);
    NV_CHECK(end_rect->x > mid_rect->x);

    HWND edit = nv::text_input_windows::control_for_node(window.host().visual_tree(), kLine);
    NV_CHECK(edit != nullptr);
    ::SetFocus(edit);
    NV_CHECK(::GetFocus() == edit);
    const int len16 = ::GetWindowTextLengthW(edit);
    ::SendMessageW(edit, EM_SETSEL, static_cast<WPARAM>(len16), static_cast<LPARAM>(len16));
    pump_win_messages();
    POINT caret_pt{};
    NV_CHECK(::GetCaretPos(&caret_pt) != FALSE);
    HWND parent = ::GetParent(edit);
    NV_CHECK(parent != nullptr);
    ::MapWindowPoints(edit, parent, &caret_pt, 1);
    const float scale = static_cast<float>(::GetDpiForWindow(edit)) / 96.0f;
    const float focused_x = static_cast<float>(caret_pt.x) / std::max(0.25f, scale);
    NV_CHECK(std::abs(end_rect->x - focused_x) <= 2.0f);
    ::SetFocus(nullptr);
  }
  window.close();
  pump_win_messages();
}
#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_win_text_input_selection() {
#if NV_MOD_TEXT_INPUT
  test_edit_and_richedit_selection_round_trips();
  test_rejected_edit_selection_gen_and_control_recreation();
  test_selection_rect_end_of_text_clusters();
#endif
}
