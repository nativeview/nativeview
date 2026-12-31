// Windows host component-module parity tests (`toggle`, `gauge`, `progress`, `date-text`, `charts`):
// portable retained-tree + snapshot invalidation + ResourceUsers routing on every OS, plus
// Direct2D / DirectWrite scene painting compile+link coverage under `#if defined(_WIN32)`.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_CHARTS
#include <nv/charts/spec_encoder.hpp>
#endif

#if defined(_WIN32)
#include "../d2d_offscreen.hpp"
#endif

#include <cstdint>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

#if defined(_WIN32) && ((NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS) || NV_MOD_TEXT_INPUT)
struct Rgb {
  uint8_t r = 0u, g = 0u, b = 0u;
};

Rgb px_rgb(const Offscreen& s, UINT x, UINT y) {
  const uint32_t p = s.pixel(x, y);
  return {static_cast<uint8_t>((p >> 16u) & 0xFFu), static_cast<uint8_t>((p >> 8u) & 0xFFu),
          static_cast<uint8_t>(p & 0xFFu)};
}

template <class Pred>
size_t count_region(const Offscreen& s, UINT x0, UINT y0, UINT x1, UINT y1, Pred&& pred) {
  size_t n = 0u;
  for (UINT y = y0; y < y1; ++y) {
    for (UINT x = x0; x < x1; ++x) {
      if (pred(px_rgb(s, x, y))) ++n;
    }
  }
  return n;
}
#endif

#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS

void test_win_components_portable() {
  constexpr uint32_t kToggle = 2u, kGauge = 3u, kProg = 4u, kDate = 5u, kChart = 6u;
  constexpr uint32_t kSpecRes = 30u, kPalRes = 31u;

  nv::charts::ChartSpecEncoder bar(nv::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nv::charts::ColorSlot::Series0, "CPU")
      .data_point(0u, 0.0f, 80.0f)
      .data_point(0u, 1.0f, 40.0f);
  const std::vector<uint8_t> spec_bytes = bar.finish();
  nv::charts::ChartPalette pal = nv::charts::kDefaultDarkPalette;
  pal.bg = nv::charts::pack_rgba(12u, 12u, 16u);
  pal.surface = nv::charts::pack_rgba(16u, 16u, 20u);
  pal.series[0] = nv::charts::pack_rgba(255u, 40u, 40u);
  pal.series[1] = nv::charts::pack_rgba(40u, 120u, 255u);
  pal.series[2] = nv::charts::pack_rgba(255u, 160u, 20u);

  const uint32_t kids[] = {kToggle, kGauge, kProg, kDate, kChart};
  const auto init_scene = [&](h::Nv02Writer& w) {
    w.create(1u);
    w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
    w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

    w.create(kToggle);  // y = [0..32)
    sized(w, kToggle, 60.0f, 32.0f);
    w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 0u);
    w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));

    w.create(kGauge);  // y = [32..112)
    sized(w, kGauge, 80.0f, 80.0f);
    w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 75.0f);
    w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MAX, 100.0f);
    w.set(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_CIRCULAR);
    w.set(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_TINT, h::rgba(255, 59, 48));
    (void)w.set_str(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE_TEXT, "75%");

    w.create(kProg);  // y = [112..128)
    sized(w, kProg, 100.0f, 16.0f);
    w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 40.0f);
    w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
    w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));

    w.create(kDate);  // y = [128..156)
    sized(w, kDate, 140.0f, 28.0f);
    w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_DATE);
    w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
    w.set(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(225, 29, 72));
    w.set_f32(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 16.0f);

    w.create(kChart);  // y = [156..276)
    sized(w, kChart, 200.0f, 120.0f);
    w.define_resource(kSpecRes, nv::charts::kChartSpecKind, spec_bytes);
    w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
    w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, kSpecRes);
    w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, kPalRes);

    w.set_children(1u, kids);
  };

  // Zero-plugin host: all 5 nodes remain plain views with 0 redraws.
  {
    ScriptedApp plain_app;
    init_scene(plain_app.w);
    const auto plain_owner = make_host(WinHostConfig{.width = 240.0f, .height = 360.0f});
    NV_CHECK(plain_owner->attach_interface(&ScriptedApp::get_interface));
    for (const uint32_t id : kids) {
      const WinNodeVisual* v = plain_owner->visual_tree().find(id);
      NV_CHECK(v != nullptr && !v->active_paint.any() && v->redraw_count == 0u);
    }
  }

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  init_scene(w);

  const auto host_owner = make_host(WinHostConfig{.width = 240.0f, .height = 360.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const auto check_plugin = [&](uint32_t id, uint64_t expected_key) {
    const WinNodeVisual* v = host.visual_tree().find(id);
    NV_CHECK(v != nullptr && v->active_paint.any() && v->redraw_count == 1u);
    const WinPaintComponent* comp = host.visual_tree().components().paint_for_slot(v->primary_slot);
    NV_CHECK(comp != nullptr && comp->table_key() == expected_key);
  };
  check_plugin(kToggle, NV_TABLE_TOGGLE_DESC.key);
  check_plugin(kGauge, NV_TABLE_GAUGE_DESC.key);
  check_plugin(kProg, NV_TABLE_PROGRESS_DESC.key);
  check_plugin(kDate, NV_TABLE_DATE_TEXT_DESC.key);
  check_plugin(kChart, NV_TABLE_CHART_DESC.key);

#if defined(_WIN32)
  // State 1 pixel assertions: Toggle unchecked, Gauge circular + value_text, Progress determinate,
  // DateText date, and Chart Bar (red series).
  Offscreen s(240u, 360u);
  const auto render_now = [&]() {
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  };
  render_now();
  // Unchecked track is rgba(142, 142, 147, 96) over white -> ~rgb(212, 212, 214).
  const Rgb tog_right = px_rgb(s, 46u, 16u);
  NV_CHECK(tog_right.r > 190u && tog_right.r < 230u && tog_right.g > 190u && tog_right.g < 230u &&
            tog_right.b > 190u && tog_right.b < 230u);  // unchecked gray track on right
  const Rgb gauge_top = px_rgb(s, 40u, 38u);
  NV_CHECK(gauge_top.r > 200u && gauge_top.g < 100u);  // circular red arc
  NV_CHECK(count_region(s, 18u, 54u, 62u, 90u, [](Rgb c) { return c.r < 120u && c.g < 120u && c.b < 120u; }) > 10u);
  const Rgb prog_fill = px_rgb(s, 15u, 120u);
  NV_CHECK(prog_fill.b > 200u && prog_fill.r < 110u);
  const Rgb prog_track = px_rgb(s, 80u, 120u);
  NV_CHECK(prog_track.r > 150u && prog_track.b > 170u);
  NV_CHECK(count_region(s, 0u, 128u, 140u, 156u, [](Rgb c) { return c.r > 170u && c.g < 120u; }) > 20u);
  NV_CHECK(count_region(s, 0u, 156u, 200u, 276u, [](Rgb c) { return c.r > 200u && c.g < 80u; }) > 150u);
#endif

  // Unrelated visual mutation causes zero component redraws.
  w.set(kToggle, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  flush(host);
  NV_CHECK(host.visual_tree().find(kToggle)->redraw_count == 1u);

  // Mutate each module + republish chart palette via ResourceUsers.
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  w.set(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_LINEAR);
  w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 90.0f);
  w.set(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_TINT, h::rgba(0, 200, 83));
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 1u);
  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 0);
  (void)w.set_str(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_FALLBACK, "Done");
  pal.series[0] = nv::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
  flush(host);
  for (const uint32_t id : kids) {
    NV_CHECK(host.visual_tree().find(id)->redraw_count == 2u);
  }
#if defined(_WIN32)
  // State 2 pixel assertions: Toggle checked (green left), Gauge linear (green fill), Progress
  // indeterminate (center blue, left light), DateText fallback ("Done"), Chart Bar recolored green.
  render_now();
  const Rgb tog_left = px_rgb(s, 14u, 16u);
  NV_CHECK(tog_left.g > 170u && tog_left.r < 80u);
  const Rgb lin_fill = px_rgb(s, 40u, 72u);
  NV_CHECK(lin_fill.g > 170u && lin_fill.r < 80u);
  const Rgb ind_mid = px_rgb(s, 50u, 120u);
  const Rgb ind_left = px_rgb(s, 8u, 120u);
  NV_CHECK(ind_mid.b > 200u && ind_mid.r < 110u && ind_left.r > 150u);
  NV_CHECK(count_region(s, 0u, 128u, 140u, 156u, [](Rgb c) { return c.r > 170u && c.g < 120u; }) > 10u);
  NV_CHECK(count_region(s, 0u, 156u, 200u, 276u, [](Rgb c) { return c.g > 180u && c.r < 80u; }) > 150u);
#endif

  // Switch chart spec through Line, Treemap, and Heatmap (ResourceUsers-routed redraws).
  nv::charts::ChartSpecEncoder line(nv::charts::ChartKind::Line, 0u);
  line.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nv::charts::ColorSlot::Series0, "Line")
      .data_point(0u, 0.0f, 20.0f)
      .data_point(0u, 1.0f, 80.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, line.finish());
  flush(host);
  NV_CHECK(host.visual_tree().find(kChart)->redraw_count == 3u);
#if defined(_WIN32)
  render_now();
  NV_CHECK(count_region(s, 0u, 156u, 200u, 276u, [](Rgb c) { return c.g > 140u && c.g > c.r + 70u; }) > 20u);
#endif

  nv::charts::ChartSpecEncoder tm(nv::charts::ChartKind::Treemap, 0u);
  tm.treemap_group(0u, nv::charts::ColorSlot::Series1, "Core")
      .treemap_tile(0u, 60.0f, nv::charts::ColorSlot::Series1, "A")
      .treemap_tile(0u, 40.0f, nv::charts::ColorSlot::Series2, "B");
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, tm.finish());
  flush(host);
  NV_CHECK(host.visual_tree().find(kChart)->redraw_count == 4u);
#if defined(_WIN32)
  render_now();
  NV_CHECK(count_region(s, 0u, 156u, 200u, 276u, [](Rgb c) { return c.b > c.r + 35u; }) > 150u);
  NV_CHECK(count_region(s, 0u, 156u, 200u, 276u, [](Rgb c) { return c.r > c.b + 35u; }) > 100u);
#endif

  nv::charts::ChartSpecEncoder hm(nv::charts::ChartKind::Heatmap, 0u);
  hm.heatmap_cell(0u, 0u, 1.0f, nv::charts::ColorSlot::Series0)
      .heatmap_cell(0u, 1u, 0.9f, nv::charts::ColorSlot::Series1);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, hm.finish());
  flush(host);
  NV_CHECK(host.visual_tree().find(kChart)->redraw_count == 5u);
#if defined(_WIN32)
  render_now();
  NV_CHECK(count_region(s, 0u, 156u, 200u, 276u, [](Rgb c) { return c.g > c.r + 35u; }) > 100u);
  NV_CHECK(count_region(s, 0u, 156u, 200u, 276u, [](Rgb c) { return c.b > c.r + 35u; }) > 100u);
#endif

  // Full-sync pruning + resource refresh check across all 5 Windows PaintComponent plugins.
  struct Case {
    uint32_t id;
    uint64_t key;
    std::unique_ptr<WinPaintComponent> comp;
  };
  Case cases[] = {
      {kToggle, NV_TABLE_TOGGLE_DESC.key, nv::toggle_windows::make_toggle_paint_component()},
      {kGauge, NV_TABLE_GAUGE_DESC.key, nv::gauge_windows::make_gauge_paint_component()},
      {kProg, NV_TABLE_PROGRESS_DESC.key, nv::progress_windows::make_progress_paint_component()},
      {kDate, NV_TABLE_DATE_TEXT_DESC.key, nv::date_text_windows::make_date_text_paint_component()},
      {kChart, NV_TABLE_CHART_DESC.key, nv::charts_windows::make_charts_paint_component()},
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
    }
    NV_CHECK(inv_count == 5u);
  }

  // Full-sync resource refresh on charts with empty resource_dirty_owners.
  pal.series[0] = nv::charts::pack_rgba(250u, 200u, 30u);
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
  }

  // Detaching every component table restores plain views and full=true prunes cached entries
  // even when detached_owners is empty (a second full=true call emits 0 invalidations).
  w.detach(kToggle, NV_TABLE_TOGGLE_DESC);
  w.detach(kGauge, NV_TABLE_GAUGE_DESC);
  w.detach(kProg, NV_TABLE_PROGRESS_DESC);
  w.detach(kDate, NV_TABLE_DATE_TEXT_DESC);
  w.detach(kChart, NV_TABLE_CHART_DESC);
  flush(host);
  for (const uint32_t id : kids) {
    const WinNodeVisual* v = host.visual_tree().find(id);
    NV_CHECK(v != nullptr && !v->active_paint.any());
  }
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
      inv_count = 0u;
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, false);
      NV_CHECK(inv_count == 0u);
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, true);
      NV_CHECK(inv_count == 1u);
      inv_count = 0u;
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, true);
      NV_CHECK(inv_count == 0u);
    }
  }
}

void test_win_components_parity_edges() {
  constexpr uint32_t kToggle = 2u, kToggleChild = 3u, kGauge = 4u, kProg = 5u, kDate = 6u, kChart = 7u;
  constexpr uint32_t kSpecRes = 50u, kPalRes = 51u;
  nv::charts::ChartSpecEncoder bar(nv::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f).series_meta(0u, nv::charts::ColorSlot::Series0, "CPU").data_point(0u, 0.0f, 60.0f);

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(10, 20, 200));

  w.create(kToggle);
  sized(w, kToggle, 60.0f, 32.0f);
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DISABLED, 1u);
  w.create(kToggleChild);
  sized(w, kToggleChild, 20.0f, 20.0f);
  const uint32_t t_kids[] = {kToggleChild};
  w.set_children(kToggle, t_kids);

  w.create(kGauge);  // no explicit tint -> inherits ancestor Typography color
  sized(w, kGauge, 80.0f, 20.0f);
  w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 50.0f);
  w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MAX, 100.0f);
  w.set(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_LINEAR);

  w.create(kProg);
  sized(w, kProg, 100.0f, 16.0f);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_END_S, 2000000000LL);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u);

  w.create(kDate);
  sized(w, kDate, 140.0f, 28.0f);
  w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_RELATIVE);
  w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
  w.set(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_ALIGN, NV_TEXT_ALIGN_END);

  w.create(kChart);
  sized(w, kChart, 200.0f, 120.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, bar.finish());
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(nv::charts::kDefaultDarkPalette));
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, kSpecRes);
  w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, kPalRes);
  const uint32_t kids[] = {kToggle, kGauge, kProg, kDate, kChart};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 240.0f, .height = 360.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  // Child-only display:none mutation flips Toggle defer_to_children without touching Toggle table.
  const uint64_t tog_r0 = host.visual_tree().find(kToggle)->redraw_count;
  w.set(kToggleChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(host.visual_tree().find(kToggle)->redraw_count == tog_r0 + 1u);

  // Ancestor Typography mutation invalidates Gauge, Progress (inherited tint), and DateText.
  const uint64_t g_r0 = host.visual_tree().find(kGauge)->redraw_count;
  const uint64_t p_r0 = host.visual_tree().find(kProg)->redraw_count;
  const uint64_t d_r0 = host.visual_tree().find(kDate)->redraw_count;
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(220, 38, 38));
  flush(host);
  NV_CHECK(host.visual_tree().find(kGauge)->redraw_count == g_r0 + 1u);
  NV_CHECK(host.visual_tree().find(kProg)->redraw_count == p_r0 + 1u);
  NV_CHECK(host.visual_tree().find(kDate)->redraw_count == d_r0 + 1u);

  // Live 1 Hz paint invalidation ticks both timer Progress and relative DateText, then stops on detach.
  NV_CHECK(host.has_live_paint());
  const uint64_t p_live0 = host.visual_tree().find(kProg)->redraw_count;
  const uint64_t d_live0 = host.visual_tree().find(kDate)->redraw_count;
  NV_CHECK(host.tick_live_paint());
  NV_CHECK(host.visual_tree().find(kProg)->redraw_count == p_live0 + 1u);
  NV_CHECK(host.visual_tree().find(kDate)->redraw_count == d_live0 + 1u);

  // Chart chrome flags (show_axes / show_grid / show_legend) spec update triggers redraw.
  const uint64_t c_r0 = host.visual_tree().find(kChart)->redraw_count;
  nv::charts::ChartSpecEncoder chrome(nv::charts::ChartKind::Bar,
                                       nv::charts::kChartFlagShowAxes | nv::charts::kChartFlagShowGrid |
                                           nv::charts::kChartFlagShowLegend);
  chrome.y_bounds(0.0f, 100.0f)
      .x_title("Day")
      .y_title("Pct")
      .series_meta(0u, nv::charts::ColorSlot::Series0, "CPU")
      .data_point(0u, 0.0f, 60.0f);
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, chrome.finish());
  flush(host);
  NV_CHECK(host.visual_tree().find(kChart)->redraw_count == c_r0 + 1u);

  w.detach(kProg, NV_TABLE_PROGRESS_DESC);
  w.detach(kDate, NV_TABLE_DATE_TEXT_DESC);
  flush(host);
  NV_CHECK(!host.has_live_paint() && !host.tick_live_paint());
}
#endif

#if NV_MOD_TEXT_INPUT
void test_win_text_input_chrome_and_offscreen() {
  constexpr uint32_t kWrap = 2u, kVal = 3u, kPh = 4u, kPw = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  w.create(kWrap);
  w.set(kWrap, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(20, 40, 200));

  w.create(kVal);
  sized(w, kVal, 160.0f, 32.0f);
  (void)w.set_str(kVal, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "Hello");
  (void)w.set_str(kVal, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Name");

  w.create(kPh);
  sized(w, kPh, 160.0f, 32.0f);
  (void)w.set_str(kPh, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Hint");

  w.create(kPw);
  sized(w, kPw, 160.0f, 32.0f);
  w.set_bool(kPw, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  (void)w.set_str(kPw, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "secret");

  const uint32_t w_kids[] = {kVal, kPh, kPw};
  w.set_children(kWrap, w_kids);
  const uint32_t r_kids[] = {kWrap};
  w.set_children(1u, r_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 140.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(nv::text_input_windows::text_input_count(host.visual_tree()) == 3u);
  const auto* snap = nv::text_input_windows::text_input_snapshot(host.visual_tree(), kVal);
  NV_CHECK(snap != nullptr && snap->value == "Hello" && snap->placeholder == "Name");

  // Chrome-only incremental updates: disabled, visual.background, direct & inherited typography.
  const uint64_t r0 = host.visual_tree().find(kVal)->redraw_count;
  NV_CHECK(r0 >= 1u);
  w.set_bool(kVal, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  w.set(kVal, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(240, 240, 245));
  flush(host);
  const WinNodeVisual* v = host.visual_tree().find(kVal);
  NV_CHECK(v != nullptr && v->interaction.disabled && v->visual.background == h::rgba(240, 240, 245));
  NV_CHECK(nv::text_input_windows::text_input_snapshot(host.visual_tree(), kVal)->placeholder == "Name");

  w.set_f32(kVal, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 18.0f);
  flush(host);
  const uint64_t r1 = host.visual_tree().find(kVal)->redraw_count;
  NV_CHECK(host.visual_tree().find(kVal)->text_style.font_size == 18.0f && r1 > r0);

  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(200, 20, 20));
  flush(host);
  NV_CHECK(host.visual_tree().find(kVal)->text_style.color == h::rgba(200, 20, 20));
  NV_CHECK(host.visual_tree().find(kVal)->redraw_count > r1);

#if defined(_WIN32)
  // Direct2D offscreen paint (`offscreen=true`): value, placeholder, and password bullets render.
  Offscreen s(200u, 140u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache,
                                            nullptr, true)));
  NV_CHECK(count_region(s, 0u, 0u, 160u, 32u, [](Rgb c) { return c.r > 140u && c.b < 140u; }) > 15u);
  NV_CHECK(count_region(s, 0u, 32u, 160u, 64u, [](Rgb c) { return c.r > c.b + 15u; }) > 10u);
  NV_CHECK(count_region(s, 0u, 64u, 160u, 96u, [](Rgb c) { return c.r > 140u && c.b < 140u; }) > 15u);
#endif
}
#endif

#if NV_MOD_BUTTON
void test_win_pressable_semantics_input_and_disabled() {
  constexpr uint32_t kParent = 2u, kPress = 3u, kChild = 4u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  sized(w, kParent, 240.0f, 100.0f);
  w.create(kPress);
  sized(w, kPress, 140.0f, 40.0f);
  w.set(kPress, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(37, 99, 235));
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_SUBMIT);
  w.set_bool(kPress, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_events(kPress, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));
  w.create(kChild);
  sized(w, kChild, 80.0f, 20.0f);
  w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(34, 197, 94));
  const uint32_t p_kids[] = {kChild};
  w.set_children(kPress, p_kids);
  const uint32_t par_kids[] = {kPress};
  w.set_children(kParent, par_kids);
  const uint32_t r_kids[] = {kParent};
  w.set_children(1u, r_kids);

  const auto host_owner = make_host(WinHostConfig{.width = 240.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto count_presses = [&](size_t from) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kPress && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
        ++n;
      }
    }
    return n;
  };

  NV_CHECK(nv::button_windows::pressable_count(host.visual_tree()) == 1u);
  const auto* st = nv::button_windows::pressable_state(host.visual_tree(), kPress);
  NV_CHECK(st != nullptr && st->role == NV_BUTTON_ROLE_SUBMIT && !st->effective_disabled() && !st->loading);
  const WinNodeVisual* pv = host.visual_tree().find(kPress);
  NV_CHECK(pv != nullptr && pv->native_view.hwnd == nullptr && pv->children.size() == 1u);
  NV_CHECK(pv->native_semantics.default_role == static_cast<uint8_t>(NV_ARIA_ROLE_BUTTON));
  NV_CHECK(!pv->native_semantics.disabled && !pv->native_semantics.busy && pv->native_semantics.focusable == true);
  NV_CHECK(!host.is_node_disabled(kPress));
  uint8_t sem_dis = 9u, sem_busy = 9u;
  int16_t sem_role = -9;
  int8_t sem_foc = -9;
  NV_CHECK(nv::win::lookup_native_semantics(&host.visual_tree(), kPress, &sem_dis, &sem_busy, &sem_role, &sem_foc) == 1);
  NV_CHECK(sem_dis == 0u && sem_busy == 0u && sem_role == static_cast<int16_t>(NV_ARIA_ROLE_BUTTON) && sem_foc == 1);
  NV_CHECK(nv::win::lookup_native_semantics(&host.visual_tree(), kChild, &sem_dis, &sem_busy, &sem_role, &sem_foc) == 0);

  // Pointer press + release dispatches Press once.
  size_t ev0 = app.events.size();
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
  NV_CHECK(count_presses(ev0) == 1u);

  // Focus + Enter and Space keyboard activation.
  NV_CHECK(host.focus_target(20.0f, 20.0f) == kPress);
  (void)host.set_focused_node(kPress);
  NV_CHECK(host.focused_node() == kPress);
  ev0 = app.events.size();
  (void)host.handle_key(true, "Enter", "Enter");
  (void)host.handle_key(true, " ", "Space");
  NV_CHECK(count_presses(ev0) == 2u);

  // UIA Click action activates when enabled.
  WinNativeA11yAction click_action{};
  click_action.kind = WinA11yActionKind::Click;
  ev0 = app.events.size();
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kPress, click_action));
  NV_CHECK(count_presses(ev0) == 1u);

  // Pressable.disabled (without Interaction.disabled) blocks focus, pointer, keyboard, and UIA Click.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 1u);
  flush(host);
  NV_CHECK(host.is_node_disabled(kPress));
  (void)host.set_focused_node(0u);
  NV_CHECK(!host.set_focused_node(kPress));
  ev0 = app.events.size();
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 20.0f, 20.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
  (void)host.handle_key(true, "Enter", "Enter");
  NV_CHECK(host.visual_tree().handle_native_a11y_action(kPress, click_action));
  NV_CHECK(count_presses(ev0) == 0u);

  // Loading sets busy + disabled and blocks presses; ancestor Interaction.disabled propagates.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 0u);
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 1u);
  flush(host);
  const WinNodeVisual* lv = host.visual_tree().find(kPress);
  NV_CHECK(lv != nullptr && lv->native_semantics.disabled && lv->native_semantics.busy);
  NV_CHECK(host.is_node_disabled(kPress));
  NV_CHECK(nv::win::lookup_native_semantics(&host.visual_tree(), kPress, &sem_dis, &sem_busy, &sem_role, &sem_foc) == 1);
  NV_CHECK(sem_dis == 1u && sem_busy == 1u && sem_role == static_cast<int16_t>(NV_ARIA_ROLE_BUTTON) && sem_foc == 0);

  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 0u);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(host.is_node_disabled(kPress));
  NV_CHECK(nv::button_windows::pressable_state(host.visual_tree(), kPress)->core_disabled);

  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(!host.is_node_disabled(kPress));

  // Detaching nv.pressable clears plugin state and UIA native semantics lookup.
  w.detach(kPress, NV_TABLE_PRESSABLE_DESC);
  flush(host);
  NV_CHECK(nv::button_windows::pressable_count(host.visual_tree()) == 0u);
  NV_CHECK(nv::win::lookup_native_semantics(&host.visual_tree(), kPress, &sem_dis, &sem_busy, &sem_role, &sem_foc) == 0);
}
#endif

}  // namespace

void nv_test_win_components() {
#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS
  test_win_components_portable();
  test_win_components_parity_edges();
#endif
#if NV_MOD_TEXT_INPUT
  test_win_text_input_chrome_and_offscreen();
#endif
#if NV_MOD_BUTTON
  test_win_pressable_semantics_input_and_disabled();
#endif
}
