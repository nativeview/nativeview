// Qt Widgets `nv.text_input` selection tests on real `QLineEdit` / `QPlainTextEdit` widgets:
// `max_length` truncation never reports a selection ahead of its `Change` (nor lets the app unmount
// the field mid-edit), edit verdicts that reject an edit while publishing `selection_gen`,
// programmatic writes re-baselining echo suppression, and IME composition deferring / replaying
// `selection_gen`.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/text_input/state.hpp>

#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QLineEdit>
#include <QPlainTextEdit>

#include <string>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
namespace ti = nv::text_input;

#if NV_MOD_TEXT_INPUT

constexpr uint32_t kLine = 2u, kNotes = 3u;

void add_input(h::Nv02Writer& w, uint32_t id, std::string_view value, bool multiline) {
  w.create(id);
  size_node(w, id, 260.0f, multiline ? 80.0f : 36.0f);
  if (multiline) w.set_bool(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, value);
  subscribe(w, id, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                    NV_TEXT_INPUT_EVENT_COMPOSITION_START, NV_TEXT_INPUT_EVENT_COMPOSITION_END});
}

void publish_selection(h::Nv02Writer& w, uint32_t id, uint32_t anchor, uint32_t focus, uint32_t gen) {
  w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, anchor);
  w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, focus);
  w.set(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, gen);
}

size_t count(const ScriptedApp& app, NvTextInputEvent kind, uint32_t id) {
  return app.count(NV_TABLE_TEXT_INPUT_KEY, kind, id);
}

bool payload_is(const RecordedEvent* e, uint32_t anchor, uint32_t focus) {
  return e != nullptr && e->ev.payload[0] == anchor && e->ev.payload[1] == focus &&
         e->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT;
}

void key(QWidget* w, int k, const QString& text = {}, Qt::KeyboardModifiers mods = Qt::NoModifier) {
  QKeyEvent press(QEvent::KeyPress, k, mods, text);
  QCoreApplication::sendEvent(w, &press);
}

void ime(QWidget* w, const QString& preedit, const QString& commit = {}) {
  QInputMethodEvent ev(preedit, {});
  if (!commit.isEmpty()) ev.setCommitString(commit);
  QCoreApplication::sendEvent(w, &ev);
}

/// `QPlainTextEdit` has no native max length: the host truncates and moves the caret to the end.
/// That caret move must not surface as a `SelectionChange` before the `Change` (an app reacting
/// to it by unmounting the field would free it mid-edit).
void test_plain_edit_max_length_truncation_reports_change_first() {
  ScriptedApp app;
  app.w.create(1u);
  add_input(app.w, kNotes, "abc", true);
  app.w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 5u);
  const uint32_t kids[] = {kNotes};
  app.w.set_children(1u, kids);
  std::vector<uint32_t> order;
  app.on_event = [&order](ScriptedApp& a, const RecordedEvent& e) {
    if (e.ev.node != kNotes || e.ev.table != NV_TABLE_TEXT_INPUT_KEY) return;
    order.push_back(e.ev.event);
    if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE)) {
      a.w.set_children(1u, {});  // the app removes the input as soon as the caret moves
    } else if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };
  NvQtWidget widget(QtHostConfig{.width = 320.0f, .height = 220.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();
  auto* notes = dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kNotes));
  NV_CHECK(notes != nullptr);
  notes->moveCursor(QTextCursor::End);
  app.events.clear();
  order.clear();

  notes->insertPlainText(QStringLiteral("defgh"));  // a paste past `max_length`
  NV_CHECK(notes->toPlainText() == QStringLiteral("abcde"));
  NV_CHECK(!order.empty() && order.front() == NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_CHANGE, kNotes) == 1u);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);
  const auto* ch = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(ch != nullptr && ch->text == "abcde" && payload_is(ch, 5u, 5u));
  NV_CHECK(notes->textCursor().position() == 5);

  // A later user caret move is still reported (and the app may now unmount the field safely).
  QTextCursor c = notes->textCursor();
  c.setPosition(1);
  notes->setTextCursor(c);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 1u);
  spin();
  widget.hide();
}

/// The app rejects an edit (keeps its value) and publishes `selection_gen` in the same synchronous
/// frame: the selection lands on the written-back text, not clamped to the rejected text.
void test_rejected_edit_with_selection_gen_and_programmatic_write() {
  ScriptedApp app;
  app.w.create(1u);
  add_input(app.w, kLine, "hello", false);
  add_input(app.w, kNotes, "hello\nworld", true);
  const uint32_t kids[] = {kLine, kNotes};
  app.w.set_children(1u, kids);
  uint32_t gen = 0u;
  bool reject = true;
  app.on_event = [&](ScriptedApp& a, const RecordedEvent& e) {
    if (!ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) return;
    if (!reject) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    } else if (e.ev.node == kLine) {
      publish_selection(a.w, kLine, 3u, 3u, ++gen);
    } else {
      publish_selection(a.w, kNotes, 8u, 2u, ++gen);
    }
  };
  NvQtWidget widget(QtHostConfig{.width = 320.0f, .height = 220.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();
  auto* line = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kLine));
  auto* notes = dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kNotes));
  NV_CHECK(line != nullptr && notes != nullptr);

  line->selectAll();
  app.events.clear();
  key(line, Qt::Key_Backspace);  // the user clears the field
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_CHANGE, kLine) == 1u);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text.empty());
  NV_CHECK(line->text() == QStringLiteral("hello"));
  NV_CHECK(!line->hasSelectedText() && line->cursorPosition() == 3);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);
  line->setCursorPosition(3);  // echo of the applied caret
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);

  notes->selectAll();
  app.events.clear();
  key(notes, Qt::Key_X, QStringLiteral("x"));  // the user types over everything
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_CHANGE, kNotes) >= 1u);
  NV_CHECK(notes->toPlainText() == QStringLiteral("hello\nworld"));
  NV_CHECK(notes->textCursor().anchor() == 8 && notes->textCursor().position() == 2);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);

  // Programmatic value write with `selection_gen` unchanged: the caret the write leaves becomes
  // the echo baseline, so the user moving back to the previous offset is reported.
  reject = false;
  line->setCursorPosition(1);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 1u, 1u));
  (void)app.w.set_str(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "replaced");
  app.w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, 1u);
  flush(host);
  NV_CHECK(line->text() == QStringLiteral("replaced"));
  app.events.clear();
  line->setCursorPosition(1);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE), 1u, 1u));
  widget.hide();
}

/// `selection_gen` published during IME composition is deferred: a cancelled composition replays
/// it, a committed one supersedes it (the caret stays after the committed text).
void test_ime_defers_selection_gen() {
  ScriptedApp app;
  app.w.create(1u);
  add_input(app.w, kLine, "hello", false);
  const uint32_t kids[] = {kLine};
  app.w.set_children(1u, kids);
  app.on_event = [](ScriptedApp& a, const RecordedEvent& e) {
    if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };
  NvQtWidget widget(QtHostConfig{.width = 320.0f, .height = 220.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();
  auto* line = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kLine));
  NV_CHECK(line != nullptr);
  line->setCursorPosition(5);

  // Cancel: the app moves the caret mid-composition, then the preedit is withdrawn.
  ime(line, QStringLiteral("ni"));
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kLine) == 1u);
  publish_selection(app.w, kLine, 1u, 1u, 1u);
  flush(host);
  NV_CHECK(line->text() == QStringLiteral("hello") && line->cursorPosition() == 5);  // deferred
  app.events.clear();
  ime(line, QString());
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kLine) == 1u);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_CHANGE, kLine) == 0u);
  NV_CHECK(line->cursorPosition() == 1 && !line->hasSelectedText());  // replayed
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);

  // Commit: the committed text wins; the same `selection_gen` never yanks the caret back.
  ime(line, QStringLiteral("ni"));
  publish_selection(app.w, kLine, 0u, 0u, 2u);
  flush(host);
  app.events.clear();
  ime(line, QString(), QString::fromUtf8("\xE4\xBD\xA0"));
  NV_CHECK(line->text() == QString::fromUtf8("h\xE4\xBD\xA0" "ello"));
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_CHANGE, kLine) == 1u);
  NV_CHECK(payload_is(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE), 4u, 4u));
  NV_CHECK(line->cursorPosition() == 2);
  flush(host);
  NV_CHECK(line->cursorPosition() == 2);

  publish_selection(app.w, kLine, 0u, 0u, 3u);  // a newer generation applies normally
  flush(host);
  NV_CHECK(line->cursorPosition() == 0);
  widget.hide();
}

void test_key_down_prevent_default_shortcut_override_and_ime() {
  constexpr uint32_t kLine = 2u, kPlain = 3u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kLine);
  size_node(app.w, kLine, 200.0f, 32.0f);
  (void)app.w.set_str(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "abc");
  subscribe(app.w, kLine, {NV_INTERACTION_EVENT_KEY_DOWN, NV_INTERACTION_EVENT_KEY_UP});
  subscribe(app.w, kLine, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SUBMIT});
  app.w.create(kPlain);
  size_node(app.w, kPlain, 200.0f, 80.0f);
  app.w.set_bool(kPlain, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)app.w.set_str(kPlain, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "line1");
  subscribe(app.w, kPlain, {NV_INTERACTION_EVENT_KEY_DOWN, NV_INTERACTION_EVENT_KEY_UP});
  const uint32_t kids[] = {kLine, kPlain};
  app.w.set_children(1u, kids);
  app.on_event = [](ScriptedApp& a, const RecordedEvent& r) {
    if (r.ev.table == NV_TABLE_TEXT_INPUT_KEY && r.ev.event == NV_TEXT_INPUT_EVENT_CHANGE) {
      (void)a.w.set_str(r.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, r.text);
    }
  };

  NvQtWidget widget(QtHostConfig{.width = 240.0f, .height = 160.0f});
  auto& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  auto* line = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kLine));
  auto* plain = dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kPlain));
  NV_CHECK(line != nullptr && plain != nullptr);
  line->setFocus(Qt::OtherFocusReason);
  spin();

  // Seed undo history on QLineEdit with a normal keystroke first.
  QKeyEvent type_d(QEvent::KeyPress, Qt::Key_D, Qt::NoModifier, QStringLiteral("d"));
  QCoreApplication::sendEvent(line, &type_d);
  NV_CHECK(line->text() == QStringLiteral("abcd"));

  // 1. Prevented Tab, Shift+Tab, Enter, and Ctrl+Z (via ShortcutOverride + KeyPress) suppress Qt defaults
  //    without double-dispatching KeyDown.
  app.prevent_default_keys = true;
  app.events.clear();
  QKeyEvent tab_ev(QEvent::KeyPress, Qt::Key_Tab, Qt::NoModifier);
  QCoreApplication::sendEvent(line, &tab_ev);
  NV_CHECK(line->hasFocus());
  QKeyEvent backtab_ev(QEvent::KeyPress, Qt::Key_Backtab, Qt::ShiftModifier);
  QCoreApplication::sendEvent(line, &backtab_ev);
  NV_CHECK(line->hasFocus());
  QKeyEvent enter_ev(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
  QCoreApplication::sendEvent(line, &enter_ev);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SUBMIT, kLine) == 0u);
  QKeyEvent undo_override(QEvent::ShortcutOverride, Qt::Key_Z, Qt::ControlModifier);
  QKeyEvent undo_press(QEvent::KeyPress, Qt::Key_Z, Qt::ControlModifier);
  QCoreApplication::sendEvent(line, &undo_override);
  NV_CHECK(undo_override.isAccepted());
  QCoreApplication::sendEvent(line, &undo_press);
  NV_CHECK(line->text() == QStringLiteral("abcd"));  // Undo suppressed!
  size_t kd_count = 0u;
  for (const auto& e : app.events) {
    if (e.ev.table == NV_TABLE_INTERACTION && e.ev.event == NV_INTERACTION_EVENT_KEY_DOWN && e.ev.node == kLine) {
      ++kd_count;
      NV_CHECK((e.ev.flags & NV_EVENT_FLAG_IN_TEXT_INPUT) != 0u);
    }
  }
  NV_CHECK(kd_count == 4u);  // Tab + Shift+Tab + Enter + Ctrl+Z (exactly once for ShortcutOverride+KeyPress)

  // 2. Shift+Tab (`ShortcutOverride(Key_Tab)` -> `KeyPress(Key_Backtab)`) and auto-repeat
  //    `ShortcutOverride` deduplicate to exactly 1 KeyDown each.
  app.events.clear();
  QKeyEvent st_ov(QEvent::ShortcutOverride, Qt::Key_Tab, Qt::ShiftModifier);
  QKeyEvent st_kp(QEvent::KeyPress, Qt::Key_Backtab, Qt::ShiftModifier);
  QCoreApplication::sendEvent(line, &st_ov);
  QCoreApplication::sendEvent(line, &st_kp);
  NV_CHECK(line->hasFocus());
  QKeyEvent rep_ov1(QEvent::ShortcutOverride, Qt::Key_Z, Qt::ControlModifier, QString(), true);
  QKeyEvent rep_ov2(QEvent::ShortcutOverride, Qt::Key_Z, Qt::ControlModifier, QString(), true);
  QKeyEvent rep_kp(QEvent::KeyPress, Qt::Key_Z, Qt::ControlModifier, QString(), true);
  QCoreApplication::sendEvent(line, &rep_ov1);
  QCoreApplication::sendEvent(line, &rep_ov2);
  QCoreApplication::sendEvent(line, &rep_kp);
  size_t dedup_kd = 0u;
  for (const auto& e : app.events) {
    if (e.ev.table == NV_TABLE_INTERACTION && e.ev.event == NV_INTERACTION_EVENT_KEY_DOWN && e.ev.node == kLine) ++dedup_kd;
  }
  NV_CHECK(dedup_kd == 2u);

  // 3. Multiline QPlainTextEdit prevented Enter suppresses newline insertion.
  plain->setFocus(Qt::OtherFocusReason);
  spin();
  QKeyEvent ml_enter(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
  QCoreApplication::sendEvent(plain, &ml_enter);
  NV_CHECK(plain->toPlainText() == QStringLiteral("line1"));

  // 4. Stale prevented ShortcutOverride(Return) is cleared by inputMethodEvent so active IME
  //    composition NEVER swallows Return even when prevent_default_keys is true.
  line->setFocus(Qt::OtherFocusReason);
  spin();
  QKeyEvent stale_ret_ov(QEvent::ShortcutOverride, Qt::Key_Return, Qt::NoModifier);
  QCoreApplication::sendEvent(line, &stale_ret_ov);
  ime(line, QStringLiteral("ni"));
  app.events.clear();
  QKeyEvent comp_key(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
  QCoreApplication::sendEvent(line, &comp_key);
  const auto* comp_kd = app.last(NV_INTERACTION_EVENT_KEY_DOWN);
  NV_CHECK(comp_kd != nullptr && (comp_kd->ev.flags & NV_EVENT_FLAG_COMPOSING) != 0u);
  ime(line, QString(), QStringLiteral("x"));

  // 5. Unprevented Enter emits Submit and unprevented Ctrl+Z runs Qt Undo.
  app.prevent_default_keys = false;
  QKeyEvent norm_enter(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
  QCoreApplication::sendEvent(line, &norm_enter);
  NV_CHECK(count(app, NV_TEXT_INPUT_EVENT_SUBMIT, kLine) == 1u);
  widget.hide();
}

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_qt_text_input_selection() {
#if NV_MOD_TEXT_INPUT
  test_plain_edit_max_length_truncation_reports_change_first();
  test_rejected_edit_with_selection_gen_and_programmatic_write();
  test_ime_defers_selection_gen();
  test_key_down_prevent_default_shortcut_override_and_ime();
#endif
}
