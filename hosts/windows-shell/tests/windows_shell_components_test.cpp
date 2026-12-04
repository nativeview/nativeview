// Windows host component-module parity tests (`toggle`, `gauge`, `progress`, `date-text`, `charts`):
// portable retained-tree + snapshot invalidation + ResourceUsers routing on every OS, plus
// Direct2D / DirectWrite scene painting compile+link coverage under `#if defined(_WIN32)`.
#include "windows_test_helpers.hpp"
#include "nve_host_modules.generated.h"

#if NVE_MOD_CHARTS
#include <nve/charts/spec_encoder.hpp>
#endif

#if defined(_WIN32)
#include "windows_d2d_offscreen.hpp"
#endif

#include <cstdint>
#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace h = nve::host;

#if NVE_MOD_TOGGLE && NVE_MOD_GAUGE && NVE_MOD_PROGRESS && NVE_MOD_DATE_TEXT && NVE_MOD_CHARTS
void test_win_components_portable() {
  constexpr uint32_t kToggle = 2u, kGauge = 3u, kProg = 4u, kDate = 5u, kChart = 6u;
  constexpr uint32_t kSpecRes = 30u, kPalRes = 31u;

  nve::charts::ChartSpecEncoder bar(nve::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nve::charts::ColorSlot::Series0, "CPU")
      .data_point(0u, 0.0f, 80.0f)
      .data_point(0u, 1.0f, 40.0f);
  const std::vector<uint8_t> spec_bytes = bar.finish();
  nve::charts::ChartPalette pal = nve::charts::kDefaultDarkPalette;
  pal.bg = nve::charts::pack_rgba(12u, 12u, 16u);
  pal.surface = nve::charts::pack_rgba(16u, 16u, 20u);
  pal.series[0] = nve::charts::pack_rgba(255u, 40u, 40u);
  pal.series[1] = nve::charts::pack_rgba(40u, 120u, 255u);
  pal.series[2] = nve::charts::pack_rgba(255u, 160u, 20u);

  const uint32_t kids[] = {kToggle, kGauge, kProg, kDate, kChart};
  const auto init_scene = [&](h::Nve2Writer& w) {
    w.create(1u);

    w.create(kToggle);
    sized(w, kToggle, 60.0f, 32.0f);
    w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_CHECKED, 0u);

    w.create(kGauge);
    sized(w, kGauge, 80.0f, 80.0f);
    w.set_f32(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 60.0f);
    w.set_f32(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MAX, 100.0f);
    (void)w.set_str(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE_TEXT, "60%");

    w.create(kProg);
    sized(w, kProg, 100.0f, 16.0f);
    w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_VALUE, 30.0f);
    w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TOTAL, 100.0f);

    w.create(kDate);
    sized(w, kDate, 120.0f, 28.0f);
    w.set(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_MODE, NVE_DATE_TEXT_MODE_DATE);
    w.set_i64(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);

    w.create(kChart);
    sized(w, kChart, 200.0f, 120.0f);
    w.define_resource(kSpecRes, nve::charts::kChartSpecKind, spec_bytes);
    w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
    w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_SPEC, kSpecRes);
    w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_PALETTE, kPalRes);

    w.set_children(1u, kids);
  };

  // Zero-plugin host: all 5 nodes remain plain views with 0 redraws.
  {
    ScriptedApp plain_app;
    init_scene(plain_app.w);
    const auto plain_owner = make_host();
    NVE_CHECK(plain_owner->attach_interface(&ScriptedApp::get_interface));
    for (const uint32_t id : kids) {
      const WinNodeVisual* v = plain_owner->visual_tree().find(id);
      NVE_CHECK(v != nullptr && !v->active_paint.any() && v->redraw_count == 0u);
    }
  }

  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  init_scene(w);

  const auto host_owner = make_host(WinHostConfig{.width = 240.0f, .height = 300.0f});
  NveWinHost& host = *host_owner;
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const auto check_plugin = [&](uint32_t id, uint64_t expected_key) {
    const WinNodeVisual* v = host.visual_tree().find(id);
    NVE_CHECK(v != nullptr && v->active_paint.any() && v->redraw_count == 1u);
    const WinPaintComponent* comp = host.visual_tree().components().paint_for_slot(v->primary_slot);
    NVE_CHECK(comp != nullptr && comp->table_key() == expected_key);
  };
  check_plugin(kToggle, NVE_TABLE_TOGGLE_DESC.key);
  check_plugin(kGauge, NVE_TABLE_GAUGE_DESC.key);
  check_plugin(kProg, NVE_TABLE_PROGRESS_DESC.key);
  check_plugin(kDate, NVE_TABLE_DATE_TEXT_DESC.key);
  check_plugin(kChart, NVE_TABLE_CHART_DESC.key);

  // Unrelated visual mutation causes zero component redraws.
  w.set(kToggle, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(10, 20, 30));
  flush(host);
  NVE_CHECK(host.visual_tree().find(kToggle)->redraw_count == 1u);

  // Mutate each module + republish chart palette via ResourceUsers.
  w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_CHECKED, 1u);
  w.set_f32(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 90.0f);
  w.set(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_INDETERMINATE, 1u);
  w.set_i64(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 0);
  (void)w.set_str(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_FALLBACK, "Done");
  pal.series[0] = nve::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
  flush(host);
  for (const uint32_t id : kids) {
    NVE_CHECK(host.visual_tree().find(id)->redraw_count == 2u);
  }

  // Switch chart spec through Line, Treemap, and Heatmap (ResourceUsers-routed redraws).
  nve::charts::ChartSpecEncoder line(nve::charts::ChartKind::Line, 0u);
  line.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nve::charts::ColorSlot::Series0, "Line")
      .data_point(0u, 0.0f, 20.0f)
      .data_point(0u, 1.0f, 80.0f);
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, line.finish());
  flush(host);
  NVE_CHECK(host.visual_tree().find(kChart)->redraw_count == 3u);

  nve::charts::ChartSpecEncoder tm(nve::charts::ChartKind::Treemap, 0u);
  tm.treemap_group(0u, nve::charts::ColorSlot::Series1, "Core")
      .treemap_tile(0u, 60.0f, nve::charts::ColorSlot::Series1, "A")
      .treemap_tile(0u, 40.0f, nve::charts::ColorSlot::Series2, "B");
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, tm.finish());
  flush(host);
  NVE_CHECK(host.visual_tree().find(kChart)->redraw_count == 4u);

  nve::charts::ChartSpecEncoder hm(nve::charts::ChartKind::Heatmap, 0u);
  hm.heatmap_cell(0u, 0u, 1.0f, nve::charts::ColorSlot::Series0)
      .heatmap_cell(0u, 1u, 0.9f, nve::charts::ColorSlot::Series1);
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, hm.finish());
  flush(host);
  NVE_CHECK(host.visual_tree().find(kChart)->redraw_count == 5u);

#if defined(_WIN32)
  // Full Direct2D + DirectWrite scene render pass exercising all 5 plugins end-to-end.
  Offscreen s(240u, 300u);
  NVE_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
#endif

  // Full-sync pruning + resource refresh check across all 5 Windows PaintComponent plugins.
  struct Case {
    uint32_t id;
    uint64_t key;
    std::unique_ptr<WinPaintComponent> comp;
  };
  Case cases[] = {
      {kToggle, NVE_TABLE_TOGGLE_DESC.key, nve::toggle_windows::make_toggle_paint_component()},
      {kGauge, NVE_TABLE_GAUGE_DESC.key, nve::gauge_windows::make_gauge_paint_component()},
      {kProg, NVE_TABLE_PROGRESS_DESC.key, nve::progress_windows::make_progress_paint_component()},
      {kDate, NVE_TABLE_DATE_TEXT_DESC.key, nve::date_text_windows::make_date_text_paint_component()},
      {kChart, NVE_TABLE_CHART_DESC.key, nve::charts_windows::make_charts_paint_component()},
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
    }
    NVE_CHECK(inv_count == 5u);
  }

  // Full-sync resource refresh on charts with empty resource_dirty_owners.
  pal.series[0] = nve::charts::pack_rgba(250u, 200u, 30u);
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
    NVE_CHECK(inv_count == 1u);
  }

  // Detaching every component table restores plain views and full=true prunes cached entries
  // even when detached_owners is empty (a second full=true call emits 0 invalidations).
  w.detach(kToggle, NVE_TABLE_TOGGLE_DESC);
  w.detach(kGauge, NVE_TABLE_GAUGE_DESC);
  w.detach(kProg, NVE_TABLE_PROGRESS_DESC);
  w.detach(kDate, NVE_TABLE_DATE_TEXT_DESC);
  w.detach(kChart, NVE_TABLE_CHART_DESC);
  flush(host);
  for (const uint32_t id : kids) {
    const WinNodeVisual* v = host.visual_tree().find(id);
    NVE_CHECK(v != nullptr && !v->active_paint.any());
  }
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
      inv_count = 0u;
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, false);
      NVE_CHECK(inv_count == 0u);
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, true);
      NVE_CHECK(inv_count == 1u);
      inv_count = 0u;
      c.comp->prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, res, inv, true);
      NVE_CHECK(inv_count == 0u);
    }
  }
}
#endif

}  // namespace

void nve_test_win_components() {
#if NVE_MOD_TOGGLE && NVE_MOD_GAUGE && NVE_MOD_PROGRESS && NVE_MOD_DATE_TEXT && NVE_MOD_CHARTS
  test_win_components_portable();
#endif
}
