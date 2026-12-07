// Qt Widgets component-module parity tests (`toggle`, `gauge`, `progress`, `date-text`, `charts`)
// exercising `PaintComponent` registration via `NV_MODULES`, real `QPainter` `QImage` pixels,
// resource invalidation, zero spurious redraws, detach cleanup, and zero-plugin no-op behavior.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#if NV_MOD_CHARTS
#include <nv/charts/spec_encoder.hpp>
#include <nv/charts/testing/parity.hpp>
#endif

#include <cstdint>
#include <vector>

namespace {

#if NV_MOD_TOGGLE || NV_MOD_GAUGE || NV_MOD_PROGRESS || NV_MOD_DATE_TEXT || NV_MOD_CHARTS
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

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

#if NV_MOD_DATE_TEXT
size_t count_opaque_pixels(const QImage& img) {
  return count_pixels(img, [](const QColor& c) { return c.alpha() > 16; });
}
#endif

#if NV_MOD_TOGGLE
void test_qt_toggle() {
  constexpr uint32_t kToggle = 2u;
  const auto init_scene = [](h::Nv02Writer& w) {
    w.create(1u);
    w.create(kToggle);
    size_node(w, kToggle, 72.0f, 40.0f);
    w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 0u);
    w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));
    const uint32_t kids[] = {kToggle};
    w.set_children(1u, kids);
  };

  {
    ScriptedApp plain_app;
    init_scene(plain_app.w);
    NvQtWidget plain;
    NV_CHECK(plain.host().attach_interface(&ScriptedApp::get_interface));
    auto* node = dynamic_cast<NvQtNodeWidget*>(plain.nativeWidgetForNodeId(kToggle));
    NV_CHECK(node != nullptr && node->paint().active_paint.empty());
    NV_CHECK(plain.componentRedrawCountForNodeId(kToggle) == 0u);
  }

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  init_scene(w);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kToggle));
  NV_CHECK(node != nullptr && node->paint().active_paint.any());
  NV_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 1u);

  const QImage unchecked = render(node);
  NV_CHECK(unchecked.pixelColor(20, 20).red() > 230 && unchecked.pixelColor(52, 20).green() < 170);

  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 2u);
  const QImage checked = render(node);
  NV_CHECK(checked.pixelColor(20, 20).green() > 180 && checked.pixelColor(20, 20).red() < 60);
  NV_CHECK(checked.pixelColor(52, 20).red() > 230 && checked.pixelColor(52, 20).green() > 230);

  // Visual child causes defer_to_children; child-only display:none flips it back.
  constexpr uint32_t kChild = 3u;
  w.create(kChild);
  size_node(w, kChild, 20.0f, 20.0f);
  const uint32_t t_kids[] = {kChild};
  w.set_children(kToggle, t_kids);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 3u);
  NV_CHECK(count_pixels(render(node), [](const QColor& c) { return c.green() > 180 && c.red() < 60; }) == 0u);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 4u);
  NV_CHECK(render(node).pixelColor(20, 20).green() > 180);

  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DISABLED, 1u);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kToggle) == 5u && render(node).pixelColor(20, 20).alpha() < 180);

  w.detach(kToggle, NV_TABLE_TOGGLE_DESC);
  flush(host);
  NV_CHECK(node->paint().active_paint.empty());
}
#endif

#if NV_MOD_GAUGE
void test_qt_gauge() {
  constexpr uint32_t kCirc = 2u, kLin = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCirc);
  size_node(w, kCirc, 80.0f, 80.0f);
  w.set_f32(kCirc, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 75.0f);
  w.set_f32(kCirc, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MIN, 0.0f);
  w.set_f32(kCirc, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MAX, 100.0f);
  w.set(kCirc, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_CIRCULAR);
  (void)w.set_str(kCirc, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE_TEXT, "75%");
  w.set(kCirc, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_TINT, h::rgba(255, 59, 48));

  w.create(kLin);
  size_node(w, kLin, 100.0f, 20.0f);
  w.set_f32(kLin, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 50.0f);
  w.set_f32(kLin, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MIN, 0.0f);
  w.set_f32(kLin, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MAX, 100.0f);
  w.set(kLin, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_LINEAR);
  w.set(kLin, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_TINT, h::rgba(0, 200, 83));
  const uint32_t kids[] = {kCirc, kLin};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* circ_n = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kCirc));
  auto* lin_n = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kLin));
  NV_CHECK(circ_n != nullptr && lin_n != nullptr);
  const QImage circ = render(circ_n);
  NV_CHECK(circ.pixelColor(40, 6).red() > 230 && circ.pixelColor(40, 6).alpha() > 200);
  size_t center_glyph_px = 0u;
  for (int y = 24; y < 56; ++y) {
    for (int x = 18; x < 62; ++x) {
      const QColor c = circ.pixelColor(x, y);
      if (c.alpha() > 40 && c.red() < 90 && c.green() < 90 && c.blue() < 90) ++center_glyph_px;
    }
  }
  NV_CHECK(center_glyph_px > 12u);

  const QImage lin = render(lin_n);
  NV_CHECK(lin.pixelColor(25, 10).green() > 180 && lin.pixelColor(25, 10).alpha() > 220);
  NV_CHECK(lin.pixelColor(80, 10).alpha() < 100 && lin.pixelColor(80, 10).alpha() > 10);

  w.set_f32(kLin, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 90.0f);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kLin) == 2u);
  NV_CHECK(render(lin_n).pixelColor(80, 10).alpha() > 220);

  // Ancestor Typography color propagates into untinted Gauge fallback tint.
  constexpr uint32_t kInherit = 4u;
  w.create(kInherit);
  size_node(w, kInherit, 100.0f, 20.0f);
  w.set_f32(kInherit, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 80.0f);
  w.set_f32(kInherit, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MAX, 100.0f);
  w.set(kInherit, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_LINEAR);
  const uint32_t kids3[] = {kCirc, kLin, kInherit};
  w.set_children(1u, kids3);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(220, 38, 38));
  flush(host);
  auto* inh_n = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kInherit));
  NV_CHECK(inh_n != nullptr);
  const uint64_t r_before = widget.componentRedrawCountForNodeId(kInherit);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(37, 99, 235));
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kInherit) == r_before + 1u);
  const QImage inh_typo = render(inh_n);
  NV_CHECK(inh_typo.pixelColor(25, 10).blue() > 200 && inh_typo.pixelColor(25, 10).red() < 80);
}
#endif

#if NV_MOD_PROGRESS
void test_qt_progress() {
  constexpr uint32_t kProg = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kProg);
  size_node(w, kProg, 100.0f, 16.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 40.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));
  const uint32_t kids[] = {kProg};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kProg));
  NV_CHECK(node != nullptr);

  const QImage det = render(node);
  NV_CHECK(det.pixelColor(15, 8).blue() > 220 && det.pixelColor(15, 8).alpha() > 220);
  NV_CHECK(det.pixelColor(80, 8).alpha() < 100 && det.pixelColor(80, 8).alpha() > 10);

  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 1u);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kProg) == 2u);
  const QImage ind = render(node);
  NV_CHECK(ind.pixelColor(50, 8).alpha() > 220 && ind.pixelColor(10, 8).alpha() < 100);

  // Timer interval + counts_down activates live 1 Hz timer and stops on detach.
  NV_CHECK(!host.has_live_paint_timer());
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 0u);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_END_S, 2000000000LL);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u);
  flush(host);
  NV_CHECK(host.has_live_paint_timer());
  const uint64_t r_live = widget.componentRedrawCountForNodeId(kProg);
  NV_CHECK(host.tick_live_paint() && widget.componentRedrawCountForNodeId(kProg) == r_live + 1u);

  w.detach(kProg, NV_TABLE_PROGRESS_DESC);
  flush(host);
  NV_CHECK(!host.has_live_paint_timer());
}
#endif

#if NV_MOD_DATE_TEXT
void test_qt_date_text() {
  constexpr uint32_t kDate = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kDate);
  size_node(w, kDate, 140.0f, 32.0f);
  w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_DATE);
  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  w.set(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(225, 29, 72));
  w.set_f32(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 18.0f);
  const uint32_t kids[] = {kDate};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kDate));
  NV_CHECK(node != nullptr);
  NV_CHECK(count_opaque_pixels(render(node)) > 40u);

  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 0);
  (void)w.set_str(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_FALLBACK, "Done");
  w.set(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_ALIGN, NV_TEXT_ALIGN_END);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kDate) == 2u);
  const QImage end_img = render(node);
  size_t left_px = 0u, right_px = 0u;
  for (int y = 0; y < end_img.height(); ++y) {
    for (int x = 0; x < end_img.width(); ++x) {
      if (end_img.pixelColor(x, y).alpha() > 16) (x < 70 ? left_px : right_px)++;
    }
  }
  NV_CHECK(right_px > 15u && left_px == 0u);

  // Ancestor Typography color change invalidates DateText without touching DateText table.
  w.detach(kDate, NV_TABLE_TYPOGRAPHY_DESC);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(16, 185, 129));
  flush(host);
  const uint64_t r_anc = widget.componentRedrawCountForNodeId(kDate);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(37, 99, 235));
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kDate) == r_anc + 1u);
  const QImage blue_img = render(node);
  NV_CHECK(count_pixels(blue_img, [](const QColor& c) { return c.alpha() > 40 && c.blue() > 180 && c.red() < 90; }) > 12u);

  // Timer mode activates live 1 Hz timer; detach stops it.
  w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_TIMER);
  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  flush(host);
  NV_CHECK(host.has_live_paint_timer());
  const uint64_t r_live = widget.componentRedrawCountForNodeId(kDate);
  NV_CHECK(host.tick_live_paint() && widget.componentRedrawCountForNodeId(kDate) == r_live + 1u);

  w.detach(kDate, NV_TABLE_DATE_TEXT_DESC);
  flush(host);
  NV_CHECK(!host.has_live_paint_timer());
}
#endif

#if NV_MOD_CHARTS
void test_qt_charts() {
  constexpr uint32_t kChart = 2u, kSpecRes = 10u, kPalRes = 11u;
  nv::charts::ChartSpecEncoder bar(nv::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nv::charts::ColorSlot::Series0, "CPU")
      .data_point(0u, 0.0f, 100.0f)
      .data_point(0u, 1.0f, 50.0f);
  const std::vector<uint8_t> spec_bytes = bar.finish();

  nv::charts::ChartPalette pal = nv::charts::kDefaultDarkPalette;
  pal.bg = nv::charts::pack_rgba(12u, 12u, 16u);
  pal.surface = nv::charts::pack_rgba(16u, 16u, 20u);
  pal.grid = nv::charts::pack_rgba(32u, 32u, 36u);
  pal.axis = nv::charts::pack_rgba(40u, 40u, 44u);
  pal.series[0] = nv::charts::pack_rgba(255u, 40u, 40u);
  pal.series[1] = nv::charts::pack_rgba(40u, 120u, 255u);
  pal.series[2] = nv::charts::pack_rgba(255u, 160u, 20u);

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kChart);
  size_node(w, kChart, 200.0f, 120.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, spec_bytes);
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, kSpecRes);
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, kPalRes);
  const uint32_t kids[] = {kChart};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kChart));
  NV_CHECK(node != nullptr && widget.componentRedrawCountForNodeId(kChart) == 1u);

  const QImage initial = render(node);
  NV_CHECK(initial.pixelColor(52, 60).red() > 220 && initial.pixelColor(52, 60).green() < 70);

  pal.series[0] = nv::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kChart) == 2u);
  const QImage recolored = render(node);
  NV_CHECK(recolored.pixelColor(52, 60).green() > 200 && recolored.pixelColor(52, 60).red() < 70);

  // Line chart: non-background vivid green series stroke pixels.
  nv::charts::ChartSpecEncoder line(nv::charts::ChartKind::Line, 0u);
  line.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nv::charts::ColorSlot::Series0, "Line")
      .data_point(0u, 0.0f, 20.0f)
      .data_point(0u, 1.0f, 80.0f)
      .data_point(0u, 2.0f, 40.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, line.finish());
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kChart) == 3u);
  const QImage line_img = render(node);
  NV_CHECK(count_pixels(line_img, [](const QColor& c) { return c.alpha() > 200 && c.green() > 150 && c.green() > c.red() + 80; }) > 25u);

  // Treemap chart: non-background blue and orange tile pixels.
  nv::charts::ChartSpecEncoder tm(nv::charts::ChartKind::Treemap, 0u);
  tm.treemap_group(0u, nv::charts::ColorSlot::Series1, "Core")
      .treemap_tile(0u, 60.0f, nv::charts::ColorSlot::Series1, "A")
      .treemap_tile(0u, 40.0f, nv::charts::ColorSlot::Series2, "B");
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, tm.finish());
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kChart) == 4u);
  const QImage tm_img = render(node);
  NV_CHECK(count_pixels(tm_img, [](const QColor& c) { return c.alpha() > 200 && c.blue() > c.red() + 35; }) > 200u);
  NV_CHECK(count_pixels(tm_img, [](const QColor& c) { return c.alpha() > 200 && c.red() > c.blue() + 35; }) > 150u);

  // Heatmap chart: non-background green and blue cell pixels.
  nv::charts::ChartSpecEncoder hm(nv::charts::ChartKind::Heatmap, 0u);
  hm.heatmap_cell(0u, 0u, 1.0f, nv::charts::ColorSlot::Series0)
      .heatmap_cell(0u, 1u, 0.9f, nv::charts::ColorSlot::Series1);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, hm.finish());
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kChart) == 5u);
  const QImage hm_img = render(node);
  NV_CHECK(count_pixels(hm_img, [](const QColor& c) { return c.alpha() > 200 && c.green() > c.red() + 35; }) > 150u);
  NV_CHECK(count_pixels(hm_img, [](const QColor& c) { return c.alpha() > 200 && c.blue() > c.red() + 35; }) > 150u);

  // Chrome flags (show_axes / show_grid / show_legend) paint axes, grid, legend, and bar series.
  nv::charts::ChartSpecEncoder chrome(nv::charts::ChartKind::Bar,
                                       nv::charts::kChartFlagShowAxes | nv::charts::kChartFlagShowGrid |
                                           nv::charts::kChartFlagShowLegend);
  chrome.y_bounds(0.0f, 100.0f)
      .x_title("X")
      .y_title("Y")
      .series_meta(0u, nv::charts::ColorSlot::Series0, "CPU")
      .data_point(0u, 0.0f, 100.0f)
      .data_point(0u, 1.0f, 50.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, chrome.finish());
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kChart) == 6u);
  const QImage with_chrome = render(node);
  NV_CHECK(count_pixels(with_chrome, [](const QColor& c) { return c.green() > 180 && c.red() < 70; }) > 120u);

  w.detach(kChart, NV_TABLE_CHART_DESC);
  flush(host);
  NV_CHECK(node->paint().active_paint.empty());
}
#endif

#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS
void test_qt_full_sync_pruning() {
  constexpr uint32_t kToggle = 2u, kGauge = 3u, kProg = 4u, kDate = 5u, kChart = 6u;
  constexpr uint32_t kSpecRes = 40u, kPalRes = 41u;
  nv::charts::ChartSpecEncoder bar(nv::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f).series_meta(0u, nv::charts::ColorSlot::Series0, "S").data_point(0u, 0.0f, 100.0f);
  nv::charts::ChartPalette pal = nv::charts::kDefaultDarkPalette;
  pal.series[0] = nv::charts::pack_rgba(255u, 40u, 40u);

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kToggle);
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  w.create(kGauge);
  w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 50.0f);
  w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MAX, 100.0f);
  w.create(kProg);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 50.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
  w.create(kDate);
  w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_DATE);
  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  w.create(kChart);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, bar.finish());
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, kSpecRes);
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, kPalRes);
  const uint32_t kids[] = {kToggle, kGauge, kProg, kDate, kChart};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  struct Case {
    uint32_t id;
    uint64_t key;
    std::unique_ptr<QtPaintComponent> comp;
  };
  Case cases[] = {
      {kToggle, NV_TABLE_TOGGLE_DESC.key, nv::toggle_qt::make_toggle_paint_component()},
      {kGauge, NV_TABLE_GAUGE_DESC.key, nv::gauge_qt::make_gauge_paint_component()},
      {kProg, NV_TABLE_PROGRESS_DESC.key, nv::progress_qt::make_progress_paint_component()},
      {kDate, NV_TABLE_DATE_TEXT_DESC.key, nv::date_text_qt::make_date_text_paint_component()},
      {kChart, NV_TABLE_CHART_DESC.key, nv::charts_qt::make_charts_paint_component()},
  };
  const auto paint_comp = [](QtPaintComponent& comp, uint32_t nid, QImage* out_img = nullptr, float ox = 0.0f,
                             float oy = 0.0f) {
    QImage img(140, 100, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    QPainter p(&img);
    QtPaintContext ctx{&p};
    const bool ok = comp.paint(ctx, nid, NvLayoutRect{ox, oy, 100.0f, 60.0f});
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
    NV_CHECK(guard.has_value());
    const h::SceneReader scene = guard->reader();
    h::SceneTables tables;
    tables.bind(scene);
    const h::ResourceLookup res = h::ResourceLookup::from_guard(&*guard);
    for (auto& c : cases) {
      const auto tbl = scene.find_table(h::Key64{c.key});
      NV_CHECK(tbl.has_value());
      h::ResourceBinder binder(users, static_cast<uint16_t>(tbl->slot()));
      const uint32_t nid = scene.node_id(c.id);
      const uint32_t dirty[] = {nid};
      c.comp->prepare_batch(scene, tables, *tbl, dirty, {}, {}, binder, res, inv, false);
      NV_CHECK(paint_comp(*c.comp, nid));
    }
    NV_CHECK(inv_count == 5u);
  }

  // Full-sync resource refresh on charts with empty resource_dirty_owners.
  pal.series[0] = nv::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
  flush(host);
  {
    const auto guard = host.session().runtime().acquire_scene();
    NV_CHECK(guard.has_value());
    const h::SceneReader scene = guard->reader();
    h::SceneTables tables;
    tables.bind(scene);
    const auto tbl = scene.find_table(h::Key64{NV_TABLE_CHART_DESC.key});
    NV_CHECK(tbl.has_value());
    h::ResourceBinder binder(users, static_cast<uint16_t>(tbl->slot()));
    const uint32_t nid = scene.node_id(kChart);
    const uint32_t dirty[] = {nid};
    inv_count = 0u;
    cases[4].comp->prepare_batch(scene, tables, *tbl, dirty, {}, {}, binder, h::ResourceLookup::from_guard(&*guard),
                                 inv, true);
    QImage img;
    NV_CHECK(inv_count == 1u && paint_comp(*cases[4].comp, nid, &img, 20.0f, 16.0f));
    NV_CHECK(img.pixelColor(4, 4).alpha() == 0);  // content_rect.x/y honored
    NV_CHECK(count_pixels(img, [](const QColor& c) { return c.green() > 180 && c.red() < 70; }) > 100u);
  }

  // Detach all 5 tables, pass empty detached_owners: full=false retains entries, full=true prunes all 5.
  w.detach(kToggle, NV_TABLE_TOGGLE_DESC);
  w.detach(kGauge, NV_TABLE_GAUGE_DESC);
  w.detach(kProg, NV_TABLE_PROGRESS_DESC);
  w.detach(kDate, NV_TABLE_DATE_TEXT_DESC);
  w.detach(kChart, NV_TABLE_CHART_DESC);
  flush(host);
  {
    const auto guard = host.session().runtime().acquire_scene();
    NV_CHECK(guard.has_value());
    const h::SceneReader scene = guard->reader();
    h::SceneTables tables;
    tables.bind(scene);
    const h::ResourceLookup res = h::ResourceLookup::from_guard(&*guard);
    for (auto& c : cases) {
      const auto tbl = scene.find_table(h::Key64{c.key});
      NV_CHECK(tbl.has_value());
      h::ResourceBinder binder(users, static_cast<uint16_t>(tbl->slot()));
      const uint32_t nid = scene.node_id(c.id);
      inv_count = 0u;
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, false);
      NV_CHECK(inv_count == 0u && paint_comp(*c.comp, nid));
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, true);
      NV_CHECK(inv_count == 1u && !paint_comp(*c.comp, nid));
    }
  }
}
#endif

#if NV_MOD_CHARTS
void test_qt_charts_canonical_parity() {
  namespace ct = nv::charts::testing;
  constexpr uint32_t kChart = 2u, kSpec = 701u, kPal = 702u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kChart);
  size_node(w, kChart, float(ct::kParityWidth), float(ct::kParityHeight));
  w.define_resource(kSpec, nv::charts::kChartSpecKind, ct::canonical_stacked_bar_spec_bytes());
  w.define_resource(kPal, nv::charts::kChartPaletteKind, ct::canonical_parity_palette_bytes());
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, kSpec);
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, kPal);
  const uint32_t kids[] = {kChart};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kChart));
  NV_CHECK(node != nullptr);
  auto sample = [](const QImage& img) {
    return [&img](int x, int y) -> ct::Rgba8 {
      const QColor c = img.pixelColor(x, y);
      return {static_cast<uint8_t>(c.red()), static_cast<uint8_t>(c.green()),
              static_cast<uint8_t>(c.blue()), static_cast<uint8_t>(c.alpha())};
    };
  };
  std::string err;
  const QImage img_bar = render(node);
  NV_CHECK(ct::verify_canonical_stacked_bar(sample(img_bar), 4, &err));
  w.define_resource(kSpec, nv::charts::kChartSpecKind, ct::canonical_area_spec_bytes());
  flush(host);
  const QImage img_area = render(node);
  NV_CHECK(ct::verify_canonical_area(sample(img_area), 4, &err));
  w.define_resource(kSpec, nv::charts::kChartSpecKind, ct::canonical_heatmap_spec_bytes());
  flush(host);
  const QImage img_heat = render(node);
  NV_CHECK(ct::verify_canonical_heatmap(sample(img_heat), 4, &err));
}
#endif

}  // namespace

void nv_test_qt_components() {
#if NV_MOD_TOGGLE
  test_qt_toggle();
#endif
#if NV_MOD_GAUGE
  test_qt_gauge();
#endif
#if NV_MOD_PROGRESS
  test_qt_progress();
#endif
#if NV_MOD_DATE_TEXT
  test_qt_date_text();
#endif
#if NV_MOD_CHARTS
  test_qt_charts();
  test_qt_charts_canonical_parity();
#endif
#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS
  test_qt_full_sync_pruning();
#endif
}
