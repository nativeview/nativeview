// Qt Widgets `nv.res.text_input_spans` tests: single-line `QLineEdit` styled-span rendering
// (`QWidget::grab()` pixel proof), multiline `QPlainTextEdit` `QSyntaxHighlighter` multi-block
// UTF-16 emoji offsets & undo-stack cleanliness, in-place resource updates, password suppression,
// and span clearing.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#if NV_MOD_TEXT_INPUT
#include <nv/text_input/qt/spans.hpp>
#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>
#endif

#include <QImage>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QTextBlock>
#include <QTextDocument>
#include <QTextLayout>

#include <string>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

#if NV_MOD_TEXT_INPUT

namespace ti = nv::text_input;

bool has_pixel_matching(const QImage& img, auto&& pred) {
  for (int y = 0; y < img.height(); ++y) {
    for (int x = 0; x < img.width(); ++x) {
      if (pred(img.pixelColor(x, y))) return true;
    }
  }
  return false;
}

void test_qt_widgets_multiline_highlighter_emoji_and_undo_clean() {
  constexpr uint32_t kNotes = 2u, kSpansRes = 600u;
  // Line 0: "Bold 🚀" -> "Bold" = bytes [0,4) utf16 [0,4), " " = [4,5) u16 [4,5), "🚀" = [5,9) u16 [5,7)
  // "\n" = byte [9,10) u16 [7,8) (block separator)
  // Line 1: "漢 code" -> "漢" = bytes [10,13) u16 [8,9) (block1 offset 0..1), " " = [13,14), "code" = [14,18) u16 [10,14) (block1 offset 2..6)
  const std::string kText = "Bold \xF0\x9F\x9A\x80\n\xE6\xBC\xA2 code";
  const ti::TextInputSpan spans[2] = {
      ti::TextInputSpan{
          .start_byte = 0u,
          .end_byte = 4u,
          .color_rgba = h::rgba(220u, 30u, 40u, 255u),
          .font_weight = 700u,
          .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC,
      },
      ti::TextInputSpan{
          .start_byte = 14u,
          .end_byte = 18u,
          .background_rgba = h::rgba(255u, 230u, 80u, 255u),
          .flags = NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE | NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH |
                   NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE,
      },
  };

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kNotes);
  size_node(w, kNotes, 300.0f, 100.0f);
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(spans));
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kText);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);
  const uint32_t kids[] = {kNotes};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.width = 360.0f, .height = 160.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();

  auto* notes = dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kNotes));
  NV_CHECK(notes != nullptr);

  // QSyntaxHighlighter MUST NOT pollute the undo stack!
  NV_CHECK(!notes->document()->isUndoAvailable());

  // Block 0: "Bold 🚀" has format [0, 4) with red foreground, bold weight, italic.
  const QTextBlock b0 = notes->document()->findBlockByNumber(0);
  const QList<QTextLayout::FormatRange> f0 = b0.layout()->formats();
  NV_CHECK(f0.size() == 1);
  NV_CHECK(f0[0].start == 0 && f0[0].length == 4);
  NV_CHECK(f0[0].format.foreground().color() == QColor(220, 30, 40, 255));
  NV_CHECK(f0[0].format.fontWeight() == 700 && f0[0].format.fontItalic());

  // Block 1: "漢 code" has format at block-local UTF-16 offset [2, 6) ("code") with yellow background,
  // underline, strikeout, and fixed-pitch monospace.
  const QTextBlock b1 = notes->document()->findBlockByNumber(1);
  const QList<QTextLayout::FormatRange> f1 = b1.layout()->formats();
  NV_CHECK(f1.size() == 1);
  NV_CHECK(f1[0].start == 2 && f1[0].length == 4);
  NV_CHECK(f1[0].format.background().color() == QColor(255, 230, 80, 255));
  NV_CHECK(f1[0].format.fontUnderline() && f1[0].format.fontStrikeOut() && f1[0].format.fontFixedPitch());

  // In-place resource mutation updates formats while keeping undo stack clean.
  const ti::TextInputSpan emoji_span[1] = {
      ti::TextInputSpan{
          .start_byte = 5u,
          .end_byte = 9u,  // "🚀" -> 2 UTF-16 code units at block0 [5, 7)
          .color_rgba = h::rgba(20u, 180u, 60u, 255u),
      },
  };
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(emoji_span));
  flush(host);
  NV_CHECK(!notes->document()->isUndoAvailable());
  const QList<QTextLayout::FormatRange> f0_emoji = notes->document()->findBlockByNumber(0).layout()->formats();
  NV_CHECK(f0_emoji.size() == 1 && f0_emoji[0].start == 5 && f0_emoji[0].length == 2);
  NV_CHECK(f0_emoji[0].format.foreground().color() == QColor(20, 180, 60, 255));
  NV_CHECK(notes->document()->findBlockByNumber(1).layout()->formats().isEmpty());

  // Clearing `spans_res` removes all highlighted ranges cleanly.
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, 0u);
  flush(host);
  NV_CHECK(notes->document()->findBlockByNumber(0).layout()->formats().isEmpty());
  NV_CHECK(notes->document()->findBlockByNumber(1).layout()->formats().isEmpty());
  NV_CHECK(!notes->document()->isUndoAvailable());
  widget.hide();
}

void test_qt_widgets_single_line_pixels_and_password_suppression() {
  constexpr uint32_t kLine = 2u, kPass = 3u, kSpansRes = 601u;
  const ti::TextInputSpan bg_span[1] = {
      ti::TextInputSpan{
          .start_byte = 0u,
          .end_byte = 10u,
          .color_rgba = h::rgba(240u, 10u, 10u, 255u),
          .background_rgba = h::rgba(255u, 240u, 0u, 255u),
          .font_weight = 700u,
      },
  };

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kLine);
  size_node(w, kLine, 240.0f, 36.0f);
  w.set(kLine, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kLine, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(0, 0, 0));
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(bg_span));
  (void)w.set_str(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "HELLO_SPAN");
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  w.create(kPass);
  size_node(w, kPass, 240.0f, 36.0f);
  w.set(kPass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kPass, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(0, 0, 0));
  w.set_bool(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  (void)w.set_str(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "SECRET_PW!");
  w.set(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  const uint32_t kids[] = {kLine, kPass};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 120.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  auto* line = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kLine));
  auto* pass = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kPass));
  NV_CHECK(line != nullptr && pass != nullptr);

  const auto is_yellow = [](const QColor& c) { return c.red() > 220 && c.green() > 200 && c.blue() < 60; };
  const QImage line_img = line->grab().toImage();
  const QImage pass_img = pass->grab().toImage();
  NV_CHECK(has_pixel_matching(line_img, is_yellow));
  NV_CHECK(!has_pixel_matching(pass_img, is_yellow));  // password suppresses spans!

  // Clearing `spans_res` removes the yellow highlight from `QLineEdit`.
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, 0u);
  flush(host);
  spin();
  NV_CHECK(!has_pixel_matching(line->grab().toImage(), is_yellow));
  widget.hide();
}

void test_qt_widgets_crlf_and_overflowing_line_edit() {
  constexpr uint32_t kNotes = 2u, kLine = 3u, kSpansNotes = 602u, kSpansLine = 603u;
  // CRLF line endings: "Alpha\r\nBeta" -> "Alpha"=[0,5), "\r\n"=[5,7), "Beta"=[7,11).
  // QPlainTextEdit normalizes `\r\n` to `\n`, so block 1 ("Beta") must highlight [0, 4) with ZERO drift.
  const std::string kCrlf = "Alpha\r\nBeta";
  const ti::TextInputSpan crlf_spans[2] = {
      ti::TextInputSpan{.start_byte = 0u, .end_byte = 5u, .color_rgba = h::rgba(220u, 30u, 40u, 255u)},
      ti::TextInputSpan{.start_byte = 7u, .end_byte = 11u, .color_rgba = h::rgba(30u, 140u, 240u, 255u)},
  };

  // Overflowing single-line input: cursor moves to end, then back 6 chars; painted spans stay aligned.
  const std::string kLong = "0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz_TAIL";
  const ti::TextInputSpan tail_span[1] = {
      ti::TextInputSpan{
          .start_byte = static_cast<uint32_t>(kLong.size() - 4u),
          .end_byte = static_cast<uint32_t>(kLong.size()),
          .background_rgba = h::rgba(255u, 240u, 0u, 255u),
      },
  };

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kNotes);
  size_node(w, kNotes, 300.0f, 90.0f);
  w.define_resource(kSpansNotes, ti::kTextInputSpansKind, ti::encode_text_input_spans(crlf_spans));
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kCrlf);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansNotes);

  w.create(kLine);
  size_node(w, kLine, 120.0f, 34.0f);
  w.set(kLine, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.define_resource(kSpansLine, ti::kTextInputSpansKind, ti::encode_text_input_spans(tail_span));
  (void)w.set_str(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kLong);
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansLine);

  const uint32_t kids[] = {kNotes, kLine};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.width = 340.0f, .height = 160.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  auto* notes = dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kNotes));
  NV_CHECK(notes != nullptr);
  const QList<QTextLayout::FormatRange> f0 = notes->document()->findBlockByNumber(0).layout()->formats();
  const QList<QTextLayout::FormatRange> f1 = notes->document()->findBlockByNumber(1).layout()->formats();
  NV_CHECK(f0.size() == 1 && f0[0].start == 0 && f0[0].length == 5);
  NV_CHECK(f1.size() == 1 && f1[0].start == 0 && f1[0].length == 4);
  NV_CHECK(f1[0].format.foreground().color() == QColor(30, 140, 240, 255));

  auto* line = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kLine));
  NV_CHECK(line != nullptr);
  line->setFocus();
  line->setCursorPosition(static_cast<int>(kLong.size()));
  spin();
  const auto is_yellow = [](const QColor& c) { return c.red() > 220 && c.green() > 200 && c.blue() < 60; };
  NV_CHECK(has_pixel_matching(line->grab().toImage(), is_yellow));
  // Stepping cursor slightly left inside the scrolled viewport keeps the highlighted tail visible.
  line->setCursorPosition(static_cast<int>(kLong.size() - 6u));
  spin();
  NV_CHECK(has_pixel_matching(line->grab().toImage(), is_yellow));
  // Jumping cursor back to index 0 scrolls the viewport back to the start (tail scrolls offscreen).
  line->setCursorPosition(0);
  spin();
  NV_CHECK(!has_pixel_matching(line->grab().toImage(), is_yellow));
  widget.hide();

  // Regression (#11): repeated `sync_qt_spans` calls with all-empty clamped spans must NOT loop dirty.
  const ti::TextInputSpan oob_span[1] = {
      ti::TextInputSpan{.start_byte = 50u, .end_byte = 60u, .color_rgba = h::rgba(255u, 0u, 0u, 255u)},
  };
  const auto decoded_oob = ti::decode_text_input_spans(ti::encode_text_input_spans(oob_span));
  NV_CHECK(decoded_oob.has_value());
  nv::text_input_qt::AppliedQtSpans qt_state;
  const QFont font;
  NV_CHECK(!nv::text_input_qt::sync_qt_spans(false, 900u, &*decoded_oob, "hi", font, qt_state));
  NV_CHECK(qt_state.synced && !qt_state.active && qt_state.formats.isEmpty());
  NV_CHECK(!nv::text_input_qt::sync_qt_spans(false, 900u, &*decoded_oob, "hi", font, qt_state));
}

void test_qt_widgets_selection_tracking_and_controlled_gen() {
  constexpr uint32_t kLine = 2u, kNotes = 3u, kQuiet = 4u;
  // "Hi 🚀 code": UTF-8 [0..3) "Hi ", [3..7) "🚀" (u16 [3..5)), [7..8) " ", [8..12) "code" (u16 [6..10)).
  const std::string kSingle = "Hi \xF0\x9F\x9A\x80 code";
  // "Bold 🚀\n漢 code": UTF-8 [0..5) "Bold ", [5..9) "🚀" (u16 [5..7)), [9..10) "\n" (u16 [7..8)),
  // [10..13) "漢" (u16 [8..9)), [13..14) " ", [14..18) "code" (u16 [10..14)).
  const std::string kMulti = "Bold \xF0\x9F\x9A\x80\n\xE6\xBC\xA2 code";

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);

  w.create(kLine);
  size_node(w, kLine, 260.0f, 36.0f);
  (void)w.set_str(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kSingle);
  subscribe(w, kLine, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE});

  w.create(kNotes);
  size_node(w, kNotes, 260.0f, 80.0f);
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kMulti);
  subscribe(w, kNotes, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE});

  w.create(kQuiet);
  size_node(w, kQuiet, 200.0f, 36.0f);
  (void)w.set_str(kQuiet, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "quiet");
  subscribe(w, kQuiet, {NV_TEXT_INPUT_EVENT_CHANGE});

  const uint32_t kids[] = {kLine, kNotes, kQuiet};
  w.set_children(1u, kids);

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
  auto* notes = dynamic_cast<QPlainTextEdit*>(widget.nativeWidgetForNodeId(kNotes));
  auto* quiet = dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(kQuiet));
  NV_CHECK(line != nullptr && notes != nullptr && quiet != nullptr);

  // 1. Controlled `selection_gen` on `QLineEdit`: forward & backward directional + mid-emoji clamp, zero echo.
  app.events.clear();
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 0u);
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 7u);
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 1u);
  flush(host);
  NV_CHECK(line->selectionStart() == 0 && line->selectionLength() == 5 && line->cursorPosition() == 5);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);

  // Backward selection: anchor = byte 12 (u16 10), focus = byte 3 (u16 3).
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 12u);
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 3u);
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 2u);
  flush(host);
  NV_CHECK(line->selectionStart() == 3 && line->selectionLength() == 7 && line->cursorPosition() == 3);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);

  // Mid-emoji byte clamp `(5, 99)` -> `(3, 12)` (u16 3..10).
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 5u);
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 99u);
  w.set(kLine, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 3u);
  flush(host);
  NV_CHECK(line->selectionStart() == 3 && line->selectionLength() == 7 && line->cursorPosition() == 10);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == 0u);

  // 2. User selection on `QLineEdit` emits directional `SelectionChange` in UTF-8 bytes & deduplicates.
  line->setSelection(6, -3);  // anchor u16 6 (byte 8), focus u16 3 (byte 3)
  const auto* l_sel = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(l_sel != nullptr && l_sel->ev.node == kLine);
  NV_CHECK(l_sel->ev.payload[0] == 8u && l_sel->ev.payload[1] == 3u &&
           l_sel->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);
  const size_t l_cnt = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine);
  line->setSelection(6, -3);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kLine) == l_cnt);

  // Non-listening line edit emits zero `SelectionChange`.
  quiet->setSelection(1, 3);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kQuiet) == 0u);

  // 3. User key typing on `QLineEdit` attaches post-edit caret on `Change` payload.
  line->setCursorPosition(10);  // end of "Hi 🚀 code"
  QKeyEvent bang(QEvent::KeyPress, Qt::Key_Exclam, Qt::NoModifier, QStringLiteral("!"));
  QCoreApplication::sendEvent(line, &bang);
  const auto* l_ch = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(l_ch != nullptr && l_ch->ev.node == kLine && l_ch->text == (kSingle + "!"));
  NV_CHECK(l_ch->ev.payload[0] == 13u && l_ch->ev.payload[1] == 13u &&
           l_ch->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);

  // 4. Multiline `QPlainTextEdit`: controlled backward `selection_gen`, user `QTextCursor`, and edit payload.
  app.events.clear();
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 14u);  // u16 10
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 5u);     // u16 5
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 1u);
  flush(host);
  NV_CHECK(notes->textCursor().anchor() == 10 && notes->textCursor().position() == 5);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);

  QTextCursor cur = notes->textCursor();
  cur.setPosition(5, QTextCursor::MoveAnchor);   // byte 5
  cur.setPosition(9, QTextCursor::KeepAnchor);   // u16 9 = byte 13 (after 漢)
  notes->setTextCursor(cur);
  const auto* m_sel = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(m_sel != nullptr && m_sel->ev.node == kNotes);
  NV_CHECK(m_sel->ev.payload[0] == 5u && m_sel->ev.payload[1] == 13u &&
           m_sel->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);

  // Atomic `value` + `value_gen` + `selection_gen` sync.
  app.events.clear();
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "x\xF0\x9F\x9A\x80y");
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, 1u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 1u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 5u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 2u);
  flush(host);
  NV_CHECK(notes->textCursor().anchor() == 1 && notes->textCursor().position() == 3);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);
  widget.hide();
}

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_qt_text_input_spans() {
#if NV_MOD_TEXT_INPUT
  test_qt_widgets_multiline_highlighter_emoji_and_undo_clean();
  test_qt_widgets_single_line_pixels_and_password_suppression();
  test_qt_widgets_crlf_and_overflowing_line_edit();
  test_qt_widgets_selection_tracking_and_controlled_gen();
#endif
}
