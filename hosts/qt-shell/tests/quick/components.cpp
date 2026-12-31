// Qt Quick component-module parity tests (`toggle`, `gauge`, `progress`, `date-text`, `charts`):
// verifies all 5 shared `QPainter` plugins rasterize into the Qt Quick scene graph via
// `NV_MODULES`, update on table/resource mutations, and stay no-op when unregistered.
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#if NV_MOD_CHARTS
#include <nv/charts/spec_encoder.hpp>
#endif
#if NV_MOD_TOGGLE
#include <nv/toggle/nv_toggle_tables.generated.h>
#endif
#if NV_MOD_PROGRESS
#include <nv/progress/nv_progress_tables.generated.h>
#endif
#if NV_MOD_CHECKBOX
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#endif
#if NV_MOD_SLIDER
#include <nv/slider/nv_slider_tables.generated.h>
#endif
#if NV_MOD_SELECT
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#endif
#if NV_MOD_DATE_PICKER
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#endif
#if NV_MOD_SEGMENTED_CONTROL
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#endif
#if NV_MOD_COLOR_PICKER
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#endif
#if NV_MOD_TIME_PICKER
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>
#endif
#if NV_MOD_STEPPER
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>
#endif
#if NV_MOD_TEXT_INPUT
#include <nv/text_input/qt/component.hpp>
#endif

#include <cstdint>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS
void test_quick_all_five_components() {
  constexpr uint32_t kToggle = 2u, kGauge = 3u, kProg = 4u, kDate = 5u, kChart = 6u;
  constexpr uint32_t kSpecRes = 20u, kPalRes = 21u;

  nv::charts::ChartSpecEncoder bar(nv::charts::ChartKind::Bar, 0u);
  bar.y_bounds(0.0f, 100.0f)
      .series_meta(0u, nv::charts::ColorSlot::Series0, "S0")
      .data_point(0u, 0.0f, 100.0f);
  const std::vector<uint8_t> spec_bytes = bar.finish();
  nv::charts::ChartPalette pal = nv::charts::kDefaultDarkPalette;
  pal.bg = nv::charts::pack_rgba(12u, 12u, 16u);
  pal.surface = nv::charts::pack_rgba(16u, 16u, 20u);
  pal.series[0] = nv::charts::pack_rgba(255u, 40u, 40u);
  pal.series[1] = nv::charts::pack_rgba(40u, 120u, 255u);
  pal.series[2] = nv::charts::pack_rgba(255u, 160u, 20u);

  const auto init_scene = [&](h::Nv02Writer& w) {
    w.create(1u);
    w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
    w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

    w.create(kToggle);
    size_node(w, kToggle, 72.0f, 40.0f);
    w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
    w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));

    w.create(kGauge);
    size_node(w, kGauge, 100.0f, 20.0f);
    w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_VALUE, 80.0f);
    w.set_f32(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_MAX, 100.0f);
    w.set(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_LINEAR);
    w.set(kGauge, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_TINT, h::rgba(255, 59, 48));

    w.create(kProg);
    size_node(w, kProg, 100.0f, 16.0f);
    w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 60.0f);
    w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
    w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));

    w.create(kDate);
    size_node(w, kDate, 140.0f, 28.0f);
    w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_DATE);
    w.set_i64(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1709215509);
    w.set(kDate, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(15, 23, 42));

    w.create(kChart);
    size_node(w, kChart, 160.0f, 96.0f);
    w.define_resource(kSpecRes, nv::charts::kChartSpecKind, spec_bytes);
    w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
    w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, kSpecRes);
    w.set(kChart, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, kPalRes);

    const uint32_t kids[] = {kToggle, kGauge, kProg, kDate, kChart};
    w.set_children(1u, kids);
  };

  // Zero-plugin QuickHarness: 0 component rasterizations.
  {
    ScriptedApp plain_app;
    init_scene(plain_app.w);
    QuickHarness q(QSize(200, 220));
    NV_CHECK(q.item->host().attach_interface(&ScriptedApp::get_interface));
    (void)q.grab();
    NV_CHECK(q.item->sceneGraphStats().componentRasterizations == 0u);
  }

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  init_scene(w);

  QuickHarness q(QSize(200, 220));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();
  // Gauge, DateText, and Charts use `QtPaintComponent` (3 rasterizations); Toggle and Progress
  // render via `QtQuickNativeViewComponent` (`QQuickPaintedItem`) directly into the scene graph.
  NV_CHECK(item.sceneGraphStats().componentRasterizations == 3u);

  // Toggle green track (row 0..40), Gauge red bar (row 40..60), Progress blue bar (row 60..76),
  // DateText dark slate glyphs (row 76..104), Chart red bar (row 104..200).
  NV_CHECK(img.pixelColor(20, 20).green() > 180 && img.pixelColor(20, 20).red() < 60);
  NV_CHECK(img.pixelColor(25, 50).red() > 220 && img.pixelColor(25, 50).green() < 80);
  NV_CHECK(img.pixelColor(25, 68).blue() > 220 && img.pixelColor(25, 68).red() < 80);
  size_t date_glyph_px = 0u;
  for (int y = 76; y < 104; ++y) {
    for (int x = 0; x < 140; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.red() < 120 && c.green() < 120 && c.blue() < 140) ++date_glyph_px;
    }
  }
  NV_CHECK(date_glyph_px > 20u);
  NV_CHECK(img.pixelColor(80, 150).red() > 220 && img.pixelColor(80, 150).green() < 70);

  // Mutate chart palette resource -> re-rasterizes chart in green.
  pal.series[0] = nv::charts::pack_rgba(40u, 220u, 80u);
  w.define_resource(kPalRes, nv::charts::kChartPaletteKind, nv::charts::encode_palette(pal));
  flush(item.host());
  const QImage img2 = q.grab();
  NV_CHECK(item.sceneGraphStats().componentRasterizations == 4u);
  NV_CHECK(img2.pixelColor(80, 150).green() > 200 && img2.pixelColor(80, 150).red() < 70);

  // Switch chart spec to Treemap and verify non-background blue & orange tile pixels inside chart rect.
  nv::charts::ChartSpecEncoder tm(nv::charts::ChartKind::Treemap, 0u);
  tm.treemap_group(0u, nv::charts::ColorSlot::Series1, "Core")
      .treemap_tile(0u, 60.0f, nv::charts::ColorSlot::Series1, "A")
      .treemap_tile(0u, 40.0f, nv::charts::ColorSlot::Series2, "B");
  w.define_resource(kSpecRes, nv::charts::kChartSpecKind, tm.finish());
  flush(item.host());
  const QImage img3 = q.grab();
  NV_CHECK(item.sceneGraphStats().componentRasterizations == 5u);
  size_t blue_px = 0u, orange_px = 0u;
  for (int y = 104; y < 200; ++y) {
    for (int x = 0; x < 160; ++x) {
      const QColor c = img3.pixelColor(x, y);
      if (c.blue() > c.red() + 35) ++blue_px;
      if (c.red() > c.blue() + 35) ++orange_px;
    }
  }
  NV_CHECK(blue_px > 120u && orange_px > 100u);

  // Ancestor Typography color change invalidates DateText; Timer mode drives live paint timer on Quick item.
  w.detach(kDate, NV_TABLE_TYPOGRAPHY_DESC);
  w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(220, 38, 38));
  flush(item.host());
  const QImage img4 = q.grab();
  size_t red_date_px = 0u;
  for (int y = 76; y < 104; ++y) {
    for (int x = 0; x < 140; ++x) {
      const QColor c = img4.pixelColor(x, y);
      if (c.red() > 160 && c.green() < 110 && c.blue() < 110) ++red_date_px;
    }
  }
  NV_CHECK(red_date_px > 15u);

  NV_CHECK(!item.host().has_live_paint_timer());
  w.set(kDate, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_TIMER);
  flush(item.host());
  NV_CHECK(item.host().has_live_paint_timer());
  const uint64_t rast_before = item.sceneGraphStats().componentRasterizations;
  NV_CHECK(item.host().tick_live_paint());
  (void)q.grab();
  NV_CHECK(item.sceneGraphStats().componentRasterizations > rast_before);
  w.detach(kDate, NV_TABLE_DATE_TEXT_DESC);
  flush(item.host());
  NV_CHECK(!item.host().has_live_paint_timer());
}
#endif

#if NV_MOD_TEXT_INPUT
void test_quick_text_input_chrome_only_updates() {
  constexpr uint32_t kWrap = 2u, kInput = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kWrap);
  size_node(w, kWrap, 220.0f, 60.0f);
  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(20, 40, 80));
  w.create(kInput);
  size_node(w, kInput, 200.0f, 32.0f);
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "abc");
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Type here");
  w.set_bool(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  const uint32_t w_kids[] = {kInput};
  w.set_children(kWrap, w_kids);
  const uint32_t r_kids[] = {kWrap};
  w.set_children(1u, r_kids);

  QuickHarness q(QSize(240, 80));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  spin();
  (void)q.grab();

  const auto check_semantics_preserved = [&](const char* expected_label, bool expected_disabled) {
    const auto sem = item.accessibilityInfoForNodeId(kInput);
    NV_CHECK(sem.has_value());
    NV_CHECK(sem->role == QAccessible::EditableText && sem->placeholder == "Type here");
    NV_CHECK(sem->multiline && !sem->secure && !sem->read_only && sem->focusable);
    NV_CHECK(sem->disabled == expected_disabled && sem->label == expected_label);
  };
  check_semantics_preserved("Type here", false);

  // 1. Chrome-only `interaction.disabled` without touching `nv.text_input`.
  q.click(q.center(kInput));
  NV_CHECK(item.focusedNodeId() == kInput && item.inputMethodQuery(Qt::ImEnabled).toBool());
  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(item.host());
  check_semantics_preserved("Type here", true);
  NV_CHECK(!item.inputMethodQuery(Qt::ImEnabled).toBool());
  q.type(QStringLiteral("z"));
  NV_CHECK(item.nodeText(kInput) == "abc");

  w.set_bool(kInput, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(item.host());
  check_semantics_preserved("Type here", false);

  // 2. Chrome-only `visual.background` and `accessibility.label`.
  w.set(kInput, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(240, 245, 250));
  (void)w.set_str(kInput, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Bio");
  flush(item.host());
  check_semantics_preserved("Bio", false);

  // 3. Direct `nv.typography` and inherited ancestor `nv.typography` repaint the mounted input.
  (void)q.grab();
  const uint64_t p0 = nv::text_input_qt::quick_paint_count_for_node(item, kInput);
  w.set_f32(kInput, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 20.0f);
  flush(item.host());
  (void)q.grab();
  const uint64_t p1 = nv::text_input_qt::quick_paint_count_for_node(item, kInput);
  NV_CHECK(p1 > p0);
  check_semantics_preserved("Bio", false);

  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(200, 30, 30));
  flush(item.host());
  (void)q.grab();
  NV_CHECK(nv::text_input_qt::quick_paint_count_for_node(item, kInput) > p1);
  check_semantics_preserved("Bio", false);
}
#endif

#if NV_MOD_CHECKBOX && NV_MOD_SLIDER
void test_quick_checkbox_and_slider() {
  constexpr uint32_t kCb = 2u, kSl = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

  w.create(kCb);
  size_node(w, kCb, 32.0f, 32.0f);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
  (void)w.set_str(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_LABEL, "Agree");
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_TINT, h::rgba(16, 185, 129));

  w.create(kSl);
  size_node(w, kSl, 160.0f, 28.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 60.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  (void)w.set_str(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_LABEL, "Level");
  w.set(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_TINT, h::rgba(220, 38, 38));

  const uint32_t kids[] = {kCb, kSl};
  w.set_children(1u, kids);

  QuickHarness q(QSize(180, 80));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();

  // Checkbox green box fill inside [0..32, 0..32] and Slider red active rail at (30, 32+14=46).
  size_t green_cb_px = 0u;
  for (int y = 4; y < 28; ++y) {
    for (int x = 4; x < 28; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.green() > 160 && c.red() < 60) ++green_cb_px;
    }
  }
  NV_CHECK(green_cb_px > 100u);
  const QColor rail_px = img.pixelColor(30, 46);
  NV_CHECK(rail_px.red() > 180 && rail_px.green() < 90);

  // Verify accessible semantics on Qt Quick items (including tri-state mixed update).
  const auto cb_a11y = item.accessibilityInfoForNodeId(kCb);
  NV_CHECK(cb_a11y.has_value() && cb_a11y->role == QAccessible::CheckBox && cb_a11y->label == "Agree" &&
           cb_a11y->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE));
  const auto sl_a11y = item.accessibilityInfoForNodeId(kSl);
  NV_CHECK(sl_a11y.has_value() && sl_a11y->role == QAccessible::Slider && sl_a11y->label == "Level" &&
           std::fabs(sl_a11y->value_now - 60.0f) < 1e-4f);

  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_INDETERMINATE);
  flush(item.host());
  NV_CHECK(item.accessibilityInfoForNodeId(kCb)->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_MIXED));
}
#endif

#if NV_MOD_SELECT && NV_MOD_DATE_PICKER
void test_quick_select_and_date_picker() {
  constexpr uint32_t kSel = 2u, kDp = 3u, kOptsRes = 55u;
  const std::array<nv::select::SelectOptionView, 2> opts{{{"a", "Alpha", false}, {"b", "Beta", false}}};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

  w.create(kSel);
  size_node(w, kSel, 180.0f, 36.0f);
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_OPTIONS, kOptsRes);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 0u);
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_LABEL, "Choice");
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_TINT, h::rgba(220, 38, 38));

  w.create(kDp);
  size_node(w, kDp, 180.0f, 36.0f);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 20261207u);
  (void)w.set_str(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_LABEL, "Date");
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_TINT, h::rgba(16, 185, 129));
  w.set(kDp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);

  const uint32_t kids[] = {kSel, kDp};
  w.set_children(1u, kids);

  QuickHarness q(QSize(200, 96));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();

  // Select red tinted border/chevron in rows [0..36] (LTR chevron near right edge x > 140).
  size_t red_sel_px = 0u;
  for (int y = 0; y < 36; ++y) {
    for (int x = 140; x < 180; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.red() > 160 && c.green() < 110) ++red_sel_px;
    }
  }
  NV_CHECK(red_sel_px > 20u);

  // DatePicker green tinted RTL calendar icon in rows [36..72] near left edge (x < 40).
  size_t green_dp_px = 0u;
  for (int y = 36; y < 72; ++y) {
    for (int x = 0; x < 40; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.green() > 140 && c.red() < 100) ++green_dp_px;
    }
  }
  NV_CHECK(green_dp_px > 20u);

  const auto sel_a11y = item.accessibilityInfoForNodeId(kSel);
  NV_CHECK(sel_a11y.has_value() && sel_a11y->role == QAccessible::ComboBox && sel_a11y->label == "Choice" &&
           sel_a11y->value_text == "Alpha");
  const auto dp_a11y = item.accessibilityInfoForNodeId(kDp);
  NV_CHECK(dp_a11y.has_value() && dp_a11y->role == QAccessible::EditableText && dp_a11y->label == "Date" &&
           dp_a11y->value_text == "2026-12-07");

  // Resource mutation updates SelectQuickItem value_text in place.
  const std::array<nv::select::SelectOptionView, 2> opts2{{{"a", "Alphas", false}, {"b", "Betas", false}}};
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts2));
  flush(item.host());
  NV_CHECK(item.accessibilityInfoForNodeId(kSel)->value_text == "Alphas");
}
#endif

#if NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER
void test_quick_segmented_control_and_color_picker() {
  constexpr uint32_t kSeg = 2u, kCp = 3u, kOptsRes = 58u;
  const std::array<nv::segmented_control::SegmentOptionView, 3> opts{{
      {"d", "Day", false},
      {"w", "Week", true},
      {"m", "Month", false},
  }};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

  w.create(kSeg);
  size_node(w, kSeg, 240.0f, 32.0f);
  w.define_resource(kOptsRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(opts));
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, kOptsRes);
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_LABEL, "Period");
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_TINT, h::rgba(220, 38, 38));
  w.set(kSeg, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);

  w.create(kCp);
  size_node(w, kCp, 140.0f, 32.0f);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(16, 185, 129, 128));
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, true);
  (void)w.set_str(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_LABEL, "Accent");

  const uint32_t kids[] = {kSeg, kCp};
  w.set_children(1u, kids);

  QuickHarness q(QSize(260, 88));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();

  // SegmentedControl red active pill on segment 0 (left third: x in [4..76], y in [4..28]).
  size_t red_seg_px = 0u;
  for (int y = 4; y < 28; ++y) {
    for (int x = 4; x < 76; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.red() > 170 && c.green() < 80) ++red_seg_px;
    }
  }
  NV_CHECK(red_seg_px > 200u);

  // ColorPicker green semi-transparent swatch over checkerboard in rows [36..60], x in [4..28].
  size_t green_cp_px = 0u;
  for (int y = 36; y < 60; ++y) {
    for (int x = 4; x < 28; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.green() > c.red() + 30) ++green_cp_px;
    }
  }
  NV_CHECK(green_cp_px > 100u);

  const auto seg_a11y = item.accessibilityInfoForNodeId(kSeg);
  NV_CHECK(seg_a11y.has_value() && seg_a11y->role == QAccessible::Grouping && seg_a11y->label == "Period" &&
           seg_a11y->value_text == "Day");
  const auto cp_a11y = item.accessibilityInfoForNodeId(kCp);
  NV_CHECK(cp_a11y.has_value() && cp_a11y->role == QAccessible::Button && cp_a11y->label == "Accent" &&
           cp_a11y->value_text == "#10b98180");

  // In-place resource mutation updates SegmentedControlQuickItem value_text.
  const std::array<nv::segmented_control::SegmentOptionView, 3> opts2{{
      {"d", "24h", false},
      {"w", "7d", false},
      {"m", "30d", false},
  }};
  w.define_resource(kOptsRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(opts2));
  flush(item.host());
  NV_CHECK(item.accessibilityInfoForNodeId(kSeg)->value_text == "24h");
}
#endif

#if NV_MOD_TIME_PICKER && NV_MOD_STEPPER
void test_quick_time_picker_and_stepper() {
  constexpr uint32_t kTp = 2u, kStp = 3u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

  w.create(kTp);
  size_node(w, kTp, 160.0f, 36.0f);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52200u);  // 14:30
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 60u);
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, true);
  (void)w.set_str(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_LABEL, "Alarm");
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_TINT, h::rgba(220, 38, 38));

  w.create(kStp);
  size_node(w, kStp, 94.0f, 32.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 2.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_STEP, 2.0f);
  (void)w.set_str(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_LABEL, "Copies");
  w.set(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_TINT, h::rgba(22, 163, 74));
  w.set(kStp, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);

  const uint32_t kids[] = {kTp, kStp};
  w.set_children(1u, kids);

  QuickHarness q(QSize(200, 96));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();

  // TimePicker red clock icon on trailing edge (x in [120..158], y in [4..32]).
  size_t red_clock_px = 0u;
  for (int y = 4; y < 32; ++y) {
    for (int x = 120; x < 158; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.red() > 160 && c.green() < 100) ++red_clock_px;
    }
  }
  NV_CHECK(red_clock_px > 12u);

  // Stepper green minus/plus glyphs over dark pill (rows [38..66], x in [4..90]).
  size_t green_glyph_px = 0u;
  for (int y = 38; y < 66; ++y) {
    for (int x = 4; x < 90; ++x) {
      const QColor c = img.pixelColor(x, y);
      if (c.green() > 120 && c.green() > c.red() + 40) ++green_glyph_px;
    }
  }
  NV_CHECK(green_glyph_px > 15u);

  const auto tp_a11y = item.accessibilityInfoForNodeId(kTp);
  NV_CHECK(tp_a11y.has_value() && tp_a11y->role == QAccessible::EditableText && tp_a11y->label == "Alarm" &&
           tp_a11y->value_text == "14:30");
  const auto stp_a11y = item.accessibilityInfoForNodeId(kStp);
  NV_CHECK(stp_a11y.has_value() && stp_a11y->role == QAccessible::SpinBox && stp_a11y->label == "Copies" &&
           stp_a11y->value_text == "2" && stp_a11y->value_min == 0.0 && stp_a11y->value_max == 10.0 &&
           stp_a11y->value_now == 2.0);

  // Mutating `step_seconds = 90` + value `52245` updates seconds visibility and `value_text`.
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 90u);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52245u);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 6.0f);
  flush(item.host());
  NV_CHECK(item.accessibilityInfoForNodeId(kTp)->value_text == "14:30:45");
  NV_CHECK(item.accessibilityInfoForNodeId(kStp)->value_text == "6" &&
           item.accessibilityInfoForNodeId(kStp)->value_now == 6.0);
}
#endif

}  // namespace

void nv_test_qt_quick_components() {
#if NV_MOD_TOGGLE && NV_MOD_GAUGE && NV_MOD_PROGRESS && NV_MOD_DATE_TEXT && NV_MOD_CHARTS
  test_quick_all_five_components();
#endif
#if NV_MOD_TEXT_INPUT
  test_quick_text_input_chrome_only_updates();
#endif
#if NV_MOD_CHECKBOX && NV_MOD_SLIDER
  test_quick_checkbox_and_slider();
#endif
#if NV_MOD_SELECT && NV_MOD_DATE_PICKER
  test_quick_select_and_date_picker();
#endif
#if NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER
  test_quick_segmented_control_and_color_picker();
#endif
#if NV_MOD_TIME_PICKER && NV_MOD_STEPPER
  test_quick_time_picker_and_stepper();
#endif
}
