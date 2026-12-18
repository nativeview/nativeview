// GTK4 `nv.text_input` selection tests on real `GtkEntry` / `GtkTextView` widgets: controlled
// `selection_gen`, directional `SelectionChange` in UTF-8 bytes, exact post-edit carets on
// `Change` for typed / inserted / deleted text, one `SelectionChange` per caret move, edit
// verdicts that reject an edit while moving the caret, programmatic writes, and IME
// composition deferring / replaying `selection_gen`.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_TEXT_INPUT
#include <nv/text_input/gtk/component.hpp>
#endif
#include <nv/text_input/state.hpp>

#include <string>
#include <utility>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
namespace ti = nv::text_input;

#if NV_MOD_TEXT_INPUT

std::pair<int, int> entry_bound_cursor(GtkEntry* e) {
  int bound = -1, cursor = -1;
  g_object_get(G_OBJECT(e), "selection-bound", &bound, "cursor-position", &cursor, nullptr);
  return {bound, cursor};
}

std::pair<int, int> view_bound_insert(GtkTextBuffer* buf) {
  GtkTextIter ins, bnd;
  gtk_text_buffer_get_iter_at_mark(buf, &ins, gtk_text_buffer_get_insert(buf));
  gtk_text_buffer_get_iter_at_mark(buf, &bnd, gtk_text_buffer_get_selection_bound(buf));
  return {gtk_text_iter_get_offset(&bnd), gtk_text_iter_get_offset(&ins)};
}

bool payload_is(const h::testing::RecordedEvent* e, uint32_t anchor, uint32_t focus) {
  return e != nullptr && e->ev.payload[0] == anchor && e->ev.payload[1] == focus &&
         e->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT;
}

void add_input(ScriptedApp& app, uint32_t id, std::string_view value, bool multiline) {
  app.w.create(id);
  if (multiline) app.w.set_bool(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)app.w.set_str(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, value);
  app.w.set_events(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
                   NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE |
                       NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
}

void publish_selection(ScriptedApp& app, uint32_t id, uint32_t anchor, uint32_t focus, uint32_t gen) {
  app.w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, anchor);
  app.w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, focus);
  app.w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, gen);
}

void echo_changes(ScriptedApp& app) {
  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };
}

size_t changes(const ScriptedApp& app, uint32_t id) {
  return app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, id);
}
size_t selection_changes(const ScriptedApp& app, uint32_t id) {
  return app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, id);
}

void pump_idle() {
  while (g_main_context_iteration(nullptr, FALSE)) {
  }
}

void test_controlled_selection_entry_and_text_view() {
  constexpr uint32_t kEntry = 2u, kNotes = 3u, kQuiet = 4u;
  // "Hi 🚀 code": "Hi " = [0,3) chars 0..3, "🚀" = [3,7) char 3..4, " " = [7,8) char 4..5, "code" = [8,12) chars 5..9.
  const std::string kSingle = "Hi \xF0\x9F\x9A\x80 code";
  // "Bold 🚀\n漢 code": "Bold "=[0,5) chars 0..5, "🚀"=[5,9) char 5..6, "\n"=[9,10) char 6..7,
  // "漢"=[10,13) char 7..8, " "=[13,14) char 8..9, "code"=[14,18) chars 9..13.
  const std::string kMulti = "Bold \xF0\x9F\x9A\x80\n\xE6\xBC\xA2 code";

  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);

  w.create(kEntry);
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kSingle);
  w.set_events(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE);

  w.create(kNotes);
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kMulti);
  w.set_events(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE);

  w.create(kQuiet);
  (void)w.set_str(kQuiet, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "silent");
  w.set_events(kQuiet, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD, NV_TEXT_INPUT_EVENT_SET_CHANGE);

  const uint32_t kids[] = {kEntry, kNotes, kQuiet};
  w.set_children(1u, kids);

  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkEntry* entry = GTK_ENTRY(host.widget_for_node_id(kEntry));
  GtkTextView* view = GTK_TEXT_VIEW(host.widget_for_node_id(kNotes));
  GtkEntry* quiet = GTK_ENTRY(host.widget_for_node_id(kQuiet));
  NV_CHECK(GTK_IS_ENTRY(entry) && GTK_IS_TEXT_VIEW(view) && GTK_IS_ENTRY(quiet));
  GtkTextBuffer* buf = gtk_text_view_get_buffer(view);

  const auto read_entry_pos = [](GtkEntry* e) -> std::pair<int, int> {
    int bound = -1, cursor = -1;
    g_object_get(G_OBJECT(e), "selection-bound", &bound, "cursor-position", &cursor, nullptr);
    return {bound, cursor};
  };

  // 1. Controlled `selection_gen` on `GtkEntry`: through emoji, backward & mid-emoji clamp, zero echo.
  // (GTK4 `gtk_editable_select_region` normalizes programmatic ranges to `[min, max]`.)
  app.events.clear();
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 0u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 7u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 1u);
  flush(host);
  int es0 = -1, es1 = -1;
  NV_CHECK(gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &es0, &es1));
  NV_CHECK(es0 == 0 && es1 == 4);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // Backward selection: anchor=12 (char 9), focus=3 (char 3) -> bounds [3, 9].
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 12u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 3u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 2u);
  flush(host);
  NV_CHECK(gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &es0, &es1));
  NV_CHECK(es0 == 3 && es1 == 9);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // 2. Mid-emoji byte clamp `(5, 99)` -> `(3, 12)` (chars [3, 9]), zero echo.
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 5u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 99u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 3u);
  flush(host);
  NV_CHECK(gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &es0, &es1));
  NV_CHECK(es0 == 3 && es1 == 9);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // 2b. Collapsed caret `(7, 7)` (char 4, after 🚀), zero echo.
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 7u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 7u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 4u);
  flush(host);
  auto [eb_col, ec_col] = read_entry_pos(entry);
  NV_CHECK(eb_col == 4 && ec_col == 4);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // 3. User caret/selection change on `GtkEntry` emits directional `SelectionChange` in UTF-8 bytes.
  // GTK4 `select_region(3, 5)` sets cursor=3 (byte 3), bound=5 (byte 8) -> anchor=8, focus=3.
  gtk_editable_select_region(GTK_EDITABLE(entry), 3, 5);
  const auto* sel_ev = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(sel_ev != nullptr && sel_ev->ev.node == kEntry);
  NV_CHECK(sel_ev->ev.payload[0] == 8u && sel_ev->ev.payload[1] == 3u &&
           sel_ev->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);
  // Repeating identical selection is deduplicated.
  const size_t sc_before = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry);
  gtk_editable_select_region(GTK_EDITABLE(entry), 3, 5);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == sc_before);

  // 4. Non-listening entry emits zero `SelectionChange`.
  gtk_editable_select_region(GTK_EDITABLE(quiet), 1, 4);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kQuiet) == 0u);

  // 5. User edit on `GtkEntry` (`insert_text` + `set_position`): `changed` fires before the caret
  // moves, yet `Change` carries the post-insert caret (byte 13) and the caller's caret move is
  // not re-reported as a trailing `SelectionChange`.
  gtk_editable_set_position(GTK_EDITABLE(entry), 9);
  app.events.clear();
  int pos = 9;
  gtk_editable_insert_text(GTK_EDITABLE(entry), "!", 1, &pos);
  gtk_editable_set_position(GTK_EDITABLE(entry), pos);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEntry) == 1u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);
  const auto* ch_ev = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(ch_ev != nullptr && ch_ev->ev.node == kEntry && ch_ev->text == (kSingle + "!"));
  NV_CHECK(ch_ev->ev.payload[0] == 13u && ch_ev->ev.payload[1] == 13u &&
           ch_ev->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);

  // 6. Multiline `GtkTextView`: controlled directional forward & backward selection_gen, zero echo.
  app.events.clear();
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 14u);  // backward: anchor=14 (char 9)
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 5u);     // focus=5 (char 5, before 🚀)
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 1u);
  flush(host);
  GtkTextIter ins_it, bnd_it;
  gtk_text_buffer_get_iter_at_mark(buf, &ins_it, gtk_text_buffer_get_insert(buf));
  gtk_text_buffer_get_iter_at_mark(buf, &bnd_it, gtk_text_buffer_get_selection_bound(buf));
  NV_CHECK(gtk_text_iter_get_offset(&bnd_it) == 9 && gtk_text_iter_get_offset(&ins_it) == 5);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);

  // 7. User `gtk_text_buffer_select_range` emits directional `SelectionChange` in UTF-8 bytes.
  GtkTextIter u_ins, u_bnd;
  gtk_text_buffer_get_iter_at_offset(buf, &u_bnd, 5);   // byte 5 (🚀)
  gtk_text_buffer_get_iter_at_offset(buf, &u_ins, 8);   // byte 13 (after 漢)
  gtk_text_buffer_select_range(buf, &u_ins, &u_bnd);
  const auto* m_sel = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(m_sel != nullptr && m_sel->ev.node == kNotes);
  NV_CHECK(m_sel->ev.payload[0] == 5u && m_sel->ev.payload[1] == 13u &&
           m_sel->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);

  // 7b. User edit on `GtkTextBuffer` attaches exact post-edit caret atomically on `Change`.
  GtkTextIter end_it;
  gtk_text_buffer_get_end_iter(buf, &end_it);
  gtk_text_buffer_place_cursor(buf, &end_it);
  gtk_text_buffer_insert_at_cursor(buf, "!", 1);
  const auto* m_ch = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(m_ch != nullptr && m_ch->ev.node == kNotes && m_ch->text == (kMulti + "!"));
  NV_CHECK(m_ch->ev.payload[0] == 19u && m_ch->ev.payload[1] == 19u &&
           m_ch->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);

  // 8. Atomic `value` + `value_gen` + `selection_gen` applies selection AFTER value sync.
  app.events.clear();
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "ab\xF0\x9F\x9A\x80" "cd");
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, 1u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 2u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 6u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 2u);
  flush(host);
  gtk_text_buffer_get_iter_at_mark(buf, &ins_it, gtk_text_buffer_get_insert(buf));
  gtk_text_buffer_get_iter_at_mark(buf, &bnd_it, gtk_text_buffer_get_selection_bound(buf));
  NV_CHECK(gtk_text_iter_get_offset(&bnd_it) == 2 && gtk_text_iter_get_offset(&ins_it) == 3);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);
}

/// Real typing goes through the `GtkText` IM `commit` handler (`gtk_text_enter_text`), whose
/// `notify::cursor-position` fires before `changed`; inserts, deletes, and replaced selections
/// must each produce exactly one `Change` with the true post-edit caret and no `SelectionChange`.
void test_entry_edit_carets_and_single_events() {
  constexpr uint32_t kType = 2u, kFull = 3u;
  ScriptedApp app;
  app.w.create(1u);
  add_input(app, kType, "abc", false);
  add_input(app, kFull, "abcd", false);
  app.w.set(kFull, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 4u);
  const uint32_t kids[] = {kType, kFull};
  app.w.set_children(1u, kids);
  echo_changes(app);
  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkEntry* entry = GTK_ENTRY(host.widget_for_node_id(kType));
  GtkEntry* full = GTK_ENTRY(host.widget_for_node_id(kFull));
  GtkIMContext* im = nv::text_input_gtk::im_context_for_node(host, kType);
  NV_CHECK(GTK_IS_ENTRY(entry) && GTK_IS_ENTRY(full) && im != nullptr);

  // Typed character at the end.
  gtk_editable_set_position(GTK_EDITABLE(entry), 3);
  app.events.clear();
  g_signal_emit_by_name(im, "commit", "d");
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "abcd");
  NV_CHECK(changes(app, kType) == 1u && selection_changes(app, kType) == 0u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE), 4u, 4u));
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(4, 4));

  // Typed multibyte character in the middle (UTF-8 byte offsets on the wire).
  gtk_editable_set_position(GTK_EDITABLE(entry), 1);
  app.events.clear();
  g_signal_emit_by_name(im, "commit", "\xE4\xBD\xA0");  // U+4F60, 3 bytes
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "a\xE4\xBD\xA0" "bcd");
  NV_CHECK(changes(app, kType) == 1u && selection_changes(app, kType) == 0u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE), 4u, 4u));

  // Typing over a selection (delete + insert in one change).
  gtk_editable_select_region(GTK_EDITABLE(entry), 1, 3);  // U+4F60 + 'b'
  app.events.clear();
  g_signal_emit_by_name(im, "commit", "XY");
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "aXYcd");
  NV_CHECK(changes(app, kType) == 1u && selection_changes(app, kType) == 0u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE), 3u, 3u));
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(3, 3));

  // Backspace-style delete before the caret.
  app.events.clear();
  gtk_editable_delete_text(GTK_EDITABLE(entry), 2, 3);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "aXcd");
  NV_CHECK(changes(app, kType) == 1u && selection_changes(app, kType) == 0u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE), 2u, 2u));

  // A plain caret move afterwards is reported exactly once.
  gtk_editable_set_position(GTK_EDITABLE(entry), 0);
  NV_CHECK(selection_changes(app, kType) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 0u, 0u));

  // Insert into a full `max-length` entry changes nothing: no `Change`, and selection tracking is
  // not left waiting for a `changed` that never comes.
  GtkIMContext* full_im = nv::text_input_gtk::im_context_for_node(host, kFull);
  NV_CHECK(full_im != nullptr);
  gtk_editable_set_position(GTK_EDITABLE(full), 4);
  app.events.clear();
  g_signal_emit_by_name(full_im, "commit", "e");
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(full))) == "abcd");
  NV_CHECK(changes(app, kFull) == 0u);
  gtk_editable_select_region(GTK_EDITABLE(full), 0, 1);
  NV_CHECK(selection_changes(app, kFull) == 1u);
}

/// `GtkTextBuffer` caret moves (`place_cursor`, `select_range`, `move_mark`) each report exactly
/// one `SelectionChange` with the final range (both marks move before `mark-set` is emitted).
void test_text_view_single_selection_event_per_move() {
  constexpr uint32_t kNotes = 2u;
  ScriptedApp app;
  app.w.create(1u);
  add_input(app, kNotes, "one\ntwo \xF0\x9F\x9A\x80 three", true);  // U+1F680 at chars 8, bytes 8..12
  const uint32_t kids[] = {kNotes};
  app.w.set_children(1u, kids);
  echo_changes(app);
  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(host.widget_for_node_id(kNotes)));

  GtkTextIter a, b;
  gtk_text_buffer_get_iter_at_offset(buf, &a, 2);
  gtk_text_buffer_get_iter_at_offset(buf, &b, 9);  // after the emoji: byte 12
  app.events.clear();
  gtk_text_buffer_select_range(buf, &b, &a);  // insert (focus) = 9, bound (anchor) = 2
  NV_CHECK(selection_changes(app, kNotes) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 2u, 12u));

  // Collapsing a range onto a new caret: one event with the collapsed caret, never a transient
  // `(old_anchor, new_caret)` range.
  gtk_text_buffer_get_iter_at_offset(buf, &a, 5);
  app.events.clear();
  gtk_text_buffer_place_cursor(buf, &a);
  NV_CHECK(selection_changes(app, kNotes) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 5u, 5u));

  // Backward range.
  gtk_text_buffer_get_iter_at_offset(buf, &a, 9);
  gtk_text_buffer_get_iter_at_offset(buf, &b, 0);
  app.events.clear();
  gtk_text_buffer_select_range(buf, &b, &a);
  NV_CHECK(selection_changes(app, kNotes) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 12u, 0u));

  // Shift-extend moves only the insert mark: one event.
  gtk_text_buffer_get_iter_at_offset(buf, &a, 3);
  app.events.clear();
  gtk_text_buffer_move_mark(buf, gtk_text_buffer_get_insert(buf), &a);
  NV_CHECK(selection_changes(app, kNotes) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 12u, 3u));

  // Re-placing the same caret emits nothing.
  gtk_text_buffer_get_iter_at_offset(buf, &a, 5);
  gtk_text_buffer_place_cursor(buf, &a);
  app.events.clear();
  gtk_text_buffer_place_cursor(buf, &a);
  NV_CHECK(selection_changes(app, kNotes) == 0u);
}

/// The app rejects an edit (keeps its value) and publishes `selection_gen` in the same synchronous
/// frame: the selection lands on the written-back text, not clamped to the rejected text.
void test_rejected_edit_with_selection_gen_and_programmatic_write() {
  constexpr uint32_t kEntry = 2u, kNotes = 3u;
  ScriptedApp app;
  app.w.create(1u);
  add_input(app, kEntry, "hello", false);
  add_input(app, kNotes, "hello\nworld", true);
  const uint32_t kids[] = {kEntry, kNotes};
  app.w.set_children(1u, kids);
  uint32_t gen = 0u;
  app.on_event = [&gen](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) return;
    // Rejected: `value` is left as is; the caret moves to (3, 3) / (8, 2).
    if (e.ev.node == kEntry) publish_selection(a, kEntry, 3u, 3u, ++gen);
    if (e.ev.node == kNotes) publish_selection(a, kNotes, 8u, 2u, ++gen);
  };
  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkEntry* entry = GTK_ENTRY(host.widget_for_node_id(kEntry));
  GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(host.widget_for_node_id(kNotes)));

  app.events.clear();
  gtk_editable_delete_text(GTK_EDITABLE(entry), 0, -1);  // user clears the field
  NV_CHECK(changes(app, kEntry) == 1u && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text.empty());
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "hello");
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(3, 3));
  NV_CHECK(selection_changes(app, kEntry) == 0u);
  gtk_editable_set_position(GTK_EDITABLE(entry), 3);  // echo of the applied caret: not re-reported
  NV_CHECK(selection_changes(app, kEntry) == 0u);
  gtk_editable_set_position(GTK_EDITABLE(entry), 5);
  NV_CHECK(selection_changes(app, kEntry) == 1u);

  app.events.clear();
  gtk_text_buffer_set_text(buf, "", -1);
  NV_CHECK(changes(app, kNotes) == 1u);
  GtkTextIter s0, s1;
  gtk_text_buffer_get_bounds(buf, &s0, &s1);
  gchar* raw = gtk_text_buffer_get_text(buf, &s0, &s1, FALSE);
  NV_CHECK(std::string(raw) == "hello\nworld");
  g_free(raw);
  NV_CHECK(view_bound_insert(buf) == std::make_pair(8, 2));
  NV_CHECK(selection_changes(app, kNotes) == 0u);

  // Programmatic value write with `selection_gen` unchanged: the caret the write leaves becomes
  // the echo baseline, so the user moving back to the previous offset is reported.
  gtk_editable_set_position(GTK_EDITABLE(entry), 1);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 1u, 1u));
  (void)app.w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "replaced");
  app.w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, 1u);
  flush(host);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "replaced");
  app.events.clear();
  gtk_editable_set_position(GTK_EDITABLE(entry), 1);
  NV_CHECK(selection_changes(app, kEntry) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 1u, 1u));
}

/// `selection_gen` published during IME composition is deferred: a cancelled composition replays
/// it, a committed one supersedes it (the caret stays after the committed text).
void test_ime_defers_selection_gen() {
  constexpr uint32_t kEntry = 2u;
  ScriptedApp app;
  app.w.create(1u);
  add_input(app, kEntry, "hello", false);
  const uint32_t kids[] = {kEntry};
  app.w.set_children(1u, kids);
  echo_changes(app);
  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkEntry* entry = GTK_ENTRY(host.widget_for_node_id(kEntry));
  GtkIMContext* im = nv::text_input_gtk::im_context_for_node(host, kEntry);
  NV_CHECK(im != nullptr);
  gtk_editable_set_position(GTK_EDITABLE(entry), 5);

  // Cancel: preedit starts, the app moves the caret, the preedit ends without a commit.
  g_signal_emit_by_name(im, "preedit-start");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kEntry) == 1u);
  publish_selection(app, kEntry, 1u, 1u, 1u);
  flush(host);
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(5, 5));  // not applied mid-composition
  app.events.clear();
  g_signal_emit_by_name(im, "preedit-end");
  pump_idle();
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 1u);
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(1, 1));  // replayed
  NV_CHECK(selection_changes(app, kEntry) == 0u && changes(app, kEntry) == 0u);

  // Commit: the committed text wins; the same `selection_gen` never yanks the caret back later.
  g_signal_emit_by_name(im, "preedit-start");
  publish_selection(app, kEntry, 0u, 0u, 2u);
  flush(host);
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(1, 1));
  app.events.clear();
  g_signal_emit_by_name(im, "commit", "\xE4\xBD\xA0");
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "h\xE4\xBD\xA0" "ello");
  NV_CHECK(changes(app, kEntry) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE), 4u, 4u));
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(2, 2));
  flush(host);
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(2, 2));
  pump_idle();
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(2, 2));

  // A newer generation after the commit applies normally.
  publish_selection(app, kEntry, 0u, 0u, 3u);
  flush(host);
  NV_CHECK(entry_bound_cursor(entry) == std::make_pair(0, 0));
}

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_gtk_text_input_selection() {
#if NV_MOD_TEXT_INPUT
  test_controlled_selection_entry_and_text_view();
  test_entry_edit_carets_and_single_events();
  test_text_view_single_selection_event_per_move();
  test_rejected_edit_with_selection_gen_and_programmatic_write();
  test_ime_defers_selection_gen();
#endif
}
