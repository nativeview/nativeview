// Portable Slice 4 parity tests for `NvWinHost`: keyboard dispatch (`KeyDown`/`KeyUp`), Tab /
// Shift+Tab focus traversal with positive `tab_index` + modal scoping, Enter / Space activation
// respecting `disabled` / `TextInput`, IME composition events, `set_on_scene_sync`, and ABI v6
// Frame-0 file + bytes cold boot.
#include "helpers.hpp"

#include <nv/text_input/offsets.hpp>

#include <nv/host/demo_counter_app.hpp>
#include <nv/host/drag_events.hpp>
#include <nv/host/environment.hpp>

#include <cmath>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <limits>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
using nv::host::demo::CounterApp;
namespace h = nv::host;

void test_keyboard_focus_tab_modal_and_activation() {
  constexpr uint32_t kBtnA = 2u;
  constexpr uint32_t kBtnB = 3u;
  constexpr uint32_t kDisabled = 4u;
  constexpr uint32_t kHidden = 5u;
  constexpr uint32_t kSkipTab = 6u;
  constexpr uint32_t kLink = 7u;
  constexpr uint32_t kInput = 8u;
  constexpr uint32_t kModal = 9u;
  constexpr uint32_t kModalBtn = 10u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);

  const auto make_btn = [&](uint32_t id, int16_t tab_index, bool disabled) {
    w.create(id);
    sized(w, id, 100.0f, 32.0f);
    w.set_events(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
                 NV_INTERACTION_EVENT_SET_PRESS | NV_INTERACTION_EVENT_SET_FOCUS | NV_INTERACTION_EVENT_SET_BLUR |
                     NV_INTERACTION_EVENT_SET_KEY_DOWN | NV_INTERACTION_EVENT_SET_KEY_UP);
    w.set_bool(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_TAB_INDEX,
          static_cast<uint32_t>(static_cast<uint16_t>(tab_index)));
    if (disabled) w.set_bool(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  };

  make_btn(kBtnA, 0, false);
  make_btn(kBtnB, 1, false);  // positive tab_index: visited before kBtnA
  make_btn(kDisabled, 0, true);
  make_btn(kHidden, 0, false);
  w.set(kHidden, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
  make_btn(kSkipTab, -1, false);

  w.create(kLink);
  sized(w, kLink, 100.0f, 24.0f);
  w.set(kLink, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LINK);
  w.set_bool(kLink, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_events(kLink, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD, NV_INTERACTION_EVENT_SET_PRESS);

  w.create(kInput);
  sized(w, kInput, 140.0f, 30.0f);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  w.set_events(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START |
                   NV_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hi");

  const uint32_t root_kids[] = {kBtnA, kBtnB, kDisabled, kHidden, kSkipTab, kLink, kInput};
  w.set_children(1u, root_kids);

  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  size_t scene_syncs = 0u;
  host.set_on_scene_sync([&scene_syncs](const h::RuntimeSceneGuard& g) {
    if (g.raw().rows != nullptr) ++scene_syncs;
  });
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(scene_syncs >= 1u);

  // Tab order: kBtnB (tab_index=1) -> kBtnA (0) -> kLink (0) -> kInput (0) -> wrap to kBtnB.
  // kDisabled, kHidden, and kSkipTab (-1) must all be skipped.
  NV_CHECK(host.handle_key(true, "Tab", "Tab", 0u, 9u).focused_node == kBtnB);
  NV_CHECK(host.focused_node() == kBtnB);
  NV_CHECK(host.handle_key(true, "Tab", "Tab", 0u, 9u).focused_node == kBtnA);
  NV_CHECK(host.handle_key(true, "Tab", "Tab", 0u, 9u).focused_node == kLink);
  NV_CHECK(host.handle_key(true, "Tab", "Tab", 0u, 9u).focused_node == kInput);
  NV_CHECK(host.handle_key(true, "Tab", "Tab", 0u, 9u).focused_node == kBtnB);
  // Shift+Tab wraps backwards.
  NV_CHECK(host.handle_key(true, "Tab", "Tab", NV_EVENT_FLAG_MOD_SHIFT, 9u).focused_node == kInput);
  NV_CHECK(host.handle_key(true, "Tab", "Tab", NV_EVENT_FLAG_MOD_SHIFT, 9u).focused_node == kLink);

  // Enter on focused pressable link dispatches Press.
  const KeyResult link_act = host.handle_key(true, "Enter", "Enter", 0u, 13u);
  NV_CHECK(link_act.handled && link_act.dispatched);

  // `dispatch_focus(kInput, true)` while `kBtnA` is focused must emit Blur to `kBtnA` first.
  NV_CHECK(host.set_focused_node(kBtnA) || host.focused_node() == kBtnA);
  app.events.clear();
  (void)host.dispatch_focus(kInput, true);
  NV_CHECK(host.focused_node() == kInput);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_BLUR, kBtnA) == 1u);

  NV_CHECK(host.set_focused_node(kBtnA) || host.focused_node() == kBtnA);
  app.events.clear();
  const KeyResult btn_act = host.handle_key(true, " ", "Space", NV_EVENT_FLAG_MOD_SHIFT, 32u);
  NV_CHECK(btn_act.handled && btn_act.dispatched);
  const auto* kd = app.last(NV_INTERACTION_EVENT_KEY_DOWN);
  const auto* pr = app.last(NV_INTERACTION_EVENT_PRESS);
  NV_CHECK(kd != nullptr && kd->ev.node == kBtnA && kd->key() == " " && kd->code() == "Space" &&
            (kd->ev.flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u);
  NV_CHECK(pr != nullptr && pr->ev.node == kBtnA);

  // KeyUp delivers to focused listener; disabled node refuses focus and key events.
  (void)host.handle_key(false, "a", "KeyA", NV_EVENT_FLAG_MOD_CTRL, 'A');
  const auto* ku = app.last(NV_INTERACTION_EVENT_KEY_UP);
  NV_CHECK(ku != nullptr && ku->ev.node == kBtnA && ku->key() == "a" && ku->code() == "KeyA" &&
            (ku->ev.flags & NV_EVENT_FLAG_MOD_CTRL) != 0u);
  NV_CHECK(!host.set_focused_node(kDisabled));

  // TextInput IME composition sequence.
  app.events.clear();
  (void)host.dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, kInput, NV_TEXT_INPUT_EVENT_COMPOSITION_START, "");
  (void)host.dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, kInput, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "にほ");
  (void)host.dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, kInput, NV_TEXT_INPUT_EVENT_COMPOSITION_END, "日本");
  const auto* cs = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START);
  const auto* cu = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE);
  const auto* ce = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END);
  NV_CHECK(cs != nullptr && cs->ev.node == kInput);
  NV_CHECK(cu != nullptr && cu->ev.node == kInput && cu->text == "にほ");
  NV_CHECK(ce != nullptr && ce->ev.node == kInput && ce->text == "日本");

  // Modal dialog traps Tab traversal inside the modal subtree (including an empty modal).
  w.create(kModal);
  sized(w, kModal, 240.0f, 160.0f);
  // An open modal overlay: the runtime publishes it as the `topmost_modal` fact (the only modal scope).
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL);
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN);
  const uint32_t with_empty_modal[] = {kBtnA, kBtnB, kLink, kInput, kModal};
  w.set_children(1u, with_empty_modal);
  flush(host);
  // Tab is consumed and never reaches a background control while the empty modal is open.
  const uint32_t modal_focus = host.focused_node();
  const KeyResult empty_tab = host.handle_key(true, "Tab", "Tab", 0u, 9u);
  NV_CHECK(empty_tab.handled && host.focused_node() == modal_focus);
  NV_CHECK(modal_focus != kBtnA && modal_focus != kBtnB && modal_focus != kLink && modal_focus != kInput);

  make_btn(kModalBtn, 0, false);
  const uint32_t modal_kids[] = {kModalBtn};
  w.set_children(kModal, modal_kids);
  flush(host);
  NV_CHECK(host.visual_tree().find(kModal) != nullptr && host.visual_tree().find(kModal)->is_top_layer);
  NV_CHECK(host.step_tab_focus(false) == kModalBtn);
  NV_CHECK(host.step_tab_focus(false) == kModalBtn);
  NV_CHECK(host.step_tab_focus(true) == kModalBtn);
}

void test_scroll_into_view_and_key_destroy_safety() {
  constexpr uint32_t kScroll = 2u;
  constexpr uint32_t kTop = 3u;
  constexpr uint32_t kBottom = 4u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  sized(w, kScroll, 200.0f, 100.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL);
  w.create(kTop);
  sized(w, kTop, 180.0f, 220.0f);
  w.create(kBottom);
  sized(w, kBottom, 180.0f, 40.0f);
  const uint32_t skids[] = {kTop, kBottom};
  w.set_children(kScroll, skids);
  const uint32_t rkids[] = {kScroll};
  w.set_children(1u, rkids);

  auto host_owner = make_host();
  NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host_owner->scroll_into_view(kBottom));
  NV_CHECK(host_owner->visual_tree().find(kScroll)->scroll_y > 100.0f);
  NV_CHECK(host_owner->scroll_into_view(kTop));
  NV_CHECK(host_owner->visual_tree().find(kScroll)->scroll_y < 1.0f);

  // Destroying `NvWinHost` synchronously inside a key-driven change callback must not UAF.
  w.set_bool(kBottom, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_events(kBottom, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_KEY_DOWN | NV_INTERACTION_EVENT_SET_PRESS);
  flush(*host_owner);
  (void)host_owner->set_focused_node(kBottom);
  NV_CHECK(host_owner->focused_node() == kBottom);
  bool destroyed = false;
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.table == NV_TABLE_INTERACTION_KEY && e.ev.event == NV_INTERACTION_EVENT_KEY_DOWN) {
      a.w.set(kBottom, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(10, 20, 30));
    }
  };
  host_owner->set_on_change([&]() {
    if (host_owner != nullptr) {
      destroyed = true;
      host_owner.reset();
    }
  });
  (void)host_owner->handle_key(true, "Enter", "Enter", 0u, 13u);
  NV_CHECK(destroyed && host_owner == nullptr);
}

void test_frame0_file_and_bytes_boot() {
  const ScratchDir scratch("nv_win_frame0_test");
  const std::filesystem::path f0_path = scratch.path() / "frame0.nv02";

  {
    const auto writer_host = make_host();
    NV_CHECK(writer_host->attach_interface(&CounterApp::get_interface));
    NV_CHECK(writer_host->simulate_press(CounterApp::kIncrement));
    NV_CHECK(node(*writer_host, CounterApp::kCount).text == "Count: 1");
    NV_CHECK(writer_host->save_frame0_file(f0_path.string(), 42u, 99u));
  }

  // Read envelope bytes before any mismatch-quarantine test deletes the file on disk.
  std::ifstream in(f0_path, std::ios::binary);
  const std::vector<uint8_t> bytes((std::istreambuf_iterator<char>(in)), std::istreambuf_iterator<char>());
  NV_CHECK(!bytes.empty());

  // Cold boot from file onto a fresh host with zero app attached.
  {
    const auto cold_host = make_host();
    NV_CHECK(cold_host->boot_frame0_file(f0_path.string(), 42u, 99u));
    NV_CHECK(cold_host->view_count() == 5u);
    NV_CHECK(node(*cold_host, CounterApp::kCount).text == "Count: 1");
  }

  // Cold boot from in-memory bytes + corrupt / build_id-mismatch refusal.
  {
    const auto mem_host = make_host();
    const uint8_t garbage[] = {0x4E, 0x56, 0x00, 0xFF};
    NV_CHECK(!mem_host->boot_frame0_bytes(garbage, 42u, 99u));
    NV_CHECK(!mem_host->boot_frame0_bytes(bytes, 41u, 99u));
    NV_CHECK(mem_host->boot_frame0_bytes(bytes, 42u, 99u));
    NV_CHECK(mem_host->view_count() == 5u);
    NV_CHECK(node(*mem_host, CounterApp::kCount).text == "Count: 1");
  }

  // File boot with build_id mismatch refuses and quarantines the stale file.
  {
    const auto mismatch_host = make_host();
    NV_CHECK(!mismatch_host->boot_frame0_file(f0_path.string(), 41u, 99u));
  }
}

void test_multiline_crlf_utf16_offsets_and_numeric_formatting() {
  using namespace nv::text_input;
  // Multiline LF <-> CRLF UTF-16 offset round-trip across lines 1, 2, and 3 (including a 4-byte emoji).
  const std::string text = "a\xF0\x9F\x98\x80\nbc\ndef";  // LF u16: a(0) emoji(1..2) \n(3) b(4) c(5) \n(6) d(7) e(8) f(9)
  // CRLF u16: a(0) emoji(1..2) \r(3) \n(4) b(5) c(6) \r(7) \n(8) d(9) e(10) f(11)
  NV_CHECK(utf16_offset_for_char_index(text, 0u) == 0u);
  NV_CHECK(utf16_offset_for_char_index(text, 2u) == 3u);  // after `a😀`, before line-1 `\n`
  NV_CHECK(utf16_offset_for_char_index(text, 3u) == 4u);  // line 2 start (`b`)
  NV_CHECK(utf16_offset_for_char_index(text, 6u) == 7u);  // line 3 start (`d`)
  NV_CHECK(utf16_offset_for_char_index(text, 9u) == 10u); // end of line 3

  NV_CHECK(crlf_utf16_offset_from_lf(text, 0u) == 0u);
  NV_CHECK(crlf_utf16_offset_from_lf(text, 3u) == 3u);   // end of line 1 (before `\r\n`)
  NV_CHECK(crlf_utf16_offset_from_lf(text, 4u) == 5u);   // start of line 2 (`b`)
  NV_CHECK(crlf_utf16_offset_from_lf(text, 6u) == 7u);   // end of line 2 (before 2nd `\r\n`)
  NV_CHECK(crlf_utf16_offset_from_lf(text, 7u) == 9u);   // start of line 3 (`d`)
  NV_CHECK(crlf_utf16_offset_from_lf(text, 10u) == 12u); // end of line 3

  NV_CHECK(lf_utf16_offset_from_crlf(text, 0u) == 0u);
  NV_CHECK(lf_utf16_offset_from_crlf(text, 3u) == 3u);   // before line-1 `\r\n`
  NV_CHECK(lf_utf16_offset_from_crlf(text, 4u) == 3u);   // between `\r` and `\n` snaps before `\n`
  NV_CHECK(lf_utf16_offset_from_crlf(text, 5u) == 4u);   // line 2 `b`
  NV_CHECK(lf_utf16_offset_from_crlf(text, 7u) == 6u);   // before line-2 `\r\n`
  NV_CHECK(lf_utf16_offset_from_crlf(text, 8u) == 6u);   // between 2nd `\r` and `\n` snaps before `\n`
  NV_CHECK(lf_utf16_offset_from_crlf(text, 9u) == 7u);   // line 3 `d`
  NV_CHECK(lf_utf16_offset_from_crlf(text, 12u) == 10u); // end of line 3
  NV_CHECK(lf_utf16_offset_from_crlf(text, 99u) == 10u); // clamped past end

  NV_CHECK(format_numeric_value(42.5) == "42.5");
  NV_CHECK(format_numeric_value(std::numeric_limits<double>::quiet_NaN()).empty());
  NV_CHECK(format_numeric_value(std::numeric_limits<double>::infinity()).empty());
  NV_CHECK(sanitize_single_line("a\r\nb\nc") == "abc");
}

void test_external_drag_and_drop() {
  constexpr uint32_t kDrop = 2u, kDisabledDrop = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kDrop);
  sized(w, kDrop, 200.0f, 100.0f);
  w.set(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_ACCEPT, NV_DRAG_ACCEPT_MASK_FILES);
  w.set(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_DROP_EFFECT, NV_DROP_EFFECT_COPY);
  w.set_events(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_EVENTS_WORD,
               NV_DRAG_DROP_EVENT_SET_DRAG_ENTER | NV_DRAG_DROP_EVENT_SET_DRAG_OVER |
                   NV_DRAG_DROP_EVENT_SET_DRAG_LEAVE | NV_DRAG_DROP_EVENT_SET_DROP);
  w.create(kDisabledDrop);
  sized(w, kDisabledDrop, 200.0f, 80.0f);
  w.set_bool(kDisabledDrop, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  w.set(kDisabledDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_ACCEPT, NV_DRAG_ACCEPT_MASK_FILES);
  const uint32_t kids[] = {kDrop, kDisabledDrop};
  w.set_children(1u, kids);

  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const auto [dx, dy] = center(host, kDrop);
  const auto [bx, by] = center(host, kDisabledDrop);
  uint8_t eff = NV_DROP_EFFECT_NONE;
  NV_CHECK(host.drop_target(dx, dy, true, false, true, &eff) == kDrop && eff == NV_DROP_EFFECT_COPY);
  NV_CHECK(host.drop_target(dx, dy, false, true, false, &eff) == 0u && eff == NV_DROP_EFFECT_NONE);
  NV_CHECK(host.drop_target(bx, by, true, false, true, &eff) == 0u);

  const ScratchDir scratch("nv_win_dnd");
  const std::string f1 = (scratch.path() / "a.txt").string();
  const std::string f2 = (scratch.path() / "b.json").string();
  {
    std::ofstream(f1, std::ios::binary) << "hello";
    std::ofstream(f2, std::ios::binary) << "{}";
  }
  const std::vector<std::string> files{f1, f2};

  // Enter outside, move inside -> DragEnter; move inside again -> DragOver (0 bytes); leave -> DragLeave (0 bytes).
  NV_CHECK(host.external_drag_enter(500.0f, 350.0f, files) == NV_DROP_EFFECT_NONE);
  NV_CHECK(host.active_drop_node() == 0u);
  NV_CHECK(host.external_drag_over(dx, dy) == NV_DROP_EFFECT_COPY);
  NV_CHECK(host.active_drop_node() == kDrop);
  NV_CHECK(host.external_drag_over(dx + 5.0f, dy + 5.0f) == NV_DROP_EFFECT_COPY);
  host.external_drag_leave();
  NV_CHECK(host.active_drop_node() == 0u);

  // Re-enter and drop 2 real temp files (returns exact matched drop effect).
  NV_CHECK(host.external_drag_enter(dx, dy, files) == NV_DROP_EFFECT_COPY);
  NV_CHECK(host.external_drop(dx, dy, files) == NV_DROP_EFFECT_COPY);
  NV_CHECK(host.active_drop_node() == 0u);

  // Re-entering while an active drop node is set emits DRAG_LEAVE before the new DRAG_ENTER;
  // dropping outside emits DRAG_LEAVE and returns NV_DROP_EFFECT_NONE.
  NV_CHECK(host.external_drag_enter(dx, dy, files) == NV_DROP_EFFECT_COPY);
  NV_CHECK(host.external_drag_enter(dx, dy, files) == NV_DROP_EFFECT_COPY);
  NV_CHECK(host.external_drop(500.0f, 350.0f, files) == NV_DROP_EFFECT_NONE);
  NV_CHECK(host.active_drop_node() == 0u);

  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_ENTER, kDrop) == 4u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_OVER, kDrop) == 1u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_LEAVE, kDrop) == 3u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DROP, kDrop) == 1u);
  NV_CHECK(app.last(NV_DRAG_DROP_EVENT_DRAG_OVER)->bytes.empty());
  NV_CHECK(app.last(NV_DRAG_DROP_EVENT_DRAG_LEAVE)->bytes.empty());

  const auto payload = h::decode_drag_payload(app.last(NV_DRAG_DROP_EVENT_DROP)->bytes);
  NV_CHECK(payload.has_value() && payload->files.size() == 2u);
  NV_CHECK(payload->files[0].name == "a.txt" && payload->files[0].size_bytes == 5u &&
            payload->files[0].mime == "text/plain");
  NV_CHECK(payload->files[1].name == "b.json" && payload->files[1].size_bytes == 2u &&
            payload->files[1].mime == "application/json");

  // Re-entrant DRAG_LEAVE disabling a second drop zone prevents stale DRAG_ENTER onto it.
  constexpr uint32_t kDropMove = 4u;
  w.create(kDropMove);
  sized(w, kDropMove, 200.0f, 80.0f);
  w.set(kDropMove, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_ACCEPT, NV_DRAG_ACCEPT_MASK_FILES);
  w.set(kDropMove, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_DROP_EFFECT, NV_DROP_EFFECT_MOVE);
  w.set_events(kDropMove, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_EVENTS_WORD,
               NV_DRAG_DROP_EVENT_SET_DRAG_ENTER | NV_DRAG_DROP_EVENT_SET_DROP);
  const uint32_t kids2[] = {kDrop, kDisabledDrop, kDropMove};
  w.set_children(1u, kids2);
  flush(host);
  const auto [mx, my] = center(host, kDropMove);
  NV_CHECK(host.external_drop(mx, my, files) == NV_DROP_EFFECT_MOVE);
  NV_CHECK(host.external_drag_enter(dx, dy, files) == NV_DROP_EFFECT_COPY);
  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (h::is_drag_drop_event(e.ev, NV_DRAG_DROP_EVENT_DRAG_LEAVE) && e.ev.node == kDrop) {
      a.w.set_bool(kDropMove, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
    }
  };
  NV_CHECK(host.external_drag_over(mx, my) == NV_DROP_EFFECT_NONE);
  NV_CHECK(host.active_drop_node() == 0u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_ENTER, kDropMove) == 0u);
  app.on_event = {};
}

void test_display_corners_push_and_dedup() {
  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  struct Capture {
    int count = 0;
    uint32_t last_ev = 0u;
    std::vector<uint8_t> last_payload;
  } cap;
  // Whoever starts to listen first hears the last state of other services, such as the colors of the system.
  auto on_event = [](void* ctx, NvHostServiceId svc, uint32_t ev, uint32_t, NvOwnedBuf payload) {
    if (svc == NV_SERVICE_WINDOW) {
      auto* c = static_cast<Capture*>(ctx);
      ++c->count;
      c->last_ev = ev;
      c->last_payload.assign(payload.ptr, payload.ptr + payload.len);
    }
    if (payload.release != nullptr) payload.release(payload.release_ctx);
  };
  NV_CHECK(host.session().runtime().set_host_event_callback(on_event, &cap) == NV_RUNTIME_OK);

  // Initial zero matches the default latch: deduplicated.
  NV_CHECK(!host.set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  NV_CHECK(cap.count == 0);

  // Non-zero push delivers canonical 20-byte LE payload on NV_SERVICE_WINDOW.
  NV_CHECK(host.set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 8.0f, 8.0f, 0u}));
  NV_CHECK(cap.count == 1 && cap.last_ev == NV_EVENT_WINDOW_DISPLAY_CORNERS &&
           cap.last_payload.size() == NV_WINDOW_DISPLAY_CORNERS_BYTES);
  float tl = 0.0f, tr = 0.0f, br = 0.0f, bl = 0.0f;
  uint32_t cont = 99u;
  std::memcpy(&tl, cap.last_payload.data() + 0u, 4u);
  std::memcpy(&tr, cap.last_payload.data() + 4u, 4u);
  std::memcpy(&br, cap.last_payload.data() + 8u, 4u);
  std::memcpy(&bl, cap.last_payload.data() + 12u, 4u);
  std::memcpy(&cont, cap.last_payload.data() + 16u, 4u);
  NV_CHECK(tl == 0.0f && tr == 0.0f && br == 8.0f && bl == 8.0f && cont == 0u);

  // Identical (including negative/NaN sanitized to 0) is deduplicated.
  NV_CHECK(!host.set_display_corners(NvDisplayCornerRadii{-0.0f, -2.0f, 8.0f, 8.0f, 0u}));
  NV_CHECK(cap.count == 1);

  // Transition back to maximized/square zeros emits once, then deduplicates.
  NV_CHECK(host.set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  NV_CHECK(cap.count == 2);
  NV_CHECK(!host.set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  NV_CHECK(cap.count == 2);

  NV_CHECK(host.session().runtime().clear_host_event_callback() == NV_RUNTIME_OK);
}

void test_win32_corner_radius_policy() {
  // DWMWCP_DEFAULT(0): rounded only when WS_CAPTION | WS_THICKFRAME is set (WS_POPUP flyout -> 0).
  NV_CHECK(h::resolve_win32_corner_radius(0u, true, true, false, false) == 8.0f);
  NV_CHECK(h::resolve_win32_corner_radius(0u, true, false, false, false) == 0.0f);
  // Explicit DWM preferences: DONOTROUND(1) -> 0, ROUND(2) -> 8, ROUNDSMALL(3) -> 4, unknown -> 0.
  NV_CHECK(h::resolve_win32_corner_radius(1u, true, true, false, false) == 0.0f);
  NV_CHECK(h::resolve_win32_corner_radius(1u, true, false, false, false) == 0.0f);
  NV_CHECK(h::resolve_win32_corner_radius(2u, true, true, false, false) == 8.0f);
  NV_CHECK(h::resolve_win32_corner_radius(2u, true, false, false, false) == 8.0f);
  NV_CHECK(h::resolve_win32_corner_radius(3u, true, true, false, false) == 4.0f);
  NV_CHECK(h::resolve_win32_corner_radius(3u, true, false, false, false) == 4.0f);
  NV_CHECK(h::resolve_win32_corner_radius(4u, true, true, false, false) == 0.0f);
  // Maximized, fullscreen, and Windows 10 (dwm_ok=false) always return 0.0f.
  NV_CHECK(h::resolve_win32_corner_radius(2u, true, true, true, false) == 0.0f);
  NV_CHECK(h::resolve_win32_corner_radius(3u, true, true, false, true) == 0.0f);
  NV_CHECK(h::resolve_win32_corner_radius(0u, false, true, false, false) == 0.0f);
  NV_CHECK(h::resolve_win32_corner_radius(2u, false, true, false, false) == 0.0f);
}

void test_keyboard_reveal_destroy_safety() {
  constexpr uint32_t kScroll = 2u;
  constexpr uint32_t kTop = 3u;
  constexpr uint32_t kBottom = 4u;
  constexpr uint32_t kTail = 5u;

  auto run_case = [](bool with_scroll_listener, bool destroy_in_callback) {
    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.create(1u);
    w.create(kScroll);
    sized(w, kScroll, 200.0f, 400.0f);
    w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_BOTH);
    if (with_scroll_listener) {
      w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL);
    }
    w.create(kTop);
    sized(w, kTop, 320.0f, 260.0f);
    w.create(kBottom);
    sized(w, kBottom, 320.0f, 40.0f);
    w.set_bool(kBottom, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
    w.create(kTail);
    sized(w, kTail, 320.0f, 300.0f);
    const uint32_t skids[] = {kTop, kBottom, kTail};
    w.set_children(kScroll, skids);
    const uint32_t rkids[] = {kScroll};
    w.set_children(1u, rkids);

    WinHostConfig cfg{};
    cfg.width = 400.0f;
    cfg.height = 400.0f;
    auto host_owner = make_host(cfg);
    NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
    NV_CHECK(host_owner->dispatch_scroll(kScroll, 24.0f, 0.0f));
    NV_CHECK(host_owner->set_focused_node(kBottom));
    NV_CHECK(host_owner->focused_node() == kBottom);

    bool destroyed = false;
    if (destroy_in_callback) {
      host_owner->set_on_change([&]() {
        if (host_owner != nullptr) {
          destroyed = true;
          host_owner.reset();
        }
      });
    }

    NV_CHECK(host_owner->push_keyboard_insets(200.0f, 150u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
    if (destroy_in_callback) {
      NV_CHECK(destroyed && host_owner == nullptr);
    } else {
      const auto* sc = host_owner->visual_tree().find(kScroll);
      NV_CHECK(sc != nullptr && sc->scroll_y >= 100.0f);
      NV_CHECK(std::fabs(sc->scroll_x - 24.0f) < 0.5f);
    }
  };

  // Normal keyboard reveal preserves horizontal scroll and clears focused field above the IME.
  run_case(true, false);
  // Synchronous host destruction inside `scrolled` -> `notify_if_changed` must not UAF on either
  // the scroll-listener (`dispatch`) or no-listener (`pump`) branch, nor in `push_keyboard_insets`.
  run_case(true, true);
  run_case(false, true);

  // Synchronous host destruction inside the host-event observer during `push_keyboard_insets`
  // must keep `HostSession` valid until `push_host_event` returns and never touch `this` after.
  {
    auto host_owner = make_host();
    bool destroyed = false;
    struct DestroyCtx {
      std::unique_ptr<NvWinHost>* owner;
      bool* destroyed;
    } ctx{&host_owner, &destroyed};
    auto on_event = [](void* raw, NvHostServiceId svc, uint32_t ev, uint32_t, NvOwnedBuf payload) {
      auto* c = static_cast<DestroyCtx*>(raw);
      if (payload.release != nullptr) payload.release(payload.release_ctx);
      if (svc == NV_SERVICE_WINDOW && ev == NV_EVENT_WINDOW_KEYBOARD_INSETS && *c->owner != nullptr) {
        *c->destroyed = true;
        c->owner->reset();
      }
    };
    NV_CHECK(host_owner->session().runtime().set_host_event_callback(on_event, &ctx) == NV_RUNTIME_OK);
    NV_CHECK(host_owner->push_keyboard_insets(200.0f, 150u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
    NV_CHECK(destroyed && host_owner == nullptr);
  }

  // Synchronous host destruction inside `set_on_post_sync` during a keyboard push with no focused
  // node must not UAF after `sync_views()` returns inside `NvWinHost::pump()`.
  {
    ScriptedApp app;
    app.w.create(1u);
    auto host_owner = make_host();
    NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
    NV_CHECK(host_owner->focused_node() == 0u);
    bool destroyed = false;
    host_owner->set_on_post_sync([&]() {
      if (host_owner != nullptr) {
        destroyed = true;
        host_owner.reset();
      }
    });
    NV_CHECK(host_owner->push_keyboard_insets(200.0f, 150u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
    NV_CHECK(destroyed && host_owner == nullptr);
  }

  // Synchronous host destruction inside `set_on_scene_sync` during a keyboard push must keep
  // `HostSession` alive until `RuntimeSceneGuard` releases and never touch `this` after.
  {
    ScriptedApp app;
    app.w.create(1u);
    auto host_owner = make_host();
    NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
    NV_CHECK(host_owner->focused_node() == 0u);
    bool destroyed = false;
    host_owner->set_on_scene_sync([&](const nv::host::RuntimeSceneGuard&) {
      if (host_owner != nullptr) {
        destroyed = true;
        host_owner.reset();
      }
    });
    NV_CHECK(host_owner->push_keyboard_insets(200.0f, 150u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
    NV_CHECK(destroyed && host_owner == nullptr);
  }

  // Synchronous host destruction inside `on_change_` while `drain_pending_scrolls()` applies a
  // scroll enqueued during `on_scene_sync_` must return cleanly without touching dead members.
  {
    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.create(1u);
    w.create(kScroll);
    sized(w, kScroll, 200.0f, 200.0f);
    w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
    w.create(kTop);
    sized(w, kTop, 180.0f, 600.0f);
    const uint32_t skids[] = {kTop};
    w.set_children(kScroll, skids);
    const uint32_t rkids[] = {kScroll};
    w.set_children(1u, rkids);

    auto host_owner = make_host();
    NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
    NV_CHECK(host_owner->focused_node() == 0u);
    bool enqueued = false;
    bool destroyed = false;
    host_owner->set_on_scene_sync([&](const nv::host::RuntimeSceneGuard&) {
      if (!enqueued && host_owner != nullptr) {
        enqueued = true;
        NV_CHECK(host_owner->dispatch_scroll(kScroll, 0.0f, 40.0f));
      }
    });
    host_owner->set_on_change([&]() {
      if (enqueued && host_owner != nullptr) {
        destroyed = true;
        host_owner.reset();
      }
    });
    NV_CHECK(host_owner->push_keyboard_insets(200.0f, 150u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
    NV_CHECK(enqueued && destroyed && host_owner == nullptr);
  }
}

}  // namespace

void nv_test_win_keyboard_ime_and_frame0() {
  test_keyboard_focus_tab_modal_and_activation();
  test_scroll_into_view_and_key_destroy_safety();
  test_multiline_crlf_utf16_offsets_and_numeric_formatting();
  test_frame0_file_and_bytes_boot();
  test_external_drag_and_drop();
  test_display_corners_push_and_dedup();
  test_win32_corner_radius_policy();
  test_keyboard_reveal_destroy_safety();
}
