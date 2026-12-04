// Qt Widgets component-module parity tests (`toggle`, `gauge`, `progress`, `date-text`, `charts`)
// exercising `PaintComponent` registration via `NVE_MODULES`, real `QPainter` `QImage` pixels,
// resource invalidation, zero spurious redraws, detach cleanup, and zero-plugin no-op behavior.
#include "NveQtWidgetInternal.hpp"
#include "nve_host_modules.generated.h"
#include "qt_test_helpers.hpp"

#if NVE_MOD_CHARTS
#include <nve/charts/spec_encoder.hpp>
#endif

#include <cstdint>
#include <vector>

namespace {

#if NVE_MOD_TOGGLE || NVE_MOD_GAUGE || NVE_MOD_PROGRESS || NVE_MOD_DATE_TEXT || NVE_MOD_CHARTS
using namespace nve::qt;
using namespace nve::qt::test;
namespace h = nve::host;

template <class Pred>
size_t count_pixels(const QImage& img, Pred&& pred) {
  size_t n = 0u;
  for (int y = 0; y < img.height(); ++y) {
    for (int x = 0; x < img.width(); ++x) {
      if (pred(img.pixelColor(x, y))) ++n;
    }
  }
  return n;
}
#endif

#if NVE_MOD_DATE_TEXT
size_t count_opaque_pixels(const QImage& img) {
  return count_pixels(img, [](const QColor& c) { return c.alpha() > 16; });
}
#endif

#if NVE_MOD_TOGGLE
void test_qt_toggle() {
  constexpr uint32_t kToggle = 2u;
  const auto init_scene = [](h::Nve2Writer& w) {
    w.create(1u);
    w.create(kToggle);
    size_node(w, kToggle, 72.0f, 40.0f);
    w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_CHECKED, 0u);
    w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));
    const uint32_t kids[] = {kToggle};
    w.set_children(1u, kids);
  };

  {
    ScriptedApp plain_app;
    init_scene(plain_app.w);
    NveQtWidget plain;
    NVE_CHECK(plain.host().attach_interface(&ScriptedApp::get_interface));
    auto* node = dynamic_cast<NveQtNodeWidget*>(plain.nativeWidgetForNodeId(kToggle));
    NVE_CHECK(node != nullptr && node->paint().active_paint.empty());
    NVE_CHECK(plain.componentRedrawCountForNodeId(kToggle) == 0u);
  }

  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  init_scene(w);

  NveQtWidget widget;
  QtHost& host = widget.host();
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kToggle));
  NVE_CHECK(node != nullptr && node->paint().active_paint.any());
  NVE_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 1u);

  const QImage unchecked = render(node);
  NVE_CHECK(unchecked.pixelColor(20, 20).red() > 230 && unchecked.pixelColor(52, 20).green() < 170);

  w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_CHECKED, 1u);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 2u);
  const QImage checked = render(node);
  NVE_CHECK(checked.pixelColor(20, 20).green() > 180 && checked.pixelColor(20, 20).red() < 60);
  NVE_CHECK(checked.pixelColor(52, 20).red() > 230 && checked.pixelColor(52, 20).green() > 230);

  // Visual child causes defer_to_children; child-only display:none flips it back.
  constexpr uint32_t kChild = 3u;
  w.create(kChild);
  size_node(w, kChild, 20.0f, 20.0f);
  const uint32_t t_kids[] = {kChild};
  w.set_children(kToggle, t_kids);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 3u);
  NVE_CHECK(count_pixels(render(node), [](const QColor& c) { return c.green() > 180 && c.red() < 60; }) == 0u);

  w.set(kChild, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_DISPLAY, NVE_DISPLAY_NONE);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 4u);
  NVE_CHECK(render(node).pixelColor(20, 20).green() > 180);

  w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_DISABLED, 1u);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 5u && render(node).pixelColor(20, 20).alpha() < 180);

  w.detach(kToggle, NVE_TABLE_TOGGLE_DESC);
  flush(host);
  NVE_CHECK(node->paint().active_paint.empty());
}
#endif

#if NVE_MOD_GAUGE
void test_qt_gauge() {
  constexpr uint32_t kCirc = 2u, kLin = 3u;
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kCirc);
  size_node(w, kCirc, 80.0f, 80.0f);
  w.set_f32(kCirc, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 75.0f);
  w.set_f32(kCirc, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MIN, 0.0f);
  w.set_f32(kCirc, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MAX, 100.0f);
  w.set(kCirc, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_STYLE, NVE_GAUGE_STYLE_CIRCULAR);
  (void)w.set_str(kCirc, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE_TEXT, "75%");
  w.set(kCirc, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_TINT, h::rgba(255, 59, 48));

  w.create(kLin);
  size_node(w, kLin, 100.0f, 20.0f);
  w.set_f32(kLin, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 50.0f);
  w.set_f32(kLin, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MIN, 0.0f);
  w.set_f32(kLin, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MAX, 100.0f);
  w.set(kLin, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_STYLE, NVE_GAUGE_STYLE_LINEAR);
  w.set(kLin, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_TINT, h::rgba(0, 200, 83));
  const uint32_t kids[] = {kCirc, kLin};
  w.set_children(1u, kids);

  NveQtWidget widget;
  QtHost& host = widget.host();
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* circ_n = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kCirc));
  auto* lin_n = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kLin));
  NVE_CHECK(circ_n != nullptr && lin_n != nullptr);
  const QImage circ = render(circ_n);
  NVE_CHECK(circ.pixelColor(40, 6).red() > 230 && circ.pixelColor(40, 6).alpha() > 200);
  size_t center_glyph_px = 0u;
  for (int y = 24; y < 56; ++y) {
    for (int x = 18; x < 62; ++x) {
      const QColor c = circ.pixelColor(x, y);
      if (c.alpha() > 40 && c.red() < 90 && c.green() < 90 && c.blue() < 90) ++center_glyph_px;
    }
  }
  NVE_CHECK(center_glyph_px > 12u);

  const QImage lin = render(lin_n);
  NVE_CHECK(lin.pixelColor(25, 10).green() > 180 && lin.pixelColor(25, 10).alpha() > 220);
  NVE_CHECK(lin.pixelColor(80, 10).alpha() < 100 && lin.pixelColor(80, 10).alpha() > 10);

  w.set_f32(kLin, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 90.0f);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kLin) == 2u);
  NVE_CHECK(render(lin_n).pixelColor(80, 10).alpha() > 220);

  // Ancestor Typography color propagates into untinted Gauge fallback tint.
  constexpr uint32_t kInherit = 4u;
  w.create(kInherit);
  size_node(w, kInherit, 100.0f, 20.0f);
  w.set_f32(kInherit, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 80.0f);
  w.set_f32(kInherit, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MAX, 100.0f);
  w.set(kInherit, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_STYLE, NVE_GAUGE_STYLE_LINEAR);
  const uint32_t kids3[] = {kCirc, kLin, kInherit};
  w.set_children(1u, kids3);
  w.set(1u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(220, 38, 38));
  flush(host);
  auto* inh_n = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kInherit));
  NVE_CHECK(inh_n != nullptr);
  const uint64_t r_before = widget.componentRedrawCountForNodeId(kInherit);
  w.set(1u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(37, 99, 235));
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kInherit) == r_before + 1u);
  const QImage inh_typo = render(inh_n);
  NVE_CHECK(inh_typo.pixelColor(25, 10).blue() > 200 && inh_typo.pixelColor(25, 10).red() < 80);
}
#endif

#if NVE_MOD_PROGRESS
void test_qt_progress() {
  constexpr uint32_t kProg = 2u;
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kProg);
  size_node(w, kProg, 100.0f, 16.0f);
  w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_VALUE, 40.0f);
  w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TOTAL, 100.0f);
  w.set(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));
  const uint32_t kids[] = {kProg};
  w.set_children(1u, kids);

  NveQtWidget widget;
  QtHost& host = widget.host();
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kProg));
  NVE_CHECK(node != nullptr);

  const QImage det = render(node);
  NVE_CHECK(det.pixelColor(15, 8).blue() > 220 && det.pixelColor(15, 8).alpha() > 220);
  NVE_CHECK(det.pixelColor(80, 8).alpha() < 100 && det.pixelColor(80, 8).alpha() > 10);

  w.set(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_INDETERMINATE, 1u);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kProg) == 2u);
  const QImage ind = render(node);
  NVE_CHECK(ind.pixelColor(50, 8).alpha() > 220 && ind.pixelColor(10, 8).alpha() < 100);

  // Timer interval + counts_down activates live 1 Hz timer and stops on detach.
  NVE_CHECK(!host.has_live_paint_timer());
  w.set(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_INDETERMINATE, 0u);
  w.set_i64(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TIMER_START_S, 1000);
  w.set_i64(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TIMER_END_S, 2000000000LL);
  w.set(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_COUNTS_DOWN, 1u);
  flush(host);
  NVE_CHECK(host.has_live_paint_timer());
  const uint64_t r_live = widget.componentRedrawCountForNodeId(kProg);
  NVE_CHECK(host.tick_live_paint() && widget.componentRedrawCountForNodeId(kProg) == r_live + 1u);

  w.detach(kProg, NVE_TABLE_PROGRESS_DESC);
  flush(host);
  NVE_CHECK(!host.has_live_paint_timer());
}
#endif

#if NVE_MOD_DATE_TEXT
void test_qt_date_text() {
  constexpr uint32_t kDate = 2u;
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kDate);
  size_node(w, kDate, 140.0f, 32.0f);
  w.set(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_MODE, NVE_DATE_TEXT_MODE_DATE);
  w.set_i64(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  w.set(kDate, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(225, 29, 72));
  w.set_f32(kDate, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, 18.0f);
  const uint32_t kids[] = {kDate};
  w.set_children(1u, kids);

  NveQtWidget widget;
  QtHost& host = widget.host();
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kDate));
  NVE_CHECK(node != nullptr);
  NVE_CHECK(count_opaque_pixels(render(node)) > 40u);

  w.set_i64(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 0);
  (void)w.set_str(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_FALLBACK, "Done");
  w.set(kDate, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN, NVE_TEXT_ALIGN_END);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kDate) == 2u);
  const QImage end_img = render(node);
  size_t left_px = 0u, right_px = 0u;
  for (int y = 0; y < end_img.height(); ++y) {
    for (int x = 0; x < end_img.width(); ++x) {
      if (end_img.pixelColor(x, y).alpha() > 16) (x < 70 ? left_px : right_px)++;
    }
  }
  NVE_CHECK(right_px > 15u && left_px == 0u);

  // Ancestor Typography color change invalidates DateText without touching DateText table.
  w.detach(kDate, NVE_TABLE_TYPOGRAPHY_DESC);
  w.set(1u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(16, 185, 129));
  flush(host);
  const uint64_t r_anc = widget.componentRedrawCountForNodeId(kDate);
  w.set(1u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(37, 99, 235));
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kDate) == r_anc + 1u);
  const QImage blue_img = render(node);
  NVE_CHECK(count_pixels(blue_img, [](const QColor& c) { return c.alpha() > 40 && c.blue() > 180 && c.red() < 90; }) > 12u);

  // Timer mode activates live 1 Hz timer; detach stops it.
  w.set(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_MODE, NVE_DATE_TEXT_MODE_TIMER);
  w.set_i64(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  flush(host);
  NVE_CHECK(host.has_live_paint_timer());
  const uint64_t r_live = widget.componentRedrawCountForNodeId(kDate);
  NVE_CHECK(host.tick_live_paint() && widget.componentRedrawCountForNodeId(kDate) == r_live + 1u);

  w.detach(kDate, NVE_TABLE_DATE_TEXT_DESC);
  flush(host);
  NVE_CHECK(!host.has_live_paint_timer());
}
#endif

#if NVE_MOD_CHARTS
void test_qt_charts() {
  constexpr uint32_t kChart = 2u, kSpecRes = 10u, kPalRes = 11u;
  nve::charts::ChartSpecEncoder bar(nve::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nve::charts::ColorSlot::Series0, "CPU")
      .data_point(0u, 0.0f, 100.0f)
      .data_point(0u, 1.0f, 50.0f);
  const std::vector<uint8_t> spec_bytes = bar.finish();

  nve::charts::ChartPalette pal = nve::charts::kDefaultDarkPalette;
  pal.bg = nve::charts::pack_rgba(12u, 12u, 16u);
  pal.surface = nve::charts::pack_rgba(16u, 16u, 20u);
  pal.grid = nve::charts::pack_rgba(32u, 32u, 36u);
  pal.axis = nve::charts::pack_rgba(40u, 40u, 44u);
  pal.series[0] = nve::charts::pack_rgba(255u, 40u, 40u);
  pal.series[1] = nve::charts::pack_rgba(40u, 120u, 255u);
  pal.series[2] = nve::charts::pack_rgba(255u, 160u, 20u);

  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kChart);
  size_node(w, kChart, 200.0f, 120.0f);
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, spec_bytes);
  w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
  w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_SPEC, kSpecRes);
  w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_PALETTE, kPalRes);
  const uint32_t kids[] = {kChart};
  w.set_children(1u, kids);

  NveQtWidget widget;
  QtHost& host = widget.host();
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kChart));
  NVE_CHECK(node != nullptr && widget.componentRedrawCountForNodeId(kChart) == 1u);

  const QImage initial = render(node);
  NVE_CHECK(initial.pixelColor(52, 60).red() > 220 && initial.pixelColor(52, 60).green() < 70);

  pal.series[0] = nve::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kChart) == 2u);
  const QImage recolored = render(node);
  NVE_CHECK(recolored.pixelColor(52, 60).green() > 200 && recolored.pixelColor(52, 60).red() < 70);

  // Line chart: non-background vivid green series stroke pixels.
  nve::charts::ChartSpecEncoder line(nve::charts::ChartKind::Line, 0u);
  line.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nve::charts::ColorSlot::Series0, "Line")
      .data_point(0u, 0.0f, 20.0f)
      .data_point(0u, 1.0f, 80.0f)
      .data_point(0u, 2.0f, 40.0f);
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, line.finish());
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kChart) == 3u);
  const QImage line_img = render(node);
  NVE_CHECK(count_pixels(line_img, [](const QColor& c) { return c.alpha() > 200 && c.green() > 150 && c.green() > c.red() + 80; }) > 25u);

  // Treemap chart: non-background blue and orange tile pixels.
  nve::charts::ChartSpecEncoder tm(nve::charts::ChartKind::Treemap, 0u);
  tm.treemap_group(0u, nve::charts::ColorSlot::Series1, "Core")
      .treemap_tile(0u, 60.0f, nve::charts::ColorSlot::Series1, "A")
      .treemap_tile(0u, 40.0f, nve::charts::ColorSlot::Series2, "B");
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, tm.finish());
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kChart) == 4u);
  const QImage tm_img = render(node);
  NVE_CHECK(count_pixels(tm_img, [](const QColor& c) { return c.alpha() > 200 && c.blue() > c.red() + 35; }) > 200u);
  NVE_CHECK(count_pixels(tm_img, [](const QColor& c) { return c.alpha() > 200 && c.red() > c.blue() + 35; }) > 150u);

  // Heatmap chart: non-background green and blue cell pixels.
  nve::charts::ChartSpecEncoder hm(nve::charts::ChartKind::Heatmap, 0u);
  hm.heatmap_cell(0u, 0u, 1.0f, nve::charts::ColorSlot::Series0)
      .heatmap_cell(0u, 1u, 0.9f, nve::charts::ColorSlot::Series1);
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, hm.finish());
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kChart) == 5u);
  const QImage hm_img = render(node);
  NVE_CHECK(count_pixels(hm_img, [](const QColor& c) { return c.alpha() > 200 && c.green() > c.red() + 35; }) > 150u);
  NVE_CHECK(count_pixels(hm_img, [](const QColor& c) { return c.alpha() > 200 && c.blue() > c.red() + 35; }) > 150u);

  // Chrome flags (show_axes / show_grid / show_legend) paint axes, grid, legend, and bar series.
  nve::charts::ChartSpecEncoder chrome(nve::charts::ChartKind::Bar,
                                       nve::charts::kChartFlagShowAxes | nve::charts::kChartFlagShowGrid |
                                           nve::charts::kChartFlagShowLegend);
  chrome.y_bounds(0.0f, 100.0f)
      .x_title("X")
      .y_title("Y")
      .series_meta(0u, nve::charts::ColorSlot::Series0, "CPU")
      .data_point(0u, 0.0f, 100.0f)
      .data_point(0u, 1.0f, 50.0f);
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, chrome.finish());
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kChart) == 6u);
  const QImage with_chrome = render(node);
  NVE_CHECK(count_pixels(with_chrome, [](const QColor& c) { return c.green() > 180 && c.red() < 70; }) > 120u);

  w.detach(kChart, NVE_TABLE_CHART_DESC);
  flush(host);
  NVE_CHECK(node->paint().active_paint.empty());
}
#endif

#if NVE_MOD_TOGGLE && NVE_MOD_GAUGE && NVE_MOD_PROGRESS && NVE_MOD_DATE_TEXT && NVE_MOD_CHARTS
void test_qt_full_sync_pruning() {
  constexpr uint32_t kToggle = 2u, kGauge = 3u, kProg = 4u, kDate = 5u, kChart = 6u;
  constexpr uint32_t kSpecRes = 40u, kPalRes = 41u;
  nve::charts::ChartSpecEncoder bar(nve::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f).series_meta(0u, nve::charts::ColorSlot::Series0, "S").data_point(0u, 0.0f, 100.0f);
  nve::charts::ChartPalette pal = nve::charts::kDefaultDarkPalette;
  pal.series[0] = nve::charts::pack_rgba(255u, 40u, 40u);

  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kToggle);
  w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_CHECKED, 1u);
  w.create(kGauge);
  w.set_f32(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 50.0f);
  w.set_f32(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MAX, 100.0f);
  w.create(kProg);
  w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_VALUE, 50.0f);
  w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TOTAL, 100.0f);
  w.create(kDate);
  w.set(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_MODE, NVE_DATE_TEXT_MODE_DATE);
  w.set_i64(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  w.create(kChart);
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, bar.finish());
  w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
  w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_SPEC, kSpecRes);
  w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_PALETTE, kPalRes);
  const uint32_t kids[] = {kToggle, kGauge, kProg, kDate, kChart};
  w.set_children(1u, kids);

  NveQtWidget widget;
  QtHost& host = widget.host();
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  struct Case {
    uint32_t id;
    uint64_t key;
    std::unique_ptr<QtPaintComponent> comp;
  };
  Case cases[] = {
      {kToggle, NVE_TABLE_TOGGLE_DESC.key, nve::toggle_qt::make_toggle_paint_component()},
      {kGauge, NVE_TABLE_GAUGE_DESC.key, nve::gauge_qt::make_gauge_paint_component()},
      {kProg, NVE_TABLE_PROGRESS_DESC.key, nve::progress_qt::make_progress_paint_component()},
      {kDate, NVE_TABLE_DATE_TEXT_DESC.key, nve::date_text_qt::make_date_text_paint_component()},
      {kChart, NVE_TABLE_CHART_DESC.key, nve::charts_qt::make_charts_paint_component()},
  };
  const auto paint_comp = [](QtPaintComponent& comp, uint32_t nid, QImage* out_img = nullptr, float ox = 0.0f,
                             float oy = 0.0f) {
    QImage img(140, 100, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    QPainter p(&img);
    QtPaintContext ctx{&p};
    const bool ok = comp.paint(ctx, nid, NveLayoutRect{ox, oy, 100.0f, 60.0f});
    p.end();
    if (out_img != nullptr) *out_img = std::move(img);
    return ok;
  };

  h::ResourceUsers users;
  users.reserve_views(16u);
  size_t inv_count = 0u;
  const h::PaintInvalidator inv{[](void* p, uint32_t) noexcept { ++(*static_cast<size_t*>(p)); }, &inv_count};

  {
    const auto guard = host.session().runtime().acquire_scene();
    NVE_CHECK(guard.has_value());
    const h::SceneReader scene = guard->reader();
    h::SceneTables tables;
    tables.bind(scene);
    const h::ResourceLookup res = h::ResourceLookup::from_guard(&*guard);
    for (auto& c : cases) {
      const auto tbl = scene.find_table(h::Key64{c.key});
      NVE_CHECK(tbl.has_value());
      h::ResourceBinder binder(users, static_cast<uint16_t>(tbl->slot()));
      const uint32_t nid = scene.node_id(c.id);
      const uint32_t dirty[] = {nid};
      c.comp->prepare_batch(scene, tables, *tbl, dirty, {}, {}, binder, res, inv, false);
      NVE_CHECK(paint_comp(*c.comp, nid));
    }
    NVE_CHECK(inv_count == 5u);
  }

  // Full-sync resource refresh on charts with empty resource_dirty_owners.
  pal.series[0] = nve::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
  flush(host);
  {
    const auto guard = host.session().runtime().acquire_scene();
    NVE_CHECK(guard.has_value());
    const h::SceneReader scene = guard->reader();
    h::SceneTables tables;
    tables.bind(scene);
    const auto tbl = scene.find_table(h::Key64{NVE_TABLE_CHART_DESC.key});
    NVE_CHECK(tbl.has_value());
    h::ResourceBinder binder(users, static_cast<uint16_t>(tbl->slot()));
    const uint32_t nid = scene.node_id(kChart);
    const uint32_t dirty[] = {nid};
    inv_count = 0u;
    cases[4].comp->prepare_batch(scene, tables, *tbl, dirty, {}, {}, binder, h::ResourceLookup::from_guard(&*guard),
                                 inv, true);
    QImage img;
    NVE_CHECK(inv_count == 1u && paint_comp(*cases[4].comp, nid, &img, 20.0f, 16.0f));
    NVE_CHECK(img.pixelColor(4, 4).alpha() == 0);  // content_rect.x/y honored
    NVE_CHECK(count_pixels(img, [](const QColor& c) { return c.green() > 180 && c.red() < 70; }) > 100u);
  }

  // Detach all 5 tables, pass empty detached_owners: full=false retains entries, full=true prunes all 5.
  w.detach(kToggle, NVE_TABLE_TOGGLE_DESC);
  w.detach(kGauge, NVE_TABLE_GAUGE_DESC);
  w.detach(kProg, NVE_TABLE_PROGRESS_DESC);
  w.detach(kDate, NVE_TABLE_DATE_TEXT_DESC);
  w.detach(kChart, NVE_TABLE_CHART_DESC);
  flush(host);
  {
    const auto guard = host.session().runtime().acquire_scene();
    NVE_CHECK(guard.has_value());
    const h::SceneReader scene = guard->reader();
    h::SceneTables tables;
    tables.bind(scene);
    const h::ResourceLookup res = h::ResourceLookup::from_guard(&*guard);
    for (auto& c : cases) {
      const auto tbl = scene.find_table(h::Key64{c.key});
      NVE_CHECK(tbl.has_value());
      h::ResourceBinder binder(users, static_cast<uint16_t>(tbl->slot()));
      const uint32_t nid = scene.node_id(c.id);
      inv_count = 0u;
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, false);
      NVE_CHECK(inv_count == 0u && paint_comp(*c.comp, nid));
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, true);
      NVE_CHECK(inv_count == 1u && !paint_comp(*c.comp, nid));
    }
  }
}
#endif

}  // namespace

void nve_test_qt_components() {
#if NVE_MOD_TOGGLE
  test_qt_toggle();
#endif
#if NVE_MOD_GAUGE
  test_qt_gauge();
#endif
#if NVE_MOD_PROGRESS
  test_qt_progress();
#endif
#if NVE_MOD_DATE_TEXT
  test_qt_date_text();
#endif
#if NVE_MOD_CHARTS
  test_qt_charts();
#endif
#if NVE_MOD_TOGGLE && NVE_MOD_GAUGE && NVE_MOD_PROGRESS && NVE_MOD_DATE_TEXT && NVE_MOD_CHARTS
  test_qt_full_sync_pruning();
#endif
}
