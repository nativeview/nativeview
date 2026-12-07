// GTK4 host component-module parity tests (`toggle`, `gauge`, `progress`, `date-text`, `charts`)
// exercising `PaintComponent` registration via `NV_MODULES`, real Cairo pixel output, resource
// invalidation, zero spurious redraws, detach cleanup, and zero-plugin no-op behavior.
#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_CHARTS
#include <nv/charts/spec_encoder.hpp>
#include <nv/charts/testing/parity.hpp>
#endif

#include <cstdint>
#include <vector>

namespace {

#if NV_MOD_TOGGLE || NV_MOD_GAUGE || NV_MOD_PROGRESS || NV_MOD_DATE_TEXT || NV_MOD_CHARTS
using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

struct Rgba8 {
  uint8_t r = 0u, g = 0u, b = 0u, a = 0u;
};

struct Surface {
  cairo_surface_t* s;
  int w = 0, hgt = 0;
  bool drawn = false;

  Surface(int width, int height)
      : s(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height)), w(width), hgt(height) {}
  ~Surface() { cairo_surface_destroy(s); }

  Rgba8 at(int x, int y) const {
    const unsigned char* row = cairo_image_surface_get_data(s) + y * cairo_image_surface_get_stride(s);
    const uint32_t argb = *reinterpret_cast<const uint32_t*>(row + x * 4);
    const uint32_t a = argb >> 24u;
    const auto un = [a](uint32_t c) { return static_cast<uint8_t>(a == 0u ? 0u : c * 255u / a); };
    return {un((argb >> 16u) & 0xFFu), un((argb >> 8u) & 0xFFu), un(argb & 0xFFu), static_cast<uint8_t>(a)};
  }

  template <class Pred>
  size_t count_pixels(Pred&& pred) const {
    size_t n = 0u;
    for (int y = 0; y < hgt; ++y) {
      for (int x = 0; x < w; ++x) {
        if (pred(at(x, y))) ++n;
      }
    }
    return n;
  }

  size_t count_opaque_pixels() const {
    return count_pixels([](Rgba8 c) { return c.a > 16u; });
  }
};

Surface paint_node(const NvGtkHost& host, uint32_t node_id, int w, int hgt) {
  Surface out(w, hgt);
  cairo_t* cr = cairo_create(out.s);
  out.drawn = host.paint_node_to_cairo(node_id, cr, w, hgt);
  cairo_destroy(cr);
  cairo_surface_flush(out.s);
  return out;
}

void size_node(h::Nv02Writer& w, uint32_t id, float width, float height) {
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
}
#endif

#if NV_MOD_TOGGLE
void test_gtk_toggle() {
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

  // Zero-plugin host: paints nothing, 0 redraws.
  {
    ScriptedApp plain_app;
    init_scene(plain_app.w);
    NvGtkHost plain;
    NV_CHECK(plain.attach_interface(&ScriptedApp::get_interface));
    NV_CHECK(plain.component_redraw_count_for_node_id(kToggle) == 0u);
    NV_CHECK(!paint_node(plain, kToggle, 72, 40).drawn);
  }

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  init_scene(w);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.component_redraw_count_for_node_id(kToggle) == 1u);
  const Surface unchecked = paint_node(host, kToggle, 72, 40);
  NV_CHECK(unchecked.drawn && unchecked.at(20, 20).r > 230u && unchecked.at(52, 20).g < 170u);

  // Unrelated change: no component redraw.
  w.set(kToggle, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 2, 3));
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kToggle) == 1u);

  // Check toggle: thumb moves right, left side shows green tint.
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kToggle) == 2u);
  const Surface checked = paint_node(host, kToggle, 72, 40);
  NV_CHECK(checked.drawn && checked.at(20, 20).g > 180u && checked.at(20, 20).r < 60u);
  NV_CHECK(checked.at(52, 20).r > 230u && checked.at(52, 20).g > 230u);

  // Visual child causes Toggle to defer_to_children; child-only display:none flips it back.
  constexpr uint32_t kChild = 3u;
  w.create(kChild);
  size_node(w, kChild, 20.0f, 20.0f);
  const uint32_t t_kids[] = {kChild};
  w.set_children(kToggle, t_kids);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kToggle) == 3u && !paint_node(host, kToggle, 72, 40).drawn);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kToggle) == 4u && paint_node(host, kToggle, 72, 40).drawn);

  // Disabled toggle dims alpha.
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DISABLED, 1u);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kToggle) == 5u && paint_node(host, kToggle, 72, 40).at(20, 20).a < 180u);

  w.detach(kToggle, NV_TABLE_TOGGLE_DESC);
  flush(host);
  NV_CHECK(!paint_node(host, kToggle, 72, 40).drawn);
}
#endif

#if NV_MOD_GAUGE
void test_gtk_gauge() {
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

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.component_redraw_count_for_node_id(kCirc) == 1u);
  NV_CHECK(host.component_redraw_count_for_node_id(kLin) == 1u);

  const Surface circ = paint_node(host, kCirc, 80, 80);
  NV_CHECK(circ.drawn && circ.at(40, 6).r > 230u && circ.at(40, 6).a > 200u);  // top of ring filled
  // Center value_text ("75%") renders non-empty dark glyphs inside the ring interior.
  size_t center_glyph_px = 0u;
  for (int y = 24; y < 56; ++y) {
    for (int x = 18; x < 62; ++x) {
      if (const Rgba8 c = circ.at(x, y); c.a > 40u && c.r < 90u && c.g < 90u && c.b < 90u) ++center_glyph_px;
    }
  }
  NV_CHECK(center_glyph_px > 12u);

  const Surface lin = paint_node(host, kLin, 100, 20);
  NV_CHECK(lin.drawn && lin.at(25, 10).g > 180u && lin.at(25, 10).a > 220u);   // filled left half
  NV_CHECK(lin.at(80, 10).a < 100u && lin.at(80, 10).a > 10u);                 // dimmer track right half

  w.set_f32(kLin, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 90.0f);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kLin) == 2u);
  const Surface lin2 = paint_node(host, kLin, 100, 20);
  NV_CHECK(lin2.drawn && lin2.at(80, 10).a > 220u);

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
  const uint64_t inh_before = host.component_redraw_count_for_node_id(kInherit);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(37, 99, 235));
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kInherit) == inh_before + 1u);
  const Surface inh_typo = paint_node(host, kInherit, 100, 20);
  NV_CHECK(inh_typo.at(25, 10).b > 200u && inh_typo.at(25, 10).r < 80u);

  w.detach(kCirc, NV_TABLE_GAUGE_DESC);
  flush(host);
  NV_CHECK(!paint_node(host, kCirc, 80, 80).drawn);
}
#endif

#if NV_MOD_PROGRESS
void test_gtk_progress() {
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

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.component_redraw_count_for_node_id(kProg) == 1u);

  const Surface det = paint_node(host, kProg, 100, 16);
  NV_CHECK(det.drawn && det.at(15, 8).b > 220u && det.at(15, 8).a > 220u);
  NV_CHECK(det.at(80, 8).a < 100u && det.at(80, 8).a > 10u);

  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 1u);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kProg) == 2u);
  const Surface ind = paint_node(host, kProg, 100, 16);
  NV_CHECK(ind.drawn && ind.at(50, 8).a > 220u && ind.at(10, 8).a < 100u);

  // Timer interval + counts_down activates live 1 Hz timer and stops on detach.
  NV_CHECK(!host.has_live_paint_timer());
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 0u);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_END_S, 2000000000LL);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u);
  flush(host);
  NV_CHECK(host.has_live_paint_timer());
  const uint64_t r_live = host.component_redraw_count_for_node_id(kProg);
  NV_CHECK(host.tick_live_paint() && host.component_redraw_count_for_node_id(kProg) == r_live + 1u);

  w.detach(kProg, NV_TABLE_PROGRESS_DESC);
  flush(host);
  NV_CHECK(!host.has_live_paint_timer() && !paint_node(host, kProg, 100, 16).drawn);
}
#endif

#if NV_MOD_DATE_TEXT
void test_gtk_date_text() {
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

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.component_redraw_count_for_node_id(kDate) == 1u);

  const Surface rendered = paint_node(host, kDate, 140, 32);
  NV_CHECK(rendered.drawn && rendered.count_opaque_pixels() > 40u);

  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 0);
  (void)w.set_str(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_FALLBACK, "Done");
  w.set(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_ALIGN, NV_TEXT_ALIGN_END);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kDate) == 2u);
  const Surface end_aligned = paint_node(host, kDate, 140, 32);
  size_t left_px = 0u, right_px = 0u;
  for (int y = 0; y < 32; ++y) {
    for (int x = 0; x < 140; ++x) {
      if (end_aligned.at(x, y).a > 16u) (x < 70 ? left_px : right_px)++;
    }
  }
  NV_CHECK(right_px > 15u && left_px == 0u);

  // Ancestor Typography color change invalidates DateText without touching DateText table.
  w.detach(kDate, NV_TABLE_TYPOGRAPHY_DESC);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(16, 185, 129));
  flush(host);
  const uint64_t before_anc = host.component_redraw_count_for_node_id(kDate);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(37, 99, 235));
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kDate) == before_anc + 1u);
  const Surface blue_date = paint_node(host, kDate, 140, 32);
  NV_CHECK(blue_date.count_pixels([](Rgba8 c) { return c.a > 40u && c.b > 180u && c.r < 90u; }) > 12u);

  // Relative mode enables live 1 Hz timer; detach disables it.
  w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_RELATIVE);
  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  flush(host);
  NV_CHECK(host.has_live_paint_timer());
  const uint64_t r_live = host.component_redraw_count_for_node_id(kDate);
  NV_CHECK(host.tick_live_paint() && host.component_redraw_count_for_node_id(kDate) == r_live + 1u);

  w.detach(kDate, NV_TABLE_DATE_TEXT_DESC);
  flush(host);
  NV_CHECK(!host.has_live_paint_timer() && !paint_node(host, kDate, 140, 32).drawn);
}
#endif

#if NV_MOD_CHARTS
void test_gtk_charts() {
  constexpr uint32_t kChart = 2u;
  constexpr uint32_t kSpecRes = 10u, kPalRes = 11u;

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
  const std::vector<uint8_t> pal_bytes = nv::charts::encode_palette(pal);

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kChart);
  size_node(w, kChart, 200.0f, 120.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, spec_bytes);
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, pal_bytes);
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, kSpecRes);
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, kPalRes);
  const uint32_t kids[] = {kChart};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.component_redraw_count_for_node_id(kChart) == 1u);

  const Surface initial = paint_node(host, kChart, 200, 120);
  NV_CHECK(initial.drawn);
  const Rgba8 bg_px = initial.at(4, 6);
  NV_CHECK(bg_px.r < 30u && bg_px.g < 30u && bg_px.a > 240u);
  const Rgba8 bar0 = initial.at(52, 60);
  NV_CHECK(bar0.r > 220u && bar0.g < 70u && bar0.b < 70u);

  // Republishing palette resource triggers ResourceUsers-routed redraw and updates bar color.
  pal.series[0] = nv::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kChart) == 2u);
  const Surface recolored = paint_node(host, kChart, 200, 120);
  NV_CHECK(recolored.drawn && recolored.at(52, 60).g > 200u && recolored.at(52, 60).r < 70u);

  // Line chart: non-background vivid green series stroke pixels.
  nv::charts::ChartSpecEncoder line(nv::charts::ChartKind::Line, 0u);
  line.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nv::charts::ColorSlot::Series0, "Line")
      .data_point(0u, 0.0f, 20.0f)
      .data_point(0u, 1.0f, 80.0f)
      .data_point(0u, 2.0f, 40.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, line.finish());
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kChart) == 3u);
  const Surface line_s = paint_node(host, kChart, 200, 120);
  NV_CHECK(line_s.drawn);
  NV_CHECK(line_s.count_pixels([](Rgba8 c) { return c.a > 200u && c.g > 150u && c.g > c.r + 80u; }) > 25u);

  // Treemap chart: non-background blue and orange tile pixels distinct from dark surface/bg.
  nv::charts::ChartSpecEncoder tm(nv::charts::ChartKind::Treemap, 0u);
  tm.treemap_group(0u, nv::charts::ColorSlot::Series1, "Core")
      .treemap_tile(0u, 60.0f, nv::charts::ColorSlot::Series1, "A")
      .treemap_tile(0u, 40.0f, nv::charts::ColorSlot::Series2, "B");
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, tm.finish());
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kChart) == 4u);
  const Surface tm_s = paint_node(host, kChart, 200, 120);
  NV_CHECK(tm_s.drawn);
  NV_CHECK(tm_s.count_pixels([](Rgba8 c) { return c.a > 200u && c.b > c.r + 35u; }) > 200u);
  NV_CHECK(tm_s.count_pixels([](Rgba8 c) { return c.a > 200u && c.r > c.b + 35u; }) > 150u);

  // Heatmap chart: non-background green and blue cell pixels distinct from dark bg.
  nv::charts::ChartSpecEncoder hm(nv::charts::ChartKind::Heatmap, 0u);
  hm.heatmap_cell(0u, 0u, 1.0f, nv::charts::ColorSlot::Series0)
      .heatmap_cell(0u, 1u, 0.9f, nv::charts::ColorSlot::Series1);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, hm.finish());
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kChart) == 5u);
  const Surface hm_s = paint_node(host, kChart, 200, 120);
  NV_CHECK(hm_s.drawn);
  NV_CHECK(hm_s.count_pixels([](Rgba8 c) { return c.a > 200u && c.g > c.r + 35u; }) > 150u);
  NV_CHECK(hm_s.count_pixels([](Rgba8 c) { return c.a > 200u && c.b > c.r + 35u; }) > 150u);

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
  NV_CHECK(host.component_redraw_count_for_node_id(kChart) == 6u);
  const Surface with_chrome = paint_node(host, kChart, 200, 120);
  NV_CHECK(with_chrome.drawn && with_chrome.count_pixels([](Rgba8 c) { return c.g > 180u && c.r < 70u; }) > 120u);

  // Malformed spec bytes: redraws and paints nothing.
  std::vector<uint8_t> broken = spec_bytes;
  broken[12] ^= 0xFFu;
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, broken);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kChart) == 7u);
  NV_CHECK(!paint_node(host, kChart, 200, 120).drawn);

  w.detach(kChart, NV_TABLE_CHART_DESC);
  flush(host);
  NV_CHECK(!paint_node(host, kChart, 200, 120).drawn);
}
#endif

#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS
void test_gtk_full_sync_pruning() {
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

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  struct Case {
    uint32_t id;
    uint64_t key;
    std::unique_ptr<GtkPaintComponent> comp;
  };
  Case cases[] = {
      {kToggle, NV_TABLE_TOGGLE_DESC.key, nv::toggle_gtk::make_toggle_paint_component()},
      {kGauge, NV_TABLE_GAUGE_DESC.key, nv::gauge_gtk::make_gauge_paint_component()},
      {kProg, NV_TABLE_PROGRESS_DESC.key, nv::progress_gtk::make_progress_paint_component()},
      {kDate, NV_TABLE_DATE_TEXT_DESC.key, nv::date_text_gtk::make_date_text_paint_component()},
      {kChart, NV_TABLE_CHART_DESC.key, nv::charts_gtk::make_charts_paint_component()},
  };
  const auto paint_comp = [](GtkPaintComponent& comp, uint32_t nid, float ox = 0.0f, float oy = 0.0f) {
    Surface out(140, 100);
    cairo_t* cr = cairo_create(out.s);
    GtkPaintContext ctx{cr};
    out.drawn = comp.paint(ctx, nid, NvLayoutRect{ox, oy, 100.0f, 60.0f});
    cairo_destroy(cr);
    cairo_surface_flush(out.s);
    return out;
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
      NV_CHECK(paint_comp(*c.comp, nid).drawn);
    }
    NV_CHECK(inv_count == 5u);
  }

  // Full-sync resource refresh on charts even when resource_dirty_owners is empty.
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
    NV_CHECK(inv_count == 1u);
    const Surface s = paint_comp(*cases[4].comp, nid, 20.0f, 16.0f);
    NV_CHECK(s.drawn && s.at(4, 4).a == 0u);  // content_rect.x/y honored (top-left margin stays transparent)
    NV_CHECK(s.count_pixels([](Rgba8 c) { return c.g > 180u && c.r < 70u; }) > 100u);
  }

  // Detach all 5 tables, then pass EMPTY detached_owners: full=false keeps entries, full=true prunes all 5.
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
      NV_CHECK(inv_count == 0u && paint_comp(*c.comp, nid).drawn);
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, true);
      NV_CHECK(inv_count == 1u && !paint_comp(*c.comp, nid).drawn);
    }
  }
}
#endif

#if NV_MOD_CHARTS
void test_gtk_charts_canonical_parity() {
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

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto sample = [](const Surface& s) {
    return [&s](int x, int y) -> ct::Rgba8 {
      const Rgba8 c = s.at(x, y);
      return {c.r, c.g, c.b, c.a};
    };
  };
  std::string err;
  const Surface s_bar = paint_node(host, kChart, ct::kParityWidth, ct::kParityHeight);
  NV_CHECK(s_bar.drawn && ct::verify_canonical_stacked_bar(sample(s_bar), 4, &err));
  w.define_resource(kSpec, nv::charts::kChartSpecKind, ct::canonical_area_spec_bytes());
  flush(host);
  const Surface s_area = paint_node(host, kChart, ct::kParityWidth, ct::kParityHeight);
  NV_CHECK(s_area.drawn && ct::verify_canonical_area(sample(s_area), 4, &err));
  w.define_resource(kSpec, nv::charts::kChartSpecKind, ct::canonical_heatmap_spec_bytes());
  flush(host);
  const Surface s_heat = paint_node(host, kChart, ct::kParityWidth, ct::kParityHeight);
  NV_CHECK(s_heat.drawn && ct::verify_canonical_heatmap(sample(s_heat), 4, &err));
}
#endif

}  // namespace

void nv_test_gtk_components() {
#if NV_MOD_TOGGLE
  test_gtk_toggle();
#endif
#if NV_MOD_GAUGE
  test_gtk_gauge();
#endif
#if NV_MOD_PROGRESS
  test_gtk_progress();
#endif
#if NV_MOD_DATE_TEXT
  test_gtk_date_text();
#endif
#if NV_MOD_CHARTS
  test_gtk_charts();
  test_gtk_charts_canonical_parity();
#endif
#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS
  test_gtk_full_sync_pruning();
#endif
}
