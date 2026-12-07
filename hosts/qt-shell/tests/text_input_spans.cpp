// Qt Widgets `nv.res.text_input_spans` tests: single-line `QLineEdit` styled-span rendering
// (`QWidget::grab()` pixel proof), multiline `QPlainTextEdit` `QSyntaxHighlighter` multi-block
// UTF-16 emoji offsets & undo-stack cleanliness, in-place resource updates, password suppression,
// and span clearing.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>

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
namespace ti = nv::text_input;

#if NV_MOD_TEXT_INPUT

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

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_qt_text_input_spans() {
#if NV_MOD_TEXT_INPUT
  test_qt_widgets_multiline_highlighter_emoji_and_undo_clean();
  test_qt_widgets_single_line_pixels_and_password_suppression();
#endif
}
