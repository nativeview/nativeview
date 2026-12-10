// Qt Quick `nv.res.text_input_spans` tests: rendered pixel proof of styled spans, in-place
// resource updates, password suppression, and span clearing on `NvQtQuickTextInputItem`.
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>

#include <QColor>
#include <QInputMethodEvent>
#include <QImage>
#include <QRectF>

#include <algorithm>
#include <cmath>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
namespace ti = nv::text_input;

#if NV_MOD_TEXT_INPUT

bool region_has_pixel(const QImage& img, const QRectF& rect, auto&& pred) {
  const int x0 = std::max(0, static_cast<int>(std::floor(rect.left())));
  const int y0 = std::max(0, static_cast<int>(std::floor(rect.top())));
  const int x1 = std::min(img.width(), static_cast<int>(std::ceil(rect.right())));
  const int y1 = std::min(img.height(), static_cast<int>(std::ceil(rect.bottom())));
  for (int y = y0; y < y1; ++y) {
    for (int x = x0; x < x1; ++x) {
      if (pred(img.pixelColor(x, y))) return true;
    }
  }
  return false;
}

void test_qt_quick_text_input_spans_pixels_and_password() {
  constexpr uint32_t kInput = 2u, kPass = 3u, kSpansRes = 610u;
  const ti::TextInputSpan span[1] = {
      ti::TextInputSpan{
          .start_byte = 0u,
          .end_byte = 10u,
          .color_rgba = h::rgba(220u, 15u, 15u, 255u),
          .background_rgba = h::rgba(255u, 235u, 0u, 255u),
          .font_weight = 700u,
      },
  };

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(span));

  w.create(kInput);
  size_node(w, kInput, 240.0f, 36.0f);
  w.set(kInput, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kInput, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(0, 0, 0));
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "QUICK_SPAN");
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  w.create(kPass);
  size_node(w, kPass, 240.0f, 36.0f);
  w.set(kPass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kPass, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(0, 0, 0));
  w.set_bool(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  (void)w.set_str(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "SECRET_PW!");
  w.set(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  const uint32_t kids[] = {kInput, kPass};
  w.set_children(1u, kids);

  QuickHarness q(QSize(280, 120));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));

  const auto is_yellow = [](const QColor& c) { return c.red() > 210 && c.green() > 190 && c.blue() < 70; };
  const auto is_cyan = [](const QColor& c) { return c.red() < 70 && c.green() > 190 && c.blue() > 210; };

  const QImage img1 = q.grab();
  NV_CHECK(region_has_pixel(img1, item.nodeRect(kInput), is_yellow));
  NV_CHECK(!region_has_pixel(img1, item.nodeRect(kPass), is_yellow));  // password suppresses spans!

  // In-place resource mutation updates the painted highlight color from yellow to cyan.
  const ti::TextInputSpan cyan_span[1] = {
      ti::TextInputSpan{
          .start_byte = 0u,
          .end_byte = 10u,
          .background_rgba = h::rgba(0u, 235u, 255u, 255u),
          .flags = NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE,
      },
  };
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(cyan_span));
  flush(item.host());
  const QImage img2 = q.grab();
  NV_CHECK(!region_has_pixel(img2, item.nodeRect(kInput), is_yellow));
  NV_CHECK(region_has_pixel(img2, item.nodeRect(kInput), is_cyan));

  // Removing spans clears the highlight completely.
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, 0u);
  flush(item.host());
  const QImage img3 = q.grab();
  NV_CHECK(!region_has_pixel(img3, item.nodeRect(kInput), is_cyan));
}

void test_qt_quick_text_input_selection() {
  constexpr uint32_t kInput = 2u;
  // "Hi 🚀 code": [0..3) "Hi ", [3..7) "🚀" (u16 [3..5)), [7..8) " ", [8..12) "code" (u16 [6..10)).
  const std::string kText = "Hi \xF0\x9F\x9A\x80 code";

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kInput);
  size_node(w, kInput, 240.0f, 36.0f);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kText);
  subscribe(w, kInput, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE});
  const uint32_t kids[] = {kInput};
  w.set_children(1u, kids);

  app.on_event = [](ScriptedApp& a, const RecordedEvent& e) {
    if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };

  QuickHarness q(QSize(280, 100));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  spin();

  q.click(q.center(kInput));
  NV_CHECK(item.focusedNodeId() == kInput);

  // 1. Controlled `selection_gen` backward across emoji, zero echo.
  app.events.clear();
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 12u);  // u16 10
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 3u);     // u16 3
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 1u);
  flush(item.host());
  NV_CHECK(item.inputMethodQuery(Qt::ImAnchorPosition).toInt() == 10);
  NV_CHECK(item.inputMethodQuery(Qt::ImCursorPosition).toInt() == 3);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kInput) == 0u);

  // 2. Shift+Right steps over the full surrogate pair ("🚀": u16 3 -> 5, byte 3 -> 7) and emits `SelectionChange`.
  q.key(Qt::Key_Right, QString(), Qt::ShiftModifier);
  NV_CHECK(item.inputMethodQuery(Qt::ImAnchorPosition).toInt() == 10);
  NV_CHECK(item.inputMethodQuery(Qt::ImCursorPosition).toInt() == 5);
  const auto* sel_ev = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(sel_ev != nullptr && sel_ev->ev.node == kInput);
  NV_CHECK(sel_ev->ev.payload[0] == 12u && sel_ev->ev.payload[1] == 7u &&
           sel_ev->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);

  // 3. Typing replaces selected range [7..12) (" code") with "!" and attaches caret [8, 8, 1] on `Change`.
  q.type(QStringLiteral("!"));
  NV_CHECK(item.nodeText(kInput) == "Hi \xF0\x9F\x9A\x80!");
  const auto* ch_ev = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(ch_ev != nullptr && ch_ev->ev.node == kInput && ch_ev->text == "Hi \xF0\x9F\x9A\x80!");
  NV_CHECK(ch_ev->ev.payload[0] == 8u && ch_ev->ev.payload[1] == 8u &&
           ch_ev->ev.payload[2] == NV_TEXT_INPUT_EVENT_SELECTION_PRESENT);
}


/// Edit verdicts that reject an edit while publishing `selection_gen`, programmatic writes
/// re-baselining echo suppression, and IME composition deferring / replaying `selection_gen`.
void test_qt_quick_text_input_verdict_and_ime_selection() {
  constexpr uint32_t kInput = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kInput);
  size_node(w, kInput, 240.0f, 36.0f);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hello");
  subscribe(w, kInput, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE});
  const uint32_t kids[] = {kInput};
  w.set_children(1u, kids);
  uint32_t gen = 0u;
  bool reject = true;
  const auto select = [&w](uint32_t anchor, uint32_t focus, uint32_t g) {
    w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, anchor);
    w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, focus);
    w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, g);
  };
  app.on_event = [&](ScriptedApp& a, const RecordedEvent& e) {
    if (!ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) return;
    if (reject) {
      select(3u, 3u, ++gen);  // keeps `value`, moves the caret
    } else {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };
  QuickHarness q(QSize(280, 100));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  spin();
  q.click(q.center(kInput));
  NV_CHECK(item.focusedNodeId() == kInput);
  const auto caret = [&item] { return item.inputMethodQuery(Qt::ImCursorPosition).toInt(); };
  const auto anchor = [&item] { return item.inputMethodQuery(Qt::ImAnchorPosition).toInt(); };
  const auto sel_changes = [&app] {
    return app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kInput);
  };

  // The user clears the field; the app rejects it and moves the caret in the same frame.
  q.key(Qt::Key_Home, QString(), Qt::NoModifier);
  q.key(Qt::Key_End, QString(), Qt::ShiftModifier);
  app.events.clear();
  q.key(Qt::Key_Backspace);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE) != nullptr &&
           app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text.empty());
  NV_CHECK(item.nodeText(kInput) == "hello");
  NV_CHECK(anchor() == 3 && caret() == 3);
  NV_CHECK(sel_changes() == 0u);

  // Programmatic write moves the caret to the end; moving back to the previous offset is reported.
  reject = false;
  q.key(Qt::Key_Left);
  NV_CHECK(caret() == 2 && sel_changes() == 1u);
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "xyz");
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, 1u);
  flush(item.host());
  NV_CHECK(item.nodeText(kInput) == "xyz" && caret() == 3);
  app.events.clear();
  q.key(Qt::Key_Left);
  NV_CHECK(caret() == 2 && sel_changes() == 1u);

  // IME cancel replays a `selection_gen` published mid-composition; a commit supersedes it.
  QInputMethodEvent preedit(QStringLiteral("ni"), {});
  QCoreApplication::sendEvent(&item, &preedit);
  select(0u, 0u, ++gen);
  flush(item.host());
  NV_CHECK(caret() == 2);
  QInputMethodEvent cancel(QString(), {});
  QCoreApplication::sendEvent(&item, &cancel);
  NV_CHECK(caret() == 0 && anchor() == 0);

  QCoreApplication::sendEvent(&item, &preedit);
  select(3u, 3u, ++gen);
  flush(item.host());
  QInputMethodEvent commit;
  commit.setCommitString(QString::fromUtf8("\xE4\xBD\xA0"));
  QCoreApplication::sendEvent(&item, &commit);
  NV_CHECK(item.nodeText(kInput) == "\xE4\xBD\xA0xyz" && caret() == 1);
  flush(item.host());
  NV_CHECK(caret() == 1);
}

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_qt_quick_text_input_spans() {
#if NV_MOD_TEXT_INPUT
  test_qt_quick_text_input_spans_pixels_and_password();
  test_qt_quick_text_input_selection();
  test_qt_quick_text_input_verdict_and_ime_selection();
#endif
}
