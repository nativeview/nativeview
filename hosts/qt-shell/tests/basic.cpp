// Core Qt Widgets host suite: the built-in counter app mirrored into retained widgets,
// `QFontMetrics` / `QTextLayout` measurement feeding layout (and a custom measurer), O(changed)
// reconciliation, mouse / keyboard / simulated press dispatch, outbound events, props, live
// resize, `cdylib` loading errors, state- and focus-preserving hot reload, app-state files, app
// switches, and queued wakes that never outlive the host.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#include <nv/host/demo_counter_app.hpp>

#include <QKeyEvent>
#include <QLineEdit>

#include <nv/host/testing/scratch_dir.hpp>

#include <filesystem>
#include <limits>
#include <memory>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
using nv::host::demo::CounterApp;
namespace host = nv::host;

constexpr float kInf = std::numeric_limits<float>::infinity();

NvQtNodeWidget* frame(NvQtWidget& w, uint32_t id) { return dynamic_cast<NvQtNodeWidget*>(w.nativeWidgetForNodeId(id)); }

std::string text_of(NvQtWidget& w, uint32_t id) {
  const NvQtNodeWidget* f = frame(w, id);
  return f != nullptr ? f->text().toStdString() : std::string("<none>");
}

void test_counter_widgets_measurement_and_events() {
  NvQtWidget widget(QtHostConfig{.surface_id = 7u, .width = 480.0f, .height = 360.0f});
  QtHost& host = widget.host();
  NV_CHECK(!host.is_loaded() && widget.viewCount() == 0u && host.surface_id() == 7u);
  NV_CHECK(widget.width() == 480 && widget.height() == 360);

  const auto m_single = [](std::string_view sv, float size, uint16_t weight, float max_w,
                           uint8_t ws = NV_WHITE_SPACE_NORMAL, uint8_t wb = NV_WORD_BREAK_NORMAL,
                           uint8_t ow = NV_OVERFLOW_WRAP_NORMAL) {
    NvTextRun run = host::make_text_run(0u, static_cast<uint32_t>(sv.size()), size, weight);
    NvTextParagraphView pv = host::make_single_run_paragraph(sv, &run);
    pv.white_space = ws;
    pv.word_break = wb;
    pv.overflow_wrap = ow;
    return measure_paragraph(pv, max_w);
  };
  // QTextLayout measurement: monotonic in size and weight, wraps under a width constraint.
  const NvIntrinsicSize small = m_single("Hello NV", 16.0f, 400u, kInf);
  const NvIntrinsicSize big = m_single("Hello NV", 32.0f, 400u, kInf);
  const NvIntrinsicSize bold = m_single("Hello NV", 16.0f, 800u, kInf);
  const NvIntrinsicSize wrapped = m_single("Hello NV wrapping text", 16.0f, 400u, 40.0f);
  NV_CHECK(small.width > 0.0f && small.height > 0.0f);
  NV_CHECK(big.width > small.width * 1.5f && big.height > small.height);
  NV_CHECK(bold.width >= small.width);
  const float wrapping = m_single("wrapping", 16.0f, 400u, kInf).width;
  NV_CHECK(wrapping > 41.0f && wrapped.width == wrapping && wrapped.height > small.height * 1.5f);
  NV_CHECK(m_single("Hello NV wrapping text", 16.0f, 400u, 0.0f).width == wrapping);
  NV_CHECK(m_single("Hello NV wrapping text", 16.0f, 400u, 0.0f, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL,
                     NV_OVERFLOW_WRAP_ANYWHERE)
                .width < wrapping);
  NV_CHECK(m_single("Hello NV wrapping text", 16.0f, 400u, 40.0f, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_BREAK_ALL)
                .width <= 41.0f);
  NV_CHECK(m_single("", 16.0f, 400u, kInf).width == 0.0f);
  NV_CHECK(m_single("a\nb", 16.0f, 400u, kInf).height > small.height * 1.5f);
  NV_CHECK(m_single("Hello", 16.0f, 400u, std::nanf("")).width == m_single("Hello", 16.0f, 400u, kInf).width);

  std::vector<int64_t> counts;
  host.set_event_callback([&counts](NvEventBatch batch) {
    for (const NvEvent& ev : host::batch_events(batch)) {
      if (host::is_custom_event(ev) && host::event_custom_name(ev, batch) == CounterApp::kCountEventName) {
        host::BinReader r(host::event_custom_data(ev, batch));
        const int64_t v = r.read_i64();
        if (r.ok()) counts.push_back(v);
      }
    }
  });

  NV_CHECK(host.attach_interface(&CounterApp::get_interface));
  NV_CHECK(host.is_loaded() && widget.viewCount() == 5u);
  NvQtNodeWidget* column = frame(widget, CounterApp::kColumn);
  NvQtNodeWidget* title = frame(widget, CounterApp::kTitle);
  NvQtNodeWidget* inc = frame(widget, CounterApp::kIncrement);
  NvQtNodeWidget* count = frame(widget, CounterApp::kCount);
  NvQtNodeWidget* reset = frame(widget, CounterApp::kReset);
  NV_CHECK(column && title && inc && count && reset);
  NV_CHECK(column->parentWidget() == widget.contentRootWidget());
  NV_CHECK(title->parentWidget() == column && count->parentWidget() == column);
  NV_CHECK(title->content() == NodeContent::Text && text_of(widget, CounterApp::kTitle) == "NV native host");
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 0");
  NV_CHECK(widget.nativeWidgetForNodeId(1u) == &widget && widget.nativeWidgetForNodeId(99u) == nullptr);
  NV_CHECK(widget.nodeIdForNativeWidget(inc) == CounterApp::kIncrement && widget.nodeIdForNativeWidget(&widget) == 0u);

  // Children stacked in scene order (paint order: later siblings on top).
  std::vector<QWidget*> stack;
  for (QObject* o : column->children()) {
    if (auto* w = qobject_cast<QWidget*>(o); w != nullptr && w->property(kNodeIdProperty).isValid()) stack.push_back(w);
  }
  NV_CHECK((stack == std::vector<QWidget*>{title, inc, count, reset}));

  // The runtime laid out text with this host's measurer: the title is exactly its measured size.
  const NvIntrinsicSize title_size = m_single("NV native host", 22.0f, 400u, kInf);
  NV_CHECK(approx(title->width(), title_size.width, 1.0) && approx(title->height(), title_size.height, 1.0));
  NV_CHECK(column->width() == 480 && column->height() > reset->y() + reset->height());
  NV_CHECK(title->x() == 24 && title->y() == 24);  // column padding
  NV_CHECK(count->x() == 24 && count->y() > title->y() + 40);

  // Visuals: column background; buttons: background, radius, white inherited text, padded content box.
  NV_CHECK(column->visual().background == QColor(248, 250, 252));
  NV_CHECK(inc->visual().background == QColor(37, 99, 235) && inc->visual().radius == 8.0);
  NV_CHECK(inc->text_style().color == QColor(255, 255, 255) && inc->text_style().font.pixelSize() == 16);
  NV_CHECK(inc->content_box() == QRectF(16.0, 0.0, inc->width() - 32.0, 40.0) && inc->height() == 40);
  NV_CHECK(title->text_style().color == QColor(15, 23, 42) && title->text_style().font.pixelSize() == 22);
  // Painted pixels: the button's fill inside its rounded box, the column behind it.
  widget.show();
  const QImage img = render(&widget);
  const QPoint edge = inc->mapTo(&widget, QPoint(3, 20));
  const QPoint corner = inc->mapTo(&widget, QPoint(0, 0));
  NV_CHECK(same_rgb(pixel(img, edge.x(), edge.y()), 37, 99, 235));
  NV_CHECK(same_rgb(pixel(img, 470, column->height() - 5), 248, 250, 252));
  NV_CHECK(same_rgb(pixel(img, corner.x(), corner.y()), 248, 250, 252, 40));  // rounded corner cut

  // Semantics: buttons are activatable + focusable, the title a heading.
  const auto inc_sem = widget.accessibilityInfoForNodeId(CounterApp::kIncrement);
  NV_CHECK(inc_sem && inc_sem->label == "Increment" && inc_sem->role == QAccessible::Button);
  NV_CHECK(inc_sem->activatable && inc_sem->focusable && !inc_sem->disabled);
  NV_CHECK(widget.accessibilityInfoForNodeId(CounterApp::kTitle)->role == QAccessible::Heading);
  NV_CHECK(inc->focusPolicy() == Qt::StrongFocus && title->focusPolicy() == Qt::NoFocus);
  NV_CHECK(inc->cursor().shape() == Qt::PointingHandCursor);

  // Mouse click -> Press -> app -> new frame: only the changed label is reconciled.
  const uint64_t before = widget.reconcileUpdateCount();
  click(inc, QPointF(4.0, 4.0));
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 1");
  NV_CHECK(frame(widget, CounterApp::kCount) == count);  // retained, not recreated
  const uint64_t delta = widget.reconcileUpdateCount() - before;
  NV_CHECK(delta >= 1u && delta <= 3u);
  // A click on the (unsubscribed) title or released outside the button does nothing.
  click(title, QPointF(2.0, 2.0));
  {
    QMouseEvent press(QEvent::MouseButtonPress, QPointF(2, 2), inc->mapToGlobal(QPointF(2, 2)), Qt::LeftButton,
                      Qt::LeftButton, Qt::NoModifier);
    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(-5, -5), inc->mapToGlobal(QPointF(-5, -5)),
                        Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    QApplication::sendEvent(inc, &press);
    QApplication::sendEvent(inc, &release);
  }
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 1");
  // Keyboard activation (Space / Enter) of a focusable button.
  QKeyEvent space(QEvent::KeyPress, Qt::Key_Space, Qt::NoModifier, QStringLiteral(" "));
  QApplication::sendEvent(inc, &space);
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 2");
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(!host.simulate_press(CounterApp::kTitle));  // not subscribed: no change
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 3");
  NV_CHECK((counts == std::vector<int64_t>{1, 2, 3}));
  NV_CHECK(host.pump() == 0u);  // idle frame: nothing to reconcile

  // Component props.
  const std::string retitle = "Retitled";
  NvMapEntry prop{};
  prop.key = NvStrSlice{reinterpret_cast<const uint8_t*>("title"), 5u};
  prop.value.tag = NV_VAL_STR;
  prop.value.data.str_val = NvStrSlice{reinterpret_cast<const uint8_t*>(retitle.data()), retitle.size()};
  NV_CHECK(host.apply_props(std::span<const NvMapEntry>(&prop, 1u)));
  NV_CHECK(text_of(widget, CounterApp::kTitle) == "Retitled");
  const uint8_t bogus_patch[] = {1, 2, 3};
  NV_CHECK(!host.apply_hot_patch(bogus_patch));  // no templates: a no-op
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 3");

  // Live resize relayouts retained widgets in place.
  widget.resize(600, 300);
  NV_CHECK(column->width() == 600 && frame(widget, CounterApp::kColumn) == column);
  NV_CHECK(host.config().width == 600.0f && widget.sizeHint() == QSize(600, 300));
  widget.hide();
}

struct QtMeasureSpec {
  std::string_view font_family{};
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  uint8_t font_style = NV_FONT_STYLE_NORMAL;
  float letter_spacing = 0.0f;
  float line_height = 0.0f;
  uint8_t line_height_unit = NV_LINE_HEIGHT_AUTO;
  uint8_t white_space = NV_WHITE_SPACE_NORMAL;
  uint8_t word_break = NV_WORD_BREAK_NORMAL;
  uint8_t overflow_wrap = NV_OVERFLOW_WRAP_NORMAL;
  uint32_t max_lines = 0u;
};

NvIntrinsicSize qt_measure(std::string_view sv, const QtMeasureSpec& spec, float max_w) {
  NvTextRun run = host::make_text_run(0u, static_cast<uint32_t>(sv.size()), spec.font_size, spec.font_weight);
  run.font_style = spec.font_style;
  run.letter_spacing = spec.letter_spacing;
  run.line_height = spec.line_height;
  run.line_height_unit = spec.line_height_unit;
  run.font_family_len = static_cast<uint32_t>(spec.font_family.size());
  NvTextParagraphView pv = host::make_single_run_paragraph(sv, &run, spec.font_family);
  pv.white_space = spec.white_space;
  pv.word_break = spec.word_break;
  pv.overflow_wrap = spec.overflow_wrap;
  pv.max_lines = spec.max_lines;
  return measure_paragraph(pv, max_w);
}

// The measurer lays text out with exactly the font and paragraph metrics the label paints.
void test_measurer_typography_matches_paint() {
  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 200.0f});
  const QtMeasureSpec base{};
  constexpr std::string_view kNarrow = "iiiiiiiiiiiiiiii";
  QtMeasureSpec mono = base;
  mono.font_family = "NoSuchFontNv, monospace";
  NV_CHECK(qt_measure(kNarrow, mono, kInf).width > qt_measure(kNarrow, base, kInf).width * 1.5f);
  {
    NvTextRun r = host::make_text_run(0u, static_cast<uint32_t>(kNarrow.size()), 16.0f, 400u);
    r.font_family_len = static_cast<uint32_t>(mono.font_family.size());
    NvTextParagraphView pv = host::make_single_run_paragraph(kNarrow, &r, mono.font_family);
    NV_CHECK(text_style(pv, r).font.families().size() == 2);  // trimmed, split list (not one bogus name)
  }
  QtMeasureSpec spaced = base;
  spaced.letter_spacing = 3.0f;
  NV_CHECK(qt_measure(kNarrow, spaced, kInf).width > qt_measure(kNarrow, base, kInf).width + 30.0f);
  const std::string_view sentence = "Hello wrapping text that is long";
  const NvIntrinsicSize one_line = qt_measure(sentence, base, kInf);
  QtMeasureSpec nowrap = base;
  nowrap.white_space = NV_WHITE_SPACE_NO_WRAP;
  NV_CHECK(qt_measure(sentence, nowrap, 60.0f).height == one_line.height);
  const NvIntrinsicSize min_content = qt_measure(sentence, base, 0.0f);  // 0 wraps, it is not "unbounded"
  NV_CHECK(min_content.width < one_line.width && min_content.height > one_line.height);
  constexpr std::string_view kPhrase = "considerably long";
  const NvIntrinsicSize phrase_full = qt_measure(kPhrase, base, kInf);
  const float word_w = qt_measure("considerably", base, kInf).width;
  const NvIntrinsicSize mc_word = qt_measure(kPhrase, base, 0.0f);
  QtMeasureSpec break_word = base;
  break_word.overflow_wrap = NV_OVERFLOW_WRAP_BREAK_WORD;
  const NvIntrinsicSize mc_break_word = qt_measure(kPhrase, break_word, 0.0f);
  QtMeasureSpec anywhere = base;
  anywhere.overflow_wrap = NV_OVERFLOW_WRAP_ANYWHERE;
  const NvIntrinsicSize mc_anywhere = qt_measure(kPhrase, anywhere, 0.0f);
  QtMeasureSpec word_break_word = base;
  word_break_word.word_break = NV_WORD_BREAK_BREAK_WORD;
  const NvIntrinsicSize mc_wb_word = qt_measure(kPhrase, word_break_word, 0.0f);
  QtMeasureSpec break_all = base;
  break_all.word_break = NV_WORD_BREAK_BREAK_ALL;
  const NvIntrinsicSize mc_break_all = qt_measure(kPhrase, break_all, 0.0f);
  QtMeasureSpec pre = base;
  pre.white_space = NV_WHITE_SPACE_PRE;
  NV_CHECK(approx(mc_word.width, word_w, 1.0) && mc_word.height > phrase_full.height);
  NV_CHECK(approx(mc_break_word.width, word_w, 1.0) && mc_break_word.height > phrase_full.height);
  NV_CHECK(qt_measure("considerably", break_word, 30.0f).width < word_w);  // paint/layout still emergency-breaks
  NV_CHECK(mc_anywhere.width > 0.0f && mc_anywhere.width < word_w);
  NV_CHECK(mc_wb_word.width > 0.0f && mc_wb_word.width < word_w);
  NV_CHECK(mc_break_all.width > 0.0f && mc_break_all.width < word_w);
  NV_CHECK(qt_measure(kPhrase, nowrap, 0.0f).width == phrase_full.width &&
            qt_measure(kPhrase, nowrap, 0.0f).height == phrase_full.height);
  NV_CHECK(qt_measure(kPhrase, pre, 0.0f).width == phrase_full.width &&
            qt_measure(kPhrase, pre, 0.0f).height == phrase_full.height);
  QtMeasureSpec tall = base;
  tall.line_height = 250.0f;
  tall.line_height_unit = NV_LINE_HEIGHT_PERCENT;  // 40px line boxes
  NV_CHECK(approx(qt_measure("a\nb", tall, kInf).height, 80.0, 1.0));
  tall.max_lines = 1u;
  NV_CHECK(approx(qt_measure(sentence, tall, 60.0f).height, 40.0, 1.0));

  // Painted (`host::TextStyle`) and measured (`NvTextParagraphView` + `NvTextRun`) map to one Qt style.
  host::TextStyle painted;
  painted.font_size = 18.0f;
  painted.font_weight = 700u;
  painted.font_style = NV_FONT_STYLE_ITALIC;
  painted.font_family = "Courier, monospace";
  painted.letter_spacing = 1.5f;
  painted.line_height = host::LengthValue{NV_LENGTH_PERCENT, 150.0f};
  painted.white_space = NV_WHITE_SPACE_PRE;
  painted.max_lines = 3u;
  NvTextRun run = host::make_text_run(0u, 1u, 18.0f, 700u);
  run.font_style = NV_FONT_STYLE_ITALIC;
  run.font_family_len = static_cast<uint32_t>(painted.font_family.size());
  run.letter_spacing = 1.5f;
  run.line_height = 150.0f;
  run.line_height_unit = NV_LINE_HEIGHT_PERCENT;
  NvTextParagraphView pv = host::make_single_run_paragraph("x", &run, painted.font_family);
  pv.white_space = NV_WHITE_SPACE_PRE;
  pv.max_lines = 3u;
  const QtTextStyle p = text_style(painted);
  const QtTextStyle m = text_style(pv, run);
  NV_CHECK(p.font == m.font && p.wrap == m.wrap && m.wrap == nv::host::TextWrap::None && p.max_lines == m.max_lines);
  NV_CHECK(approx(p.line_height, 27.0, 0.01) && p.line_height == m.line_height);

  // Multi-run hit-testing resolves owning run NodeIds, skips HIDDEN runs, and misses trailing whitespace.
  {
    const std::string_view multi = "Hello hidden World";
    NvTextRun runs[3] = {
        host::make_text_run(0u, 6u, 16.0f, 400u),
        host::make_text_run(6u, 7u, 16.0f, 400u),
        host::make_text_run(13u, 5u, 16.0f, 700u),
    };
    runs[0].node_id = 10u;
    runs[1].node_id = 11u;
    runs[1].run_flags = NV_TEXT_RUN_FLAG_HIDDEN;
    runs[2].node_id = 12u;
    NvTextParagraphView mpv{};
    mpv.text = NvStrSlice{reinterpret_cast<const uint8_t*>(multi.data()), multi.size()};
    mpv.runs = runs;
    mpv.run_count = 3u;
    const NvIntrinsicSize sz = measure_paragraph(mpv, 400.0f);
    NV_CHECK(sz.width > 0.0f && sz.height > 0.0f);
    const float mid_y = sz.height * 0.5f;
    NV_CHECK(hit_test_paragraph(mpv, 400.0f, 4.0f, mid_y) == 10u);
    NV_CHECK(hit_test_paragraph(mpv, 400.0f, sz.width * 0.5f, mid_y) == 0u);  // HIDDEN run
    NV_CHECK(hit_test_paragraph(mpv, 400.0f, sz.width - 4.0f, mid_y) == 12u);
    NV_CHECK(hit_test_paragraph(mpv, 400.0f, sz.width + 40.0f, mid_y) == 0u);  // trailing whitespace
  }
}

void test_custom_measurer_and_surface_id() {
  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 200.0f});
  QtHost& host = widget.host();
  int calls = 0;
  host.set_paragraph_measurer([&calls](const NvTextParagraphView& pv, float) {
    ++calls;
    return NvIntrinsicSize{static_cast<float>(pv.text.len) * 10.0f, 17.0f};
  });
  ScriptedApp app;
  app.w.create(1u);
  text_node(app.w, 2u, "abcd");
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  QWidget* t = widget.nativeWidgetForNodeId(2u);
  NV_CHECK(calls > 0 && t->height() == 17);
  host.set_paragraph_measurer({});  // back to QTextLayout: relayouts
  NV_CHECK(approx(t->height(), qt_measure("abcd", QtMeasureSpec{}, kInf).height, 1.0));

  // A new surface id recreates the session: the app and its views are dropped.
  host.set_surface_id(9u);
  NV_CHECK(host.surface_id() == 9u && !host.is_loaded() && widget.viewCount() == 0u);
  // The old app instance is destroyed with its session; a new app mounts into the fresh replica.
  NV_CHECK(app.destroys == 1u);
  ScriptedApp next;
  next.w.create(1u);
  text_node(next.w, 2u, "again");
  next.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(next.creates == 1u && widget.viewCount() == 1u);
  NV_CHECK(dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(2u))->text() == "again");
}

void test_modules_hot_reload_and_state() {
  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  nv::host::ModuleError err = nv::host::ModuleError::None;
  std::string msg;
  NV_CHECK(!host.load_dylib("", &err, &msg) && err == nv::host::ModuleError::Open);
  NV_CHECK(!host.load_dylib("/nonexistent/libnope.so", &err, &msg) && err == nv::host::ModuleError::Open);
  NV_CHECK(!host.load_dylib(NV_TEST_NO_ENTRY_MODULE, &err, &msg) && err == nv::host::ModuleError::MissingEntry);
  NV_CHECK(!host.load_dylib(NV_TEST_NO_SURFACE_MODULE, &err, &msg) &&
            err == nv::host::ModuleError::MissingSurface);
  NV_CHECK(!host.load_dylib(NV_TEST_PARTIAL_SURFACE_MODULE, &err, &msg) &&
            err == nv::host::ModuleError::MissingSurface);
  NV_CHECK(!host.is_loaded() && widget.viewCount() == 0u);

  // The dev loop: one app path, rebuilt in place between reloads.
  const nv::host::testing::ScratchDir dir("nv-qt-app");
  const std::string app_path = dir.file("app" + std::filesystem::path(NV_TEST_COUNTER_MODULE).extension().string());
  const auto build = [&](const char* fixture) {
    std::filesystem::copy_file(fixture, app_path, std::filesystem::copy_options::overwrite_existing);
  };
  build(NV_TEST_COUNTER_MODULE);
  NV_CHECK(host.load_dylib(app_path, &err, &msg));
  NV_CHECK(host.is_loaded() && widget.viewCount() == 5u);
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 2");

  // Focus a button, then hot reload: state carries over (`NvDevApi`), views and focus survive.
  widget.show();
  widget.activateWindow();
  NvQtNodeWidget* inc = frame(widget, CounterApp::kIncrement);
  inc->setFocus(Qt::OtherFocusReason);
  spin();
  NV_CHECK(inc->hasFocus());
  NV_CHECK(!host.reload_dylib(NV_TEST_NO_SURFACE_MODULE, &err, &msg));  // a failed reload keeps the app
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 3");
  // Reloading the rebuilt file runs its NEW code (a press counts 2) and carries the state.
  build(NV_TEST_COUNTER_DOUBLE_MODULE);
  NV_CHECK(host.reload_dylib(app_path, &err, &msg));
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 3");
  NV_CHECK(widget.viewCount() == 5u && frame(widget, CounterApp::kIncrement) == inc && inc->hasFocus());
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 5");
  widget.hide();

  // App-state file (runtime `StateFile`): save, mutate, restore; a newer file / missing file
  // refuse; clearing is a cold start.
  const std::string path = dir.file("state.nvstate");
  NV_CHECK(host.save_state(path, 4u));
  NV_CHECK(host.simulate_press(CounterApp::kReset));
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 0");
  NV_CHECK(!host.restore_state(path, 3u));  // written by a newer schema: refused, kept
  NV_CHECK(!host.restore_state(path + ".missing", 4u));
  NV_CHECK(host.restore_state(path, 4u));
  NV_CHECK(text_of(widget, CounterApp::kCount) == "Count: 5");
  NV_CHECK(host.clear_state(path) && !std::filesystem::exists(path) && !host.restore_state(path, 4u));
  NV_CHECK(host.clear_state(path));  // already gone: still a cold start

  // Switching apps: views of nodes the new app does not have are dropped; a reused id keeps its
  // view only when its native kind matches.
  ScriptedApp app;
  app.w.create(1u);
  text_node(app.w, 2u, "scripted");
  app.w.create(3u);
  app.w.set_bool(3u, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, false);
  (void)app.w.set_str(3u, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "v");
  const uint32_t kids[] = {2u, 3u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(widget.viewCount() == 2u && text_of(widget, 2u) == "scripted");
#if NV_MOD_TEXT_INPUT
  NV_CHECK(dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(3u)) != nullptr);  // title -> input: recreated
#else
  NV_CHECK(dynamic_cast<QLineEdit*>(widget.nativeWidgetForNodeId(3u)) == nullptr);
#endif
  NV_CHECK(widget.nativeWidgetForNodeId(CounterApp::kCount) == nullptr);
  NV_CHECK(widget.nativeWidgetForNodeId(2u)->parentWidget() == widget.contentRootWidget());
  spin();  // deferred deletes of the dropped widgets
}

uint64_t frame_id(QtHost& host) {
  NvRuntimeMetrics m{};
  NV_CHECK(host.session().runtime().metrics(&m) == NV_RUNTIME_OK);
  return m.frame_id;
}

void test_queued_wakes_never_outlive_the_host() {
  // Wakes are queued to the UI thread (never run inline) and dropped once the host is gone.
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(2u);
  app.w.attach(2u, NV_TABLE_SCROLL_DESC);
  size_node(app.w, 2u, 100.0f, 50.0f);
  app.w.create(3u);
  size_node(app.w, 3u, 100.0f, 400.0f);
  const uint32_t inner[] = {3u};
  app.w.set_children(2u, inner);
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
  {
    auto widget = std::make_unique<NvQtWidget>();
    NV_CHECK(widget->host().attach_interface(&ScriptedApp::get_interface));
    // A runtime scroll wakes the host: the offset is published by the queued pump, not inline.
    const auto moved = widget->host().scroll_by(2u, 0.0f, 30.0f);
    NV_CHECK(moved && approx(moved->y(), 30.0, 0.01));
    const uint64_t frames = frame_id(widget->host());
    spin();
    NV_CHECK(frame_id(widget->host()) > frames);
    // Another wake queued, then the host dies before it runs: the queued call is dropped.
    NV_CHECK(widget->host().scroll_by(2u, 0.0f, 10.0f).has_value());
    widget.reset();
    spin();  // ASan / UBSan: no use after free
  }
  NV_CHECK(app.creates == 1u && app.destroys == 1u);
}

void test_live_kitchen_sink_if_configured() {
  const char* path = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (path == nullptr || *path == '\0') return;
  NvQtWidget widget(QtHostConfig{.surface_id = 1u, .width = 1280.0f, .height = 800.0f});
  QtHost& host = widget.host();
  nv::host::ModuleError err = nv::host::ModuleError::None;
  std::string msg;
  NV_CHECK(host.load_dylib(path, &err, &msg) && err == nv::host::ModuleError::None);
  NV_CHECK(host.is_loaded() && widget.viewCount() > 10u);

  // Text views: leaves painting text (a `Text` with interpolated children wrapper is a View whose
  // runs are child leaves, so no frame both paints text and holds node children).
  const auto labels = [&] {
    std::vector<NvQtNodeWidget*> out;
    const auto walk = [&](auto& self, QObject* o) -> void {
      if (auto* f = dynamic_cast<NvQtNodeWidget*>(o); f != nullptr && f->content() == NodeContent::Text) out.push_back(f);
      for (QObject* c : o->children()) self(self, c);
    };
    walk(walk, &widget);
    return out;
  };
  const auto has_node_children = [](const QWidget* w) {
    for (const QObject* c : w->children()) {
      if (c->property(kNodeIdProperty).isValid()) return true;
    }
    return false;
  };
  const auto find_label = [&](std::string_view text) -> NvQtNodeWidget* {
    for (NvQtNodeWidget* f : labels()) {
      if (f->text().toStdString() == text) return f;
    }
    return nullptr;
  };
  // The nearest ancestor node (or the label itself) with a press action.
  const auto pressable = [&](QWidget* w) -> uint32_t {
    for (; w != nullptr && w != &widget; w = w->parentWidget()) {
      const uint32_t id = widget.nodeIdForNativeWidget(w);
      if (id != 0u && widget.accessibilityInfoForNodeId(id)->activatable) return id;
    }
    return 0u;
  };

  NV_CHECK(find_label("NV Kitchen Sink") != nullptr && find_label("Count: 0") != nullptr);
  size_t measured = 0u;
  for (NvQtNodeWidget* l : labels()) {
    NV_CHECK(!has_node_children(l));  // leaves only
    if (!l->isVisibleTo(&widget) || l->text().isEmpty()) continue;
    NV_CHECK(l->width() > 0 && l->height() >= 10);  // measured layout
    ++measured;
  }
  NV_CHECK(measured > 10u);
  const uint32_t inc = pressable(find_label("Increment +"));
  const uint32_t reset = pressable(find_label("Reset"));
  NV_CHECK(inc != 0u && reset != 0u && inc != reset);
  click(widget.nativeWidgetForNodeId(inc), QPointF(3.0, 3.0));  // a real click on the pressable node
  NV_CHECK(find_label("Count: 1") != nullptr);
  NV_CHECK(host.simulate_press(inc) && find_label("Count: 2") != nullptr);
  NV_CHECK(host.simulate_press(reset) && find_label("Count: 0") != nullptr);
  for (int i = 0; i < 3; ++i) NV_CHECK(host.simulate_press(inc));
  NV_CHECK(find_label("Count: 3") != nullptr);

  const size_t views = widget.viewCount();
  NvQtNodeWidget* count = find_label("Count: 3");
  NV_CHECK(host.reload_dylib(path, &err, &msg));
  NV_CHECK(find_label("Count: 3") == count && widget.viewCount() == views);  // state + views kept
  spin();
}

}  // namespace

void nv_test_qt_input_and_scroll(); void nv_test_qt_widget_top_layer(); void nv_test_qt_shadows();
void nv_test_qt_a11y_and_media(); void nv_test_qt_canvas_and_pair(); void nv_test_qt_svg();
void nv_test_qt_window_manager(); void nv_test_qt_desktop_menu();

/// `QObject::children()` is a live list: walks that unparent children must snapshot it.
void test_containers_release_every_child() {
  namespace h = nv::host;
  constexpr uint32_t kP = 2u, kQ = 3u;
  const uint32_t p_kids[] = {4u, 5u, 6u};
  const uint32_t q_kids[] = {7u, 8u, 9u};
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  for (uint32_t id = kP; id <= 9u; ++id) {
    w.create(id);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(20.0f));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(20.0f));
    w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  }
  w.set_children(kP, p_kids);
  w.set_children(kQ, q_kids);
  const uint32_t top[] = {kP, kQ};
  w.set_children(1u, top);
  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 200.0f});
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();
  QWidget* const p_widget = widget.nativeWidgetForNodeId(kP);
  for (const uint32_t id : p_kids) NV_CHECK(widget.nativeWidgetForNodeId(id)->parentWidget() == p_widget);

  // Frame 2: drop P's children & remove Q while Q's children move to root (must snapshot QObject::children()).
  w.set_children(kP, std::span<const uint32_t>());
  w.remove(kQ);
  const uint32_t moved[] = {kP, 7u, 8u, 9u};
  w.set_children(1u, moved);
  flush(widget.host());
  spin();
  for (const uint32_t id : p_kids) {
    const QWidget* kid = widget.nativeWidgetForNodeId(id);
    NV_CHECK(kid == nullptr || (kid->parentWidget() != p_widget && !kid->isVisible()));
  }
  for (const uint32_t id : q_kids) {
    const QWidget* kid = widget.nativeWidgetForNodeId(id);
    NV_CHECK(kid != nullptr && kid->parentWidget() == widget.contentRootWidget() && kid->isVisible());
  }
  // Frame 3: re-attach & touch every child (a widget deleted under a live view would fault under ASan).
  w.set_children(kP, p_kids);
  for (uint32_t id = 4u; id <= 9u; ++id) w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  flush(widget.host());
  spin();
  for (const uint32_t id : p_kids) NV_CHECK(widget.nativeWidgetForNodeId(id)->parentWidget() == p_widget);
  for (const uint32_t id : q_kids) NV_CHECK(widget.nativeWidgetForNodeId(id)->isVisible());
}

void test_shadow_alignment_and_fast_paths() {
  namespace h = nv::host;
  NodePaint np;
  np.visual.shadows = {{300.0f, 300.0f, 100.0f, 40.0f, h::rgba(0, 0, 0, 0), false},
                       {2.0f, 5.0f, 0.0f, 0.0f, h::rgba(0, 0, 0, 255), false}};
  NV_CHECK(np.paints_only_background() && outer_shadow_margins(np.visual.shadows) == QMarginsF(0.0, 0.0, 2.0, 5.0));
  np.visual.shadows.push_back({0.0f, 0.0f, 4.0f, 0.0f, h::rgba(0, 0, 0, 255), true});
  NV_CHECK(!np.paints_only_background());
  const ShadowCanvas frac = shadow_canvas(QSizeF(10.1, 10.1), 1.0);
  NV_CHECK(frac.logical_rect(QPointF(2.0, 3.0)) == QRectF(2.0, 3.0, 11.0, 11.0));
  const ShadowCanvas clamped = shadow_canvas(QSizeF(100000.0, 10.0), 1.0);
  const QRectF cr = clamped.logical_rect(QPointF());
  NV_CHECK(std::abs(cr.width() * clamped.scale - clamped.image.width()) < 1e-6 &&
           std::abs(cr.height() * clamped.scale - clamped.image.height()) < 1e-6);
}

void nv_test_qt_direct_modules();
void nv_test_qt_text_input_spans();
void nv_test_qt_components();
void nv_test_qt_button();
void nv_test_qt_toggle_progress();
void nv_test_qt_checkbox_slider();
void nv_test_qt_select_date_picker();
void nv_test_qt_conformance();

int main(int argc, char** argv) {
  QApplication qapp(argc, argv);
  if (argc > 1) {
    if (argc == 3 && std::string_view(argv[1]) == "--only") {
      const std::string_view only(argv[2]);
      if (only == "canvas") { nv_test_qt_canvas_and_pair(); std::cout << "nv_qt_shell_test (--only canvas): ok\n"; return 0; }
      if (only == "components") { nv_test_qt_components(); nv_test_qt_button(); nv_test_qt_toggle_progress(); nv_test_qt_checkbox_slider(); nv_test_qt_select_date_picker(); std::cout << "nv_qt_shell_test (--only components): ok\n"; return 0; }
      if (only == "conformance") { nv_test_qt_conformance(); std::cout << "nv_qt_shell_test (--only conformance): ok\n"; return 0; }
      if (only == "text_input_spans") { nv_test_qt_text_input_spans(); std::cout << "nv_qt_shell_test (--only text_input_spans): ok\n"; return 0; }
    }
    std::cerr << "nv_qt_shell_test: unrecognized arguments (expected no args or --only <canvas|components|conformance>)\n";
    return 2;
  }
  test_counter_widgets_measurement_and_events();
  test_measurer_typography_matches_paint();
  test_custom_measurer_and_surface_id();
  test_modules_hot_reload_and_state();
  test_queued_wakes_never_outlive_the_host();
  test_live_kitchen_sink_if_configured();
  test_containers_release_every_child();
  test_shadow_alignment_and_fast_paths();
  nv_test_qt_input_and_scroll(); nv_test_qt_text_input_spans(); nv_test_qt_widget_top_layer(); nv_test_qt_shadows();
  nv_test_qt_a11y_and_media(); nv_test_qt_canvas_and_pair(); nv_test_qt_svg();
  nv_test_qt_components(); nv_test_qt_button(); nv_test_qt_toggle_progress(); nv_test_qt_checkbox_slider(); nv_test_qt_select_date_picker(); nv_test_qt_window_manager(); nv_test_qt_direct_modules();
  nv_test_qt_desktop_menu(); nv_test_qt_conformance();
  std::cout << "nv_qt_shell_test: ok\n";
  return 0;
}
