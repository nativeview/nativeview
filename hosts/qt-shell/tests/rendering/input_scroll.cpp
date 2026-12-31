// Qt Widgets host: controlled text inputs (`QLineEdit` / `QPlainTextEdit`: echo, transform,
// reject, app-driven values, IME composition, secure, max length clamping, sanitized text,
// submit, focus / blur), native scroll views (content extents, user scroll -> event + runtime
// offset, programmatic scroll applied once and never echoed, overflow views), hover / pointer
// events, cursors, links (native open vs. Press), and a node removed by its own press handler.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/host/drag_events.hpp>
#include <nv/host/testing/scratch_dir.hpp>

#include <QLineEdit>
#include <QPlainTextEdit>
#include <QDragEnterEvent>
#include <QDragLeaveEvent>
#include <QDragMoveEvent>
#include <QDropEvent>
#include <QEventPoint>
#include <QHoverEvent>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QMimeData>
#include <QPointer>
#include <QPointingDevice>
#include <QScrollArea>
#include <QScrollBar>
#include <QTouchEvent>
#include <QUrl>

#include <cctype>
#include <chrono>
#include <fstream>
#include <thread>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

[[maybe_unused]] void type(QWidget* w, Qt::Key key, const QString& text) {
  QKeyEvent ev(QEvent::KeyPress, key, Qt::NoModifier, text);
  QApplication::sendEvent(w, &ev);
}

void test_controlled_text_inputs() {
  constexpr uint32_t kEcho = 2u, kUpper = 3u, kReject = 4u, kNotes = 5u, kSecret = 6u, kHuge = 7u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kEcho);
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hello");
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Na\x01me");
  w.set(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 12u);
  w.set(kEcho, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(10, 20, 30));
  w.set(kEcho, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(1, 2, 3));
  w.set_f32(kEcho, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 2.0f);
  w.set_f32(kEcho, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, std::nanf(""));
  w.set(kEcho, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_LEFT, h::length_points(6.0f));
  w.create(kUpper);
  w.attach(kUpper, NV_TABLE_TEXT_INPUT_DESC);  // defaults-only row: an empty input
  w.create(kReject);
  (void)w.set_str(kReject, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "fixed");
  w.create(kNotes);
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "a\r\nb\tc");
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 8u);
  w.create(kSecret);
  w.set_bool(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  w.set_bool(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_READ_ONLY, true);
  (void)w.set_str(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "pw\x7f\x01x");
  w.create(kHuge);
  w.set(kHuge, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 65535u);  // the 16-bit field maximum
  const uint32_t kids[] = {kEcho, kUpper, kReject, kNotes, kSecret, kHuge};
  w.set_children(1u, kids);
  // kEcho / kNotes: echo; kUpper: transform to upper case; kReject: ignore edits.
  app.on_event = [](ScriptedApp& a, const RecordedEvent& e) {
    if (!nv::text_input::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE) || e.ev.node == kReject) return;
    std::string v = e.text;
    if (e.ev.node == kUpper) {
      for (char& c : v) c = static_cast<char>(std::toupper(static_cast<unsigned char>(c)));
    }
    (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, v);
  };

  NvQtWidget widget(QtHostConfig{.width = 400.0f, .height = 400.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
#if !NV_MOD_TEXT_INPUT
  NV_CHECK(dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kEcho)) == nullptr);
  NV_CHECK(dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kNotes)) == nullptr);
  return;
#else
  widget.show();
  widget.activateWindow();
  auto* echo = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kEcho));
  auto* upper = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kUpper));
  auto* reject = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kReject));
  auto* notes = dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kNotes));
  auto* secret = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kSecret));
  auto* huge = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kHuge));
  NV_CHECK(echo && upper && reject && notes && secret && huge);

  // Attributes, sanitized text, clamped lengths, style sheet with finite numbers only.
  NV_CHECK(echo->text() == "hello" && echo->placeholderText() == "Name" && echo->maxLength() == 12);
  NV_CHECK(echo->echoMode() == QLineEdit::Normal && !echo->isReadOnly());
  NV_CHECK(huge->maxLength() == 32767);  // 65535 clamped to QLineEdit's range
  NV_CHECK(secret->echoMode() == QLineEdit::Password && secret->isReadOnly() && secret->text() == "pwx");
  NV_CHECK(notes->toPlainText() == "a\nb c");
  const QString css = echo->styleSheet();
  NV_CHECK(css.contains("background-color: rgba(10, 20, 30, 255)") && css.contains("border: 2px solid rgba(1, 2, 3, 255)"));
  NV_CHECK(css.contains("border-radius: 0px") && css.contains("padding: 0px 0px 0px 6px") && !css.contains("nan"));
  NV_CHECK(widget.accessibilityInfoForNodeId(kEcho)->role == QAccessible::EditableText);
  NV_CHECK(widget.accessibilityInfoForNodeId(kSecret)->secure && widget.accessibilityInfoForNodeId(kNotes)->multiline);

  // Typing: one TextChange per edit; the app's echo never fights the caret.
  echo->setCursorPosition(5);
  type(echo, Qt::Key_A, QStringLiteral("a"));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "helloa");
  NV_CHECK(echo->text() == "helloa" && echo->cursorPosition() == 6);
  echo->setCursorPosition(0);
  type(echo, Qt::Key_X, QStringLiteral("x"));
  NV_CHECK(echo->text() == "xhelloa" && echo->cursorPosition() == 1);  // the echo did not move the caret
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == 2u);
  // Max length: QLineEdit refuses beyond 12 chars, so no TextChange either.
  for (int i = 0; i < 8; ++i) type(echo, Qt::Key_Z, QStringLiteral("z"));
  NV_CHECK(echo->text().size() == 12 && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text.size() == 12u);
  // App-driven value replaces the text and is not reported back.
  const size_t edits = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho);
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "reset");
  flush(host);
  NV_CHECK(echo->text() == "reset" && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == edits);
  // Submit (Return) carries the current text.
  type(echo, Qt::Key_Return, QStringLiteral("\r"));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT)->text == "reset");

  // Transforming app: the widget adopts the transformed value.
  type(upper, Qt::Key_Q, QStringLiteral("q"));
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "q" && upper->text() == "Q");
  type(upper, Qt::Key_W, QStringLiteral("w"));
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "Qw" && upper->text() == "QW");
  // Rejecting app (value unchanged, nothing republished): the field shows the app's value again,
  // and that write-back is no edit; the next keystroke starts from it.
  reject->setCursorPosition(5);
  const size_t rejected = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kReject);
  type(reject, Qt::Key_S, QStringLiteral("s"));
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "fixeds" && reject->text() == "fixed");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kReject) == rejected + 1u);
  reject->setCursorPosition(5);
  type(reject, Qt::Key_T, QStringLiteral("t"));
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "fixedt" && reject->text() == "fixed");

  // IME: composition emits CompositionStart/Update/End, is never clobbered by app updates,
  // commits cleanly, and clears composing_ on focusOutEvent (never gets stuck).
  spin();  // window activation is asynchronous
  echo->setFocus();
  spin();
  NV_CHECK(echo->hasFocus() && app.count(NV_INTERACTION_EVENT_FOCUS, kEcho) == 1u);
  echo->setCursorPosition(5);
  const size_t before_ime = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho);
  QInputMethodEvent preedit(QStringLiteral("ni"), {});
  QApplication::sendEvent(echo, &preedit);
  NV_CHECK(widget.isComposingNode(kEcho) && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == before_ime);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kEcho) == 1u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE)->text == "ni");
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "app-wins?");
  flush(host);
  NV_CHECK(echo->text() == "reset");  // composing: untouched
  QInputMethodEvent commit;
  commit.setCommitString(QStringLiteral("你"));
  QApplication::sendEvent(echo, &commit);
  NV_CHECK(!widget.isComposingNode(kEcho) && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "reset你");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == before_ime + 1u);  // single CHANGE, no double-fire
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END)->text == "你");
  NV_CHECK(echo->text() == "reset你");

  // Starting a second composition then blurring clears `composing_` and emits `CompositionEnd`.
  QInputMethodEvent preedit2(QStringLiteral("ha"), {});
  QApplication::sendEvent(echo, &preedit2);
  NV_CHECK(widget.isComposingNode(kEcho));
  echo->clearFocus();
  spin();
  NV_CHECK(!widget.isComposingNode(kEcho));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEcho) == 2u);
  echo->setFocus();
  spin();

  // Multi-line: edits dispatch, host writes do not, max length is enforced by the host.
  notes->moveCursor(QTextCursor::End);
  notes->insertPlainText(QStringLiteral("\nd"));
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->ev.node == kNotes &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "a\nb c\nd");
  notes->insertPlainText(QStringLiteral("efgh"));
  NV_CHECK(notes->toPlainText() == "a\nb c\nde" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "a\nb c\nde");
  const size_t notes_edits = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNotes);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "x\ny");
  flush(host);
  NV_CHECK(notes->toPlainText() == "x\ny" && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNotes) == notes_edits);

  // Multi-line (`QPlainTextEdit`) IME: Start/Update/End, single CHANGE on commit, zero CHANGE on cancel.
  notes->setFocus();
  spin();
  notes->moveCursor(QTextCursor::End);
  QInputMethodEvent m_preedit(QStringLiteral("ka"), {});
  QApplication::sendEvent(notes, &m_preedit);
  NV_CHECK(widget.isComposingNode(kNotes) && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNotes) == notes_edits);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kNotes) == 1u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, kNotes) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE)->text == "ka");
  QInputMethodEvent m_commit;
  m_commit.setCommitString(QStringLiteral("漢"));
  QApplication::sendEvent(notes, &m_commit);
  NV_CHECK(!widget.isComposingNode(kNotes) && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNotes) == notes_edits + 1u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kNotes) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END)->text == "漢");
  NV_CHECK(notes->toPlainText() == "x\ny漢");
  QInputMethodEvent m_cancel_start(QStringLiteral("yo"), {});
  QApplication::sendEvent(notes, &m_cancel_start);
  QInputMethodEvent m_cancel_end;
  QApplication::sendEvent(notes, &m_cancel_end);
  NV_CHECK(!widget.isComposingNode(kNotes) && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNotes) == notes_edits + 1u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kNotes) == 2u);
  echo->setFocus();
  spin();

  // Focus / blur round-trip.
  reject->setFocus(Qt::MouseFocusReason);
  spin();
  NV_CHECK(app.count(NV_INTERACTION_EVENT_FOCUS, kReject) == 1u &&
            app.count(NV_INTERACTION_EVENT_BLUR, kEcho) >= 1u);
  reject->clearFocus();
  spin();
  NV_CHECK(app.count(NV_INTERACTION_EVENT_BLUR, kReject) == 1u);
  widget.hide();
#endif
}

void test_scroll_views() {
  constexpr uint32_t kScroll = 2u, kTall = 3u, kOverflow = 4u, kWide = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  w.set_f32(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
  subscribe(w, kScroll, {NV_SCROLL_EVENT_SCROLL});
  w.create(kTall);
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(300.0f));
  w.set_f32(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
  const uint32_t tall[] = {kTall};
  w.set_children(kScroll, tall);
  w.create(kOverflow);  // a plain view with overflow: scroll is a scroll view too
  w.set(kOverflow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_SCROLL);
  w.set(kOverflow, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
  w.create(kWide);
  size_node(w, kWide, 900.0f, 10.0f);
  const uint32_t wide[] = {kWide};
  w.set_children(kOverflow, wide);
  const uint32_t kids[] = {kScroll, kOverflow};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.width = 320.0f, .height = 240.0f});
  QtHost& host = widget.host();
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  QWidget* scroll_frame = widget.nativeWidgetForNodeId(kScroll);
  auto* area = scroll_frame->findChild<QScrollArea*>();
  auto* overflow = widget.nativeWidgetForNodeId(kOverflow)->findChild<QScrollArea*>();
  NV_CHECK(area != nullptr && overflow != nullptr);
  NV_CHECK(widget.nativeWidgetForNodeId(kTall)->parentWidget() == area->widget());
  NV_CHECK(area->widget()->height() == 300 && area->geometry() == QRect(0, 0, 320, 100));
  NV_CHECK(area->horizontalScrollBarPolicy() == Qt::ScrollBarAlwaysOff &&
            area->verticalScrollBarPolicy() == Qt::ScrollBarAsNeeded);
  NV_CHECK(overflow->horizontalScrollBarPolicy() == Qt::ScrollBarAsNeeded &&
            overflow->verticalScrollBarPolicy() == Qt::ScrollBarAlwaysOff);
  NV_CHECK(overflow->widget()->width() == 900);

  // Verify initial newly-subscribed `Scroll(0, 0)` snapshot emitted on mount, then clear for user scroll counts.
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 1u);
  app.events.clear();

  // User scroll -> Scroll event with offset + content size, and the runtime offset follows.
  QScrollBar* bar = area->verticalScrollBar();
  NV_CHECK(bar->maximum() >= 199);
  bar->setValue(50);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 1u);
  const RecordedEvent* ev = app.last(NV_SCROLL_EVENT_SCROLL);
  NV_CHECK(approx(h::event_payload_f32(ev->ev, 1u), 50.0, 0.5) &&
            approx(h::event_payload_f32(ev->ev, 3u), 300.0, 1.0));
  const auto runtime_offset = host.scroll_by(kScroll, 0.0f, 0.0f);
  NV_CHECK(runtime_offset && approx(runtime_offset->y(), 50.0, 0.5) && approx(runtime_offset->x(), 0.0, 0.01));
  NV_CHECK(!host.scroll_by(kTall, 0.0f, 1.0f));                       // not a scroll container
  NV_CHECK(!host.scroll_by(kScroll, std::nanf(""), 0.0f));          // non-finite delta refused
  spin();  // queued wakes from the offset change: no Scroll echo
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 1u);

  // Programmatic scroll is sequence-gated, applied once, supports repeat-jump & 1->0->1 reset,
  // and is not echoed back as a user scroll.
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 120.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NV_CHECK(bar->value() == 120 && app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 1u);
  NV_CHECK(approx(host.scroll_by(kScroll, 0.0f, 0.0f)->y(), 120.0, 0.5));
  bar->setValue(10);  // the user scrolls away; an unrelated frame keeps it
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 2u);
  w.set(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(9, 9, 9));
  flush(host);
  NV_CHECK(bar->value() == 10);
  // Repeat jump to same target via seq 2, then 0 -> 1 reset re-triggers.
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(host);
  NV_CHECK(bar->value() == 120 && app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 2u);
  bar->setValue(15);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 3u);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 0u);
  flush(host);
  NV_CHECK(bar->value() == 15);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NV_CHECK(bar->value() == 120 && app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 3u);
  // An out-of-range target clamps to the content, and the app hears where that is.
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 5000.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 3u);
  flush(host);
  NV_CHECK(bar->value() == bar->maximum() && app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 4u);
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 1u), bar->maximum(), 0.5));

  // A growing child grows the scroll extent without touching the scroll node.
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(500.0f));
  flush(host);
  NV_CHECK(area->widget()->height() == 500 && bar->maximum() >= 399);

  // ScrollEvent::Prepare: unsubscribed returns false; subscribed dispatches without mutating offset.
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 180.0f, 320.0f, 100.0f));
  subscribe(w, kScroll, {NV_SCROLL_EVENT_SCROLL, NV_SCROLL_EVENT_PREPARE});
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, std::nanf(""), 0.0f, 100.0f, 100.0f));
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 0.0f, -1.0f, 100.0f));
  const auto off_before_prep = host.scroll_by(kScroll, 0.0f, 0.0f);
  NV_CHECK(off_before_prep.has_value());
  NV_CHECK(host.dispatch_scroll_prepare(kScroll, 0.0f, 180.0f, 320.0f, 100.0f));
  NV_CHECK(app.count(NV_SCROLL_EVENT_PREPARE, kScroll) == 1u);
  const RecordedEvent* pev = app.last(NV_SCROLL_EVENT_PREPARE);
  NV_CHECK(approx(h::event_payload_f32(pev->ev, 1u), 180.0, 0.5) &&
            approx(h::event_payload_f32(pev->ev, 2u), 320.0, 0.5) &&
            approx(h::event_payload_f32(pev->ev, 3u), 100.0, 0.5));
  NV_CHECK(approx(host.scroll_by(kScroll, 0.0f, 0.0f)->y(), off_before_prep->y(), 0.01));

  // Non-programmatic user scroll arriving during `sync()` coalesces and drains synchronously.
  class MidSyncScrollFilter final : public QObject {
   public:
    MidSyncScrollFilter(QtHost* h, QScrollBar* b, QObject* parent) : QObject(parent), host_(h), bar_(b) {}
    bool eventFilter(QObject*, QEvent* e) override {
      if (!fired && e->type() == QEvent::Resize && host_->is_syncing()) {
        fired = true;
        bar_->setValue(60);
        bar_->setValue(85);
      }
      return false;
    }
    bool fired = false;
   private:
    QtHost* host_;
    QScrollBar* bar_;
  };
  QWidget* tall_w = widget.nativeWidgetForNodeId(kTall);
  MidSyncScrollFilter mid_filter(&host, bar, tall_w);
  tall_w->installEventFilter(&mid_filter);
  const size_t scrolls_before_mid = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(480.0f));
  flush(host);
  tall_w->removeEventFilter(&mid_filter);
  NV_CHECK(mid_filter.fired);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls_before_mid + 1u);
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 1u), 85.0, 0.5));
  NV_CHECK(approx(host.scroll_by(kScroll, 0.0f, 0.0f)->y(), 85.0, 0.5));

  // Disabled target & disabled root suppress dispatch_scroll_prepare.
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 180.0f, 320.0f, 100.0f));
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 180.0f, 320.0f, 100.0f));
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);

  // Wheel lookahead on QScrollArea viewport emits NV_SCROLL_EVENT_PREPARE via scroll_prepare_rect.
  const size_t preps_before_wheel = app.count(NV_SCROLL_EVENT_PREPARE, kScroll);
  QWheelEvent we(QPointF(20.0, 20.0), area->viewport()->mapToGlobal(QPointF(20.0, 20.0)), QPoint(0, -40),
                 QPoint(0, -120), Qt::NoButton, Qt::NoModifier, Qt::ScrollUpdate, false);
  QApplication::sendEvent(area->viewport(), &we);
  NV_CHECK(app.count(NV_SCROLL_EVENT_PREPARE, kScroll) == preps_before_wheel + 1u);

  // Programmatic requested_scroll_seq seek during sync erases stale mid-sync pending_scrolls_.
  mid_filter.fired = false;
  tall_w->installEventFilter(&mid_filter);
  const size_t scrolls_before_seek = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(460.0f));
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 150.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 9u);
  flush(host);
  tall_w->removeEventFilter(&mid_filter);
  NV_CHECK(mid_filter.fired);
  NV_CHECK(bar->value() == 150);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls_before_seek);

  // Less content moves the bar. The app hears of it once, as in a browser: from the runtime, and not from the bar too.
  const size_t scrolls_before_shrink = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(50.0f));
  flush(host);
  NV_CHECK(area->widget()->height() == 100 && bar->value() == 0);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls_before_shrink + 1u);
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 1u), 0.0, 0.01));
  widget.hide();
}

void test_pointer_cursor_links_and_removal() {
  constexpr uint32_t kHover = 2u, kLink = 3u, kPressLink = 4u, kSelfRemove = 5u, kText = 6u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kHover);
  size_node(w, kHover, 50.0f, 20.0f);
  subscribe(w, kHover,
            {NV_INTERACTION_EVENT_POINTER_ENTER, NV_INTERACTION_EVENT_POINTER_LEAVE,
             NV_INTERACTION_EVENT_POINTER_MOVE});
  w.set(kHover, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_GRAB);
  text_node(w, kLink, "docs");
  w.set(kLink, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LINK);
  w.set(kLink, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_POINTER);
  subscribe(w, kLink, {NV_INTERACTION_EVENT_PRESS});
  text_node(w, kPressLink, "app link");
  w.set(kPressLink, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LINK);
  subscribe(w, kPressLink, {NV_INTERACTION_EVENT_PRESS});
  w.create(kSelfRemove);
  size_node(w, kSelfRemove, 30.0f, 30.0f);
  subscribe(w, kSelfRemove, {NV_INTERACTION_EVENT_PRESS});
  text_node(w, kText, "plain");
  w.set(kText, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_TEXT);
  const uint32_t kids[] = {kHover, kLink, kPressLink, kSelfRemove, kText};
  w.set_children(1u, kids);
  app.on_event = [](ScriptedApp& a, const RecordedEvent& e) {
    if (h::is_interaction_event(e.ev, NV_INTERACTION_EVENT_PRESS) && e.ev.node == kSelfRemove) {
      a.w.remove(kSelfRemove);
      const uint32_t rest[] = {kHover, kLink, kPressLink, kText};
      a.w.set_children(1u, rest);
    }
  };

  NvQtWidget widget;
  QtHost& host = widget.host();
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  QWidget* hover = widget.nativeWidgetForNodeId(kHover);
  NV_CHECK(hover->cursor().shape() == Qt::OpenHandCursor && hover->hasMouseTracking());
  NV_CHECK(widget.nativeWidgetForNodeId(kText)->cursor().shape() == Qt::IBeamCursor);
  NV_CHECK(widget.nativeWidgetForNodeId(kLink)->cursor().shape() == Qt::PointingHandCursor);

  // Hover enter / move / leave via surface raw pointer routing; a repeated enter is deduplicated
  // and unaccepted child `MouseMove` propagation never double-fires `POINTER_MOVE`.
  const QPointF enter_surface = hover->mapTo(&widget, QPointF(3, 4));
  QHoverEvent hover_enter(QEvent::HoverEnter, enter_surface, widget.mapToGlobal(enter_surface), enter_surface);
  QApplication::sendEvent(&widget, &hover_enter);
  QApplication::sendEvent(&widget, &hover_enter);
  QMouseEvent move(QEvent::MouseMove, QPointF(7, 8), hover->mapToGlobal(QPointF(7, 8)), Qt::NoButton, Qt::NoButton,
                   Qt::NoModifier);
  QApplication::sendEvent(hover, &move);
  QEvent leave(QEvent::Leave);
  QApplication::sendEvent(&widget, &leave);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER, kHover) == 1u &&
            app.count(NV_INTERACTION_EVENT_POINTER_LEAVE, kHover) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_MOVE, kHover) == 3u);
  const RecordedEvent* mv = app.last(NV_INTERACTION_EVENT_POINTER_MOVE);
  NV_CHECK(h::event_payload_f32(mv->ev, 0u) == 7.0f && h::event_payload_f32(mv->ev, 1u) == 8.0f &&
            h::event_payload_f32(app.last(NV_INTERACTION_EVENT_POINTER_ENTER)->ev, 0u) == 3.0f);
  // Unsubscribed nodes send no pointer events.
  QWidget* text_w = widget.nativeWidgetForNodeId(kText);
  const QPointF text_surface = text_w->mapTo(&widget, QPointF(2, 2));
  QHoverEvent hover_text(QEvent::HoverMove, text_surface, widget.mapToGlobal(text_surface), text_surface);
  QApplication::sendEvent(&widget, &hover_text);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER) == 1u);

  // Pressable links deliver Press to the app and expose QAccessible::Link.
  click(widget.nativeWidgetForNodeId(kLink), QPointF(2, 2));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kLink) == 1u);
  NV_CHECK(widget.accessibilityInfoForNodeId(kLink)->role == QAccessible::Link);
  click(widget.nativeWidgetForNodeId(kPressLink), QPointF(2, 2));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kPressLink) == 1u);

  // A press whose handler removes the pressed node: the widget dies later, safely.
  QPointer<QWidget> doomed = widget.nativeWidgetForNodeId(kSelfRemove);
  click(doomed, QPointF(5, 5));
  NV_CHECK(widget.nativeWidgetForNodeId(kSelfRemove) == nullptr && widget.viewCount() == 4u);
  spin();
  NV_CHECK(doomed.isNull());
  widget.hide();
}

void test_external_drag_and_drop() {
  constexpr uint32_t kPlain = 2u, kDrop = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kPlain);
  size_node(w, kPlain, 100.0f, 60.0f);
  w.create(kDrop);
  size_node(w, kDrop, 160.0f, 80.0f);
  w.set(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_ACCEPT, NV_DRAG_ACCEPT_MASK_FILES);
  w.set(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_DROP_EFFECT, NV_DROP_EFFECT_COPY);
  w.set_events(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_EVENTS_WORD,
               NV_DRAG_DROP_EVENT_SET_DRAG_ENTER | NV_DRAG_DROP_EVENT_SET_DRAG_OVER |
                   NV_DRAG_DROP_EVENT_SET_DRAG_LEAVE | NV_DRAG_DROP_EVENT_SET_DROP);
  const uint32_t kids[] = {kPlain, kDrop};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.width = 400.0f, .height = 240.0f});
  QtHost& host = widget.host();
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();

  QWidget* plain_w = widget.nativeWidgetForNodeId(kPlain);
  QWidget* drop_w = widget.nativeWidgetForNodeId(kDrop);
  NV_CHECK(plain_w != nullptr && drop_w != nullptr);
  NV_CHECK(!plain_w->acceptDrops());
  NV_CHECK(drop_w->acceptDrops());

  const h::testing::ScratchDir scratch("nv-qt-dnd");
  const std::string f1 = scratch.file("hello.txt");
  const std::string f2 = scratch.file("meta.json");
  {
    std::ofstream(f1, std::ios::binary) << "world";
    std::ofstream(f2, std::ios::binary) << "{}";
  }

  QMimeData mime;
  mime.setUrls({QUrl::fromLocalFile(QString::fromStdString(f1)), QUrl::fromLocalFile(QString::fromStdString(f2))});

  QDragEnterEvent enter(QPointF(20, 20), Qt::CopyAction | Qt::MoveAction, &mime, Qt::LeftButton, Qt::NoModifier);
  QApplication::sendEvent(drop_w, &enter);
  NV_CHECK(enter.isAccepted() && enter.dropAction() == Qt::CopyAction);

  QDragMoveEvent move(QPointF(30, 25), Qt::CopyAction | Qt::MoveAction, &mime, Qt::LeftButton, Qt::NoModifier);
  QApplication::sendEvent(drop_w, &move);
  NV_CHECK(move.isAccepted() && move.dropAction() == Qt::CopyAction);

  QDropEvent drop(QPointF(30, 25), Qt::CopyAction | Qt::MoveAction, &mime, Qt::LeftButton, Qt::NoModifier);
  QApplication::sendEvent(drop_w, &drop);
  NV_CHECK(drop.isAccepted() && drop.dropAction() == Qt::CopyAction);
  // Coordinates are translated from widget-local (30, 25) to root surface coordinates (`kDrop` sits below `kPlain` at y=60).
  const RecordedEvent* drop_ev = app.last(NV_DRAG_DROP_EVENT_DROP);
  NV_CHECK(drop_ev != nullptr && approx(h::event_payload_f32(drop_ev->ev, 0u), 30.0, 1.0) &&
            approx(h::event_payload_f32(drop_ev->ev, 1u), 85.0, 1.0));

  // Source allowing only MoveAction masks a Copy-preferring drop zone to MoveAction; IgnoreAction rejects.
  QDragEnterEvent enter_move(QPointF(10, 10), Qt::MoveAction, &mime, Qt::LeftButton, Qt::NoModifier);
  QApplication::sendEvent(drop_w, &enter_move);
  NV_CHECK(enter_move.isAccepted() && enter_move.dropAction() == Qt::MoveAction);
  QDragLeaveEvent leave;
  QApplication::sendEvent(drop_w, &leave);
  QDragEnterEvent enter_none(QPointF(10, 10), Qt::IgnoreAction, &mime, Qt::LeftButton, Qt::NoModifier);
  QApplication::sendEvent(drop_w, &enter_none);
  NV_CHECK(!enter_none.isAccepted());

  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_ENTER, kDrop) == 2u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_OVER, kDrop) == 1u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DROP, kDrop) == 1u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_LEAVE, kDrop) == 1u);
  NV_CHECK(app.last(NV_DRAG_DROP_EVENT_DRAG_OVER)->bytes.empty());
  NV_CHECK(app.last(NV_DRAG_DROP_EVENT_DRAG_LEAVE)->bytes.empty());

  const auto payload = h::decode_drag_payload(app.last(NV_DRAG_DROP_EVENT_DROP)->bytes);
  NV_CHECK(payload.has_value() && payload->files.size() == 2u);
  NV_CHECK(payload->files[0].name == "hello.txt" && payload->files[0].size_bytes == 5u &&
            payload->files[0].mime == "text/plain");
  NV_CHECK(payload->files[1].name == "meta.json" && payload->files[1].size_bytes == 2u &&
            payload->files[1].mime == "application/json");

  // Disabling drop zone clears acceptDrops lazily.
  w.set_bool(kDrop, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!drop_w->acceptDrops());
  widget.hide();
}

#if NV_MOD_TEXT_INPUT
void test_text_input_chrome_only_updates() {
  constexpr uint32_t kWrap = 2u, kInput = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kWrap);
  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(10, 20, 30));
  w.create(kInput);
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hi");
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Email");
  w.set_bool(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  w.set_bool(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_READ_ONLY, true);
  const uint32_t w_kids[] = {kInput};
  w.set_children(kWrap, w_kids);
  const uint32_t r_kids[] = {kWrap};
  w.set_children(1u, r_kids);

  NvQtWidget widget(QtHostConfig{.width = 320.0f, .height = 120.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* edit = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kInput));
  NV_CHECK(edit != nullptr && edit->isEnabled());

  const auto check_semantics = [&](const char* expected_label, bool expected_disabled) {
    const auto sem = widget.accessibilityInfoForNodeId(kInput);
    NV_CHECK(sem.has_value());
    NV_CHECK(sem->role == QAccessible::EditableText && sem->placeholder == "Email");
    NV_CHECK(sem->secure && sem->read_only && !sem->multiline && sem->focusable);
    NV_CHECK(sem->disabled == expected_disabled && sem->label == expected_label);
  };
  check_semantics("Email", false);

  // 1. Chrome-only `interaction.disabled` toggles enabled state without wiping native semantics.
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!edit->isEnabled());
  check_semantics("Email", true);

  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);
  NV_CHECK(edit->isEnabled());
  check_semantics("Email", false);

  // 2. Chrome-only `visual.background` and `accessibility.label`.
  w.set(kInput, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(11, 22, 33));
  (void)w.set_str(kInput, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Secret");
  flush(host);
  NV_CHECK(edit->styleSheet().contains("background-color: rgba(11, 22, 33, 255)"));
  check_semantics("Secret", false);

  // 3. Direct `nv.typography` and inherited ancestor `nv.typography` update font & stylesheet color.
  w.set_f32(kInput, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 22.0f);
  flush(host);
  NV_CHECK(edit->font().pixelSize() == 22);
  check_semantics("Secret", false);

  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(200, 40, 50));
  flush(host);
  NV_CHECK(edit->styleSheet().contains("color: rgba(200, 40, 50, 255)"));
  check_semantics("Secret", false);
}
#endif

void test_press_filter_dedup_and_swallowed_release() {
  static constexpr uint32_t kHover = 2u, kBtn = 3u, kModal = 4u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u); w.create(kHover); size_node(w, kHover, 120.0f, 80.0f);
  w.set_events(kHover, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_POINTER_ENTER | NV_INTERACTION_EVENT_SET_POINTER_MOVE |
                   NV_INTERACTION_EVENT_SET_POINTER_LEAVE | NV_INTERACTION_EVENT_SET_POINTER_DOWN);
  w.create(kBtn); size_node(w, kBtn, 120.0f, 40.0f);
  w.set_events(kBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_POINTER_DOWN | NV_INTERACTION_EVENT_SET_PRESS);
  w.create(kModal); size_node(w, kModal, 80.0f, 40.0f);
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(NV_OVERLAY_LAYER_MODAL));
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u);
  const uint32_t kids[] = {kHover, kBtn, kModal};
  w.set_children(1u, kids);
  app.on_event = [](ScriptedApp& a, const RecordedEvent& e) {
    if (h::is_interaction_event(e.ev, NV_INTERACTION_EVENT_POINTER_DOWN) && e.ev.node == kBtn)
      a.w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, static_cast<uint32_t>(NV_OVERLAY_FLAGS_OPEN));
  };
  NvQtWidget widget; QtHost& host = widget.host();
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  QWidget* hover = widget.nativeWidgetForNodeId(kHover);
  QWidget* btn = widget.nativeWidgetForNodeId(kBtn);
  auto send_hover = [&](QEvent::Type ty, QPointF p, quint64 ts) {
    const QPointF s = hover->mapTo(&widget, p);
    QHoverEvent he(ty, s, widget.mapToGlobal(s), s); he.setTimestamp(ts); QApplication::sendEvent(&widget, &he);
  };
  auto send_mm = [&](QPointF p, quint64 ts) {
    QMouseEvent me(QEvent::MouseMove, p, hover->mapToGlobal(p), Qt::NoButton, Qt::NoButton, Qt::NoModifier);
    me.setTimestamp(ts); QApplication::sendEvent(hover, &me);
  };
  // Paired HoverEnter/HoverMove <-> MouseMove(NoButton) dedup in both orders: 1 move per pair.
  send_hover(QEvent::HoverEnter, QPointF(10, 12), 100); send_mm(QPointF(10, 12), 100);
  send_mm(QPointF(14, 16), 101); send_hover(QEvent::HoverEnter, QPointF(14, 16), 101);
  send_hover(QEvent::HoverMove, QPointF(18, 20), 102); send_mm(QPointF(18, 20), 102);
  send_mm(QPointF(22, 24), 103); send_hover(QEvent::HoverMove, QPointF(22, 24), 103);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_MOVE, kHover) == 4u);
  // Stack-reused QMouseEvent at ts == 0 with distinct positions must never be dropped.
  for (int i = 0; i < 3; ++i) send_mm(QPointF(30.0 + i * 4.0, 20.0), 0);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_MOVE, kHover) == 7u);
  // Stack-reused QTouchEvent at ts == 0: distinct samples dispatch, propagated copy drops, new payload dispatches.
  hover->setAttribute(Qt::WA_AcceptTouchEvents, true);
  QPointingDevice tdev("touch", 1, QInputDevice::DeviceType::TouchScreen, QPointingDevice::PointerType::Finger,
                       QInputDevice::Capability::Position, 4, 0);
  auto send_touch = [&](QWidget* target, QEvent::Type ty, QEventPoint::State st, QPointF p) {
    QList<QEventPoint> pts{QEventPoint(1, st, hover->mapTo(&widget, p), hover->mapToGlobal(p))};
    QTouchEvent te(ty, &tdev, Qt::NoModifier, pts); QApplication::sendEvent(target, &te);
  };
  send_touch(hover, QEvent::TouchBegin, QEventPoint::Pressed, QPointF(38.0, 25.0));  // propagates hover -> &widget (deduped)
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_DOWN, kHover) == 1u);
  for (int i = 0; i < 2; ++i) send_touch(&widget, QEvent::TouchUpdate, QEventPoint::Updated, QPointF(40.0 + i * 5.0, 25.0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_MOVE, kHover) == 9u);
  send_touch(&widget, QEvent::TouchEnd, QEventPoint::Released, QPointF(45.0, 25.0));
  send_touch(hover, QEvent::TouchBegin, QEventPoint::Pressed, QPointF(50.0, 25.0));  // propagated copy deduped
  send_touch(&widget, QEvent::TouchBegin, QEventPoint::Pressed, QPointF(55.0, 25.0));  // different payload -> dispatched
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_DOWN, kHover) == 3u);
  send_touch(&widget, QEvent::TouchEnd, QEventPoint::Released, QPointF(55.0, 25.0));
  // Unswallowed MouseButtonPress followed by modal-swallowed press/release must not strand pressed_.
  const QPointF bp(8.0, 8.0);
  QMouseEvent down(QEvent::MouseButtonPress, bp, btn->mapToGlobal(bp), Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
  QMouseEvent up(QEvent::MouseButtonRelease, bp, btn->mapToGlobal(bp), Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
  QApplication::sendEvent(btn, &down); QApplication::sendEvent(btn, &down); QApplication::sendEvent(btn, &up);
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u); flush(host);
  QApplication::sendEvent(btn, &up); NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kBtn) == 0u);
  widget.hide();
}

void test_scroll_paging_and_snap() {
  constexpr uint32_t kScroll = 2u, kContent = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(300.0f));
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP);
  w.create(kContent);
  w.set(kContent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(900.0f));
  w.set(kContent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  const uint32_t sc_kids[] = {kContent};
  w.set_children(kScroll, sc_kids);
  const uint32_t root_kids[] = {kScroll};
  w.set_children(1u, root_kids);

  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 100.0f});
  QtHost& host = widget.host();
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  QWidget* frame = widget.nativeWidgetForNodeId(kScroll);
  NV_CHECK(frame != nullptr);
  auto* area = frame->findChild<QScrollArea*>();
  NV_CHECK(area != nullptr);
  QScrollBar* hbar = area->horizontalScrollBar();
  NV_CHECK(hbar != nullptr && hbar->maximum() >= 590);

  const auto drain_settle = []() {
    for (int i = 0; i < 12; ++i) {
      QCoreApplication::processEvents();
      std::this_thread::sleep_for(std::chrono::milliseconds(10));
    }
    QCoreApplication::processEvents();
  };

  // 1. Paging + Snap listener: user scroll to 180 snaps to 300 and emits SCROLL_EVENT_SNAP.
  app.events.clear();
  hbar->setValue(180);
  drain_settle();
  NV_CHECK(approx(hbar->value(), 300.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 1u);
  const auto* snap_ev = app.last(NV_SCROLL_EVENT_SNAP);
  NV_CHECK(snap_ev != nullptr && approx(h::event_payload_f32(snap_ev->ev, 0u), 300.0, 2.0) &&
           approx(h::event_payload_f32(snap_ev->ev, 2u), 900.0, 2.0));

  // 2. Programmatic scroll (`requested_scroll_seq`) emits zero snap events.
  app.events.clear();
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 600.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  drain_settle();
  NV_CHECK(approx(hbar->value(), 600.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 3. Paging without SNAP listener snaps visually, emits zero snap events.
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL);
  flush(host);
  app.events.clear();
  hbar->setValue(180);
  drain_settle();
  NV_CHECK(approx(hbar->value(), 300.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 4. Non-paging with SNAP listener neither snaps nor emits snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, false);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP);
  flush(host);
  app.events.clear();
  hbar->setValue(180);
  drain_settle();
  NV_CHECK(approx(hbar->value(), 180.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 5. Disabled paging container with SNAP listener emits zero snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  app.events.clear();
  hbar->setValue(180);
  drain_settle();
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 6. `sliderReleased` uses immediate `0ms` settle without clobbering the 60ms debounce for later scrolls.
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 0.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(host);
  app.events.clear();
  hbar->setValue(180);
  QMetaObject::invokeMethod(hbar, "sliderReleased");
  QCoreApplication::processEvents();
  NV_CHECK(approx(hbar->value(), 300.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 1u);

  app.events.clear();
  hbar->setValue(180);
  QCoreApplication::processEvents();  // must NOT settle immediately at 0ms
  NV_CHECK(approx(hbar->value(), 180.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);
  drain_settle();
  NV_CHECK(approx(hbar->value(), 300.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 1u);

  // 7. Programmatic `requested_scroll_seq` targeting the CURRENT offset cancels an armed settle timer.
  app.events.clear();
  hbar->setValue(180);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 180.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 3u);
  flush(host);
  drain_settle();
  NV_CHECK(approx(hbar->value(), 180.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 8. Root node `Interaction::disabled = true` disables `content_root_` and suppresses snap.
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!widget.contentRootWidget()->isEnabled());
  app.events.clear();
  hbar->setValue(180);
  drain_settle();
  NV_CHECK(approx(hbar->value(), 180.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);
  NV_CHECK(widget.contentRootWidget()->isEnabled());
  widget.hide();
}

void test_scroll_fading_edge_leaves_scrollbar_unmasked_and_handles_rtl() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  constexpr uint32_t kVert = 2u, kVertChild = 3u, kRtl = 4u, kRtlChild = 5u;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(20, 20, 20));
  w.create(kVert);
  size_node(w, kVert, 200.0f, 100.0f);
  w.set(kVert, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  w.set(kVert, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_SCROLLBARS, NV_SCROLLBARS_ALWAYS);
  w.set_f32(kVert, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_FADING_EDGE_LENGTH, 30.0f);
  w.create(kVertChild);
  size_node(w, kVertChild, 200.0f, 400.0f);
  w.set_f32(kVertChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
  w.set(kVertChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  const uint32_t vk[] = {kVertChild};
  w.set_children(kVert, vk);

  w.create(kRtl);
  size_node(w, kRtl, 200.0f, 80.0f);
  w.set(kRtl, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kRtl, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  w.set(kRtl, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  w.set(kRtl, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_SCROLLBARS, NV_SCROLLBARS_NEVER);
  w.set_f32(kRtl, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_FADING_EDGE_LENGTH, 30.0f);
  w.create(kRtlChild);
  size_node(w, kRtlChild, 500.0f, 80.0f);
  w.set_f32(kRtlChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
  w.set(kRtlChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  const uint32_t rk[] = {kRtlChild};
  w.set_children(kRtl, rk);

  const uint32_t kids[] = {kVert, kRtl};
  w.set_children(1u, kids);

  NvQtWidget widget;
  widget.resize(200, 180);
  widget.show();
  QtHost& host = widget.host();
  host.set_surface_size(200.0f, 180.0f, 1.0f);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  QCoreApplication::processEvents();

  QWidget* vertFrame = widget.nativeWidgetForNodeId(kVert);
  NV_CHECK(vertFrame != nullptr);
  auto* vertArea = vertFrame->findChild<QScrollArea*>();
  NV_CHECK(vertArea != nullptr);
  // Fading effect lives strictly on `viewport()`, NEVER on `QScrollArea` or its `QScrollBar`s!
  NV_CHECK(vertArea->graphicsEffect() == nullptr);
  NV_CHECK(vertArea->viewport()->graphicsEffect() != nullptr);
  NV_CHECK(vertArea->verticalScrollBar()->graphicsEffect() == nullptr);
  NV_CHECK(vertArea->verticalScrollBarPolicy() == Qt::ScrollBarAlwaysOn);

  // Grab rendered widget image: RTL scroller at scroll_x=0 (right start) keeps right edge white
  // and fades left edge toward dark root background (20,20,20).
  const QImage shot = widget.grab().toImage().convertToFormat(QImage::Format_ARGB32);
  const QColor rtl_right = shot.pixelColor(196, 140);
  const QColor rtl_left = shot.pixelColor(2, 140);
  NV_CHECK(rtl_right.red() > 235 && rtl_right.green() > 235 && rtl_right.blue() > 235);
  NV_CHECK(rtl_left.red() < 60 && rtl_left.green() < 60 && rtl_left.blue() < 60);

  // Dynamically flipping direction RTL -> LTR on the same fading-edge scroll view must repaint
  // immediately: at scroll_x=0 (left start), left edge is now white and right edge fades!
  w.set(kRtl, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);
  flush(host);
  QWidget* rtlFrame = widget.nativeWidgetForNodeId(kRtl);
  auto* rtlArea = rtlFrame != nullptr ? rtlFrame->findChild<QScrollArea*>() : nullptr;
  NV_CHECK(rtlArea != nullptr);
  rtlArea->horizontalScrollBar()->setValue(0);
  QCoreApplication::processEvents();
  const QImage shot_ltr = widget.grab().toImage().convertToFormat(QImage::Format_ARGB32);
  const QColor ltr_left = shot_ltr.pixelColor(2, 140);
  const QColor ltr_right = shot_ltr.pixelColor(196, 140);
  NV_CHECK(ltr_left.red() > 235 && ltr_left.green() > 235 && ltr_left.blue() > 235);
  NV_CHECK(ltr_right.red() < 60 && ltr_right.green() < 60 && ltr_right.blue() < 60);
  widget.hide();
}

}  // namespace

void nv_test_qt_input_and_scroll() {
  test_controlled_text_inputs();
#if NV_MOD_TEXT_INPUT
  test_text_input_chrome_only_updates();
#endif
  test_scroll_views();
  test_scroll_paging_and_snap();
  test_scroll_fading_edge_leaves_scrollbar_unmasked_and_handles_rtl();
  test_pointer_cursor_links_and_removal();
  test_press_filter_dedup_and_swallowed_release();
  test_external_drag_and_drop();
}
