// Qt Quick component-module parity tests (`toggle`, `gauge`, `progress`, `date-text`, `charts`):
// verifies all 5 shared `QPainter` plugins rasterize into the Qt Quick scene graph via
// `NVE_MODULES`, update on table/resource mutations, and stay no-op when unregistered.
#include "nve_host_modules.generated.h"
#include "qt_quick_helpers.hpp"

#if NVE_MOD_CHARTS
#include <nve/charts/spec_encoder.hpp>
#endif
#if NVE_MOD_TEXT_INPUT
#include <nve/text_input/qt/text_input_component.hpp>
#endif

#include <cstdint>
#include <vector>

namespace {

using namespace nve::qt;
using namespace nve::qt::test;
namespace h = nve::host;

#if NVE_MOD_TOGGLE && NVE_MOD_GAUGE && NVE_MOD_PROGRESS && NVE_MOD_DATE_TEXT && NVE_MOD_CHARTS
void test_quick_all_five_components() {
  constexpr uint32_t kToggle = 2u, kGauge = 3u, kProg = 4u, kDate = 5u, kChart = 6u;
  constexpr uint32_t kSpecRes = 20u, kPalRes = 21u;

  nve::charts::ChartSpecEncoder bar(nve::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nve::charts::ColorSlot::Series0, "S0")
      .data_point(0u, 0.0f, 100.0f);
  const std::vector<uint8_t> spec_bytes = bar.finish();
  nve::charts::ChartPalette pal = nve::charts::kDefaultDarkPalette;
  pal.bg = nve::charts::pack_rgba(12u, 12u, 16u);
  pal.surface = nve::charts::pack_rgba(16u, 16u, 20u);
  pal.series[0] = nve::charts::pack_rgba(255u, 40u, 40u);
  pal.series[1] = nve::charts::pack_rgba(40u, 120u, 255u);
  pal.series[2] = nve::charts::pack_rgba(255u, 160u, 20u);

  const auto init_scene = [&](h::Nve2Writer& w) {
    w.create(1u);
    w.set(1u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
    w.set(1u, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_FLEX_DIRECTION, NVE_FLEX_DIRECTION_COLUMN);

    w.create(kToggle);
    size_node(w, kToggle, 72.0f, 40.0f);
    w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_CHECKED, 1u);
    w.set(kToggle, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));

    w.create(kGauge);
    size_node(w, kGauge, 100.0f, 20.0f);
    w.set_f32(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_VALUE, 80.0f);
    w.set_f32(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_MAX, 100.0f);
    w.set(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_STYLE, NVE_GAUGE_STYLE_LINEAR);
    w.set(kGauge, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_TINT, h::rgba(255, 59, 48));

    w.create(kProg);
    size_node(w, kProg, 100.0f, 16.0f);
    w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_VALUE, 60.0f);
    w.set_f32(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TOTAL, 100.0f);
    w.set(kProg, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));

    w.create(kDate);
    size_node(w, kDate, 140.0f, 28.0f);
    w.set(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_MODE, NVE_DATE_TEXT_MODE_DATE);
    w.set_i64(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
    w.set(kDate, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(15, 23, 42));

    w.create(kChart);
    size_node(w, kChart, 160.0f, 96.0f);
    w.define_resource(kSpecRes, nve::charts::kChartSpecKind, spec_bytes);
    w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
    w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_SPEC, kSpecRes);
    w.set(kChart, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_PALETTE, kPalRes);

    const uint32_t kids[] = {kToggle, kGauge, kProg, kDate, kChart};
    w.set_children(1u, kids);
  };

  // Zero-plugin QuickHarness: 0 component rasterizations.
  {
    ScriptedApp plain_app;
    init_scene(plain_app.w);
    QuickHarness q(QSize(200, 220));
    NVE_CHECK(q.item->host().attach_interface(&ScriptedApp::get_interface));
    (void)q.grab();
    NVE_CHECK(q.item->sceneGraphStats().componentRasterizations == 0u);
  }

  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  init_scene(w);

  QuickHarness q(QSize(200, 220));
  ProbeItem& item = *q.item;
  nve::host_modules::register_component_plugins(item.host());
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();
  NVE_CHECK(item.sceneGraphStats().componentRasterizations == 5u);

  // Toggle green track (row 0..40), Gauge red bar (row 40..60), Progress blue bar (row 60..76),
  // DateText dark slate glyphs (row 76..104), Chart red bar (row 104..200).
  NVE_CHECK(img.pixelColor(20, 20).green() > 180 && img.pixelColor(20, 20).red() < 60);
  NVE_CHECK(img.pixelColor(25, 50).red() > 220 && img.pixelColor(25, 50).green() < 80);
  NVE_CHECK(img.pixelColor(25, 68).blue() > 220 && img.pixelColor(25, 68).red() < 80);
  size_t date_glyph_px = 0u;
  for (int y = 76; y < 104; ++y) {
    for (int x = 0; x < 140; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.red() < 120 && c.green() < 120 && c.blue() < 140) ++date_glyph_px;
    }
  }
  NVE_CHECK(date_glyph_px > 20u);
  NVE_CHECK(img.pixelColor(80, 150).red() > 220 && img.pixelColor(80, 150).green() < 70);

  // Mutate chart palette resource -> re-rasterizes chart in green.
  pal.series[0] = nve::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nve::charts::kChartPaletteKind, nve::charts::encode_palette(pal));
  flush(item.host());
  const QImage img2 = q.grab();
  NVE_CHECK(item.sceneGraphStats().componentRasterizations == 6u);
  NVE_CHECK(img2.pixelColor(80, 150).green() > 200 && img2.pixelColor(80, 150).red() < 70);

  // Switch chart spec to Treemap and verify non-background blue & orange tile pixels inside chart rect.
  nve::charts::ChartSpecEncoder tm(nve::charts::ChartKind::Treemap, 0u);
  tm.treemap_group(0u, nve::charts::ColorSlot::Series1, "Core")
      .treemap_tile(0u, 60.0f, nve::charts::ColorSlot::Series1, "A")
      .treemap_tile(0u, 40.0f, nve::charts::ColorSlot::Series2, "B");
  w.define_resource(kSpecRes, nve::charts::kChartSpecKind, tm.finish());
  flush(item.host());
  const QImage img3 = q.grab();
  NVE_CHECK(item.sceneGraphStats().componentRasterizations == 7u);
  size_t blue_px = 0u, orange_px = 0u;
  for (int y = 104; y < 200; ++y) {
    for (int x = 0; x < 160; ++x) {
      const QColor c = img3.pixelColor(x, y);
      if (c.blue() > c.red() + 35) ++blue_px;
      if (c.red() > c.blue() + 35) ++orange_px;
    }
  }
  NVE_CHECK(blue_px > 120u && orange_px > 100u);

  // Ancestor Typography color change invalidates DateText; Timer mode drives live paint timer on Quick item.
  w.detach(kDate, NVE_TABLE_TYPOGRAPHY_DESC);
  w.set(1u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(220, 38, 38));
  flush(item.host());
  const QImage img4 = q.grab();
  size_t red_date_px = 0u;
  for (int y = 76; y < 104; ++y) {
    for (int x = 0; x < 140; ++x) {
      const QColor c = img4.pixelColor(x, y);
      if (c.red() > 160 && c.green() < 110 && c.blue() < 110) ++red_date_px;
    }
  }
  NVE_CHECK(red_date_px > 15u);

  NVE_CHECK(!item.host().has_live_paint_timer());
  w.set(kDate, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_MODE, NVE_DATE_TEXT_MODE_TIMER);
  flush(item.host());
  NVE_CHECK(item.host().has_live_paint_timer());
  const uint64_t rast_before = item.sceneGraphStats().componentRasterizations;
  NVE_CHECK(item.host().tick_live_paint());
  (void)q.grab();
  NVE_CHECK(item.sceneGraphStats().componentRasterizations > rast_before);
  w.detach(kDate, NVE_TABLE_DATE_TEXT_DESC);
  flush(item.host());
  NVE_CHECK(!item.host().has_live_paint_timer());
}
#endif

#if NVE_MOD_TEXT_INPUT
void test_quick_text_input_chrome_only_updates() {
  constexpr uint32_t kWrap = 2u, kInput = 3u;
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kWrap);
  size_node(w, kWrap, 220.0f, 60.0f);
  w.set(kWrap, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(20, 40, 80));
  w.create(kInput);
  size_node(w, kInput, 200.0f, 32.0f);
  (void)w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "abc");
  (void)w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_PLACEHOLDER, "Type here");
  w.set_bool(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_MULTILINE, true);
  const uint32_t w_kids[] = {kInput};
  w.set_children(kWrap, w_kids);
  const uint32_t r_kids[] = {kWrap};
  w.set_children(1u, r_kids);

  QuickHarness q(QSize(240, 80));
  ProbeItem& item = *q.item;
  nve::host_modules::register_component_plugins(item.host());
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  spin();
  (void)q.grab();

  const auto check_semantics_preserved = [&](const char* expected_label, bool expected_disabled) {
    const auto sem = item.accessibilityInfoForNodeId(kInput);
    NVE_CHECK(sem.has_value());
    NVE_CHECK(sem->role == QAccessible::EditableText && sem->placeholder == "Type here");
    NVE_CHECK(sem->multiline && !sem->secure && !sem->read_only && sem->focusable);
    NVE_CHECK(sem->disabled == expected_disabled && sem->label == expected_label);
  };
  check_semantics_preserved("Type here", false);

  // 1. Chrome-only `interaction.disabled` without touching `nve.text_input`.
  q.click(q.center(kInput));
  NVE_CHECK(item.focusedNodeId() == kInput && item.inputMethodQuery(Qt::ImEnabled).toBool());
  w.set_bool(kInput, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_DISABLED, true);
  flush(item.host());
  check_semantics_preserved("Type here", true);
  NVE_CHECK(!item.inputMethodQuery(Qt::ImEnabled).toBool());
  q.type(QStringLiteral("z"));
  NVE_CHECK(item.nodeText(kInput) == "abc");

  w.set_bool(kInput, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_DISABLED, false);
  flush(item.host());
  check_semantics_preserved("Type here", false);

  // 2. Chrome-only `visual.background` and `accessibility.label`.
  w.set(kInput, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(240, 245, 250));
  (void)w.set_str(kInput, NVE_TABLE_ACCESSIBILITY_DESC, NVE_TABLE_ACCESSIBILITY_LABEL, "Bio");
  flush(item.host());
  check_semantics_preserved("Bio", false);

  // 3. Direct `nve.typography` and inherited ancestor `nve.typography` repaint the mounted input.
  (void)q.grab();
  const uint64_t p0 = nve::text_input_qt::quick_paint_count_for_node(item, kInput);
  w.set_f32(kInput, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, 20.0f);
  flush(item.host());
  (void)q.grab();
  const uint64_t p1 = nve::text_input_qt::quick_paint_count_for_node(item, kInput);
  NVE_CHECK(p1 > p0);
  check_semantics_preserved("Bio", false);

  w.set(kWrap, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(200, 30, 30));
  flush(item.host());
  (void)q.grab();
  NVE_CHECK(nve::text_input_qt::quick_paint_count_for_node(item, kInput) > p1);
  check_semantics_preserved("Bio", false);
}
#endif

}  // namespace

void nve_test_qt_quick_components() {
#if NVE_MOD_TOGGLE && NVE_MOD_GAUGE && NVE_MOD_PROGRESS && NVE_MOD_DATE_TEXT && NVE_MOD_CHARTS
  test_quick_all_five_components();
#endif
#if NVE_MOD_TEXT_INPUT
  test_quick_text_input_chrome_only_updates();
#endif
}
