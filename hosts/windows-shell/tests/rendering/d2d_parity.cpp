// Windows-only Direct2D pixel parity suite:
//   - Canonical 96x96 `nv.canvas` cross-host parity (`nv/canvas/testing/parity_96x96.hpp`)
//   - Canonical 160x96 `nv.chart` cross-host parity (`nv/charts/testing/parity.hpp`):
//     stacked bar, area, heatmap + live `WinChartsPaintComponent` scene painting
//   - Live Direct2D fallback painting for all 8 Windows controls (`checkbox`, `color-picker`,
//     `date-picker`, `segmented-control`, `select`, `slider`, `stepper`, `time-picker`)
#include "../d2d_offscreen.hpp"

#include "nv_host_modules.generated.h"

#if NV_MOD_CANVAS
#include <nv/canvas/testing/parity_96x96.hpp>
#include <nv/canvas/windows/paint_component.hpp>
#endif
#if NV_MOD_CHARTS
#include <nv/charts/nv_charts_tables.generated.h>
#include <nv/charts/testing/parity.hpp>
#include <nv/charts/windows/paint_component.hpp>
#endif
#if NV_MOD_CHECKBOX
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#endif
#if NV_MOD_COLOR_PICKER
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#endif
#if NV_MOD_DATE_PICKER
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#endif
#if NV_MOD_SEGMENTED_CONTROL
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#endif
#if NV_MOD_SELECT
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#endif
#if NV_MOD_SLIDER
#include <nv/slider/nv_slider_tables.generated.h>
#endif
#if NV_MOD_STEPPER
#include <nv/stepper/nv_stepper_tables.generated.h>
#endif
#if NV_MOD_TIME_PICKER
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>
#endif

#include <array>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

void place_abs(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height) {
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  sized(w, id, width, height);
}

#if NV_MOD_CANVAS
void test_canvas_canonical_parity_96x96() {
  namespace ct = nv::canvas::testing;
  const std::vector<uint8_t> bytes = ct::build_canonical_parity_96x96();
  NV_CHECK(bytes.size() == ct::kParityByteLen);

  Offscreen s(static_cast<UINT>(ct::kParityWidth), static_cast<UINT>(ct::kParityHeight));
  s.rt->BeginDraw();
  s.rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
  const auto res = nv::canvas_windows::render_draw_list_to_d2d(
      s.rt, s.brush, s.factory,
      D2D1::RectF(0.0f, 0.0f, static_cast<float>(ct::kParityWidth), static_cast<float>(ct::kParityHeight)),
      bytes);
  NV_CHECK(SUCCEEDED(s.rt->EndDraw()));
  NV_CHECK(res.ok() && res.ops_decoded == ct::kParityOpCount);

  std::string err;
  const bool ok = ct::verify_canonical_parity_96x96(
      [&s](int x, int y) -> std::array<uint8_t, 4> {
        const uint32_t p = s.pixel(static_cast<UINT>(x), static_cast<UINT>(y));
        const uint8_t a = static_cast<uint8_t>(p >> 24u);
        const uint8_t r = static_cast<uint8_t>((p >> 16u) & 0xFFu);
        const uint8_t g = static_cast<uint8_t>((p >> 8u) & 0xFFu);
        const uint8_t b = static_cast<uint8_t>(p & 0xFFu);
        return ct::unpremul_rgba(r, g, b, a);
      },
      &err);
  if (!ok) std::fprintf(stderr, "canvas D2D canonical parity failure: %s\n", err.c_str());
  NV_CHECK(ok);
}
#endif

#if NV_MOD_CHARTS
nv::charts::testing::Rgba8 unpremul_chart_pixel(uint32_t p) noexcept {
  const uint32_t a = p >> 24u;
  if (a == 0u) return {0u, 0u, 0u, 0u};
  const auto unp = [a](uint32_t c) noexcept -> uint8_t {
    const uint32_t v = (c * 255u + a / 2u) / a;
    return static_cast<uint8_t>(v > 255u ? 255u : v);
  };
  return {unp((p >> 16u) & 0xFFu), unp((p >> 8u) & 0xFFu), unp(p & 0xFFu), static_cast<uint8_t>(a)};
}

void test_charts_canonical_parity_160x96() {
  namespace cht = nv::charts::testing;
  const nv::charts::ChartPalette pal = cht::canonical_parity_palette();
  const D2D1_RECT_F bounds =
      D2D1::RectF(0.0f, 0.0f, static_cast<float>(cht::kParityWidth), static_cast<float>(cht::kParityHeight));

  auto run_fixture = [&](const std::vector<uint8_t>& spec, auto verifier) {
    Offscreen s(static_cast<UINT>(cht::kParityWidth), static_cast<UINT>(cht::kParityHeight));
    s.rt->BeginDraw();
    s.rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
    const bool drawn = nv::charts_windows::render_chart_to_d2d(s.rt, s.brush, s.factory, bounds, spec, pal);
    NV_CHECK(SUCCEEDED(s.rt->EndDraw()));
    NV_CHECK(drawn);
    std::string err;
    const bool ok = verifier(
        [&s](int x, int y) { return unpremul_chart_pixel(s.pixel(static_cast<UINT>(x), static_cast<UINT>(y))); },
        4, &err);
    if (!ok) std::fprintf(stderr, "charts D2D canonical parity failure: %s\n", err.c_str());
    NV_CHECK(ok);
  };

  run_fixture(cht::canonical_stacked_bar_spec_bytes(),
              [](auto&& px, int tol, std::string* e) { return cht::verify_canonical_stacked_bar(px, tol, e); });
  run_fixture(cht::canonical_area_spec_bytes(),
              [](auto&& px, int tol, std::string* e) { return cht::verify_canonical_area(px, tol, e); });
  run_fixture(cht::canonical_heatmap_spec_bytes(),
              [](auto&& px, int tol, std::string* e) { return cht::verify_canonical_heatmap(px, tol, e); });

  // End-to-end `WinChartsPaintComponent` through `paint_visual_tree_d2d` paints stacked bar
  // bars/grid/threshold over the window's opaque COLOR_WINDOW backdrop (matching canonical probes).
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  place_abs(w, 2u, 0.0f, 0.0f, static_cast<float>(cht::kParityWidth), static_cast<float>(cht::kParityHeight));
  w.define_resource(90u, nv::charts::kChartSpecKind, cht::canonical_stacked_bar_spec_bytes());
  w.define_resource(91u, nv::charts::kChartPaletteKind, cht::canonical_parity_palette_bytes());
  w.set(2u, NV_TABLE_CHART_DESC, NV_TABLE_CHART_SPEC, 90u);
  w.set(2u, NV_TABLE_CHART_DESC, NV_TABLE_CHART_PALETTE, 91u);
  const uint32_t kids[] = {2u};
  w.set_children(1u, kids);

  const auto host_owner = make_host(
      WinHostConfig{.width = static_cast<float>(cht::kParityWidth), .height = static_cast<float>(cht::kParityHeight)});
  nv::host_modules::register_component_plugins(*host_owner);
  NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));

  Offscreen s(static_cast<UINT>(cht::kParityWidth), static_cast<UINT>(cht::kParityHeight));
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host_owner->visual_tree(),
                                           host_owner->text_measurer(), s.cache)));
  const auto bg = cht::unpack_rgba(pal.bg);
  const auto s0 = cht::unpack_rgba(pal.series[0]);
  const auto s1 = cht::unpack_rgba(pal.series[1]);
  const auto th = cht::unpack_rgba(pal.threshold);
  const std::array<cht::Probe, 8> scene_probes = {{
      {"top_bg_strip", 80, 4, bg},
      {"sky_above_bars", 43, 15, bg},
      {"cat0_series0", 43, 71, s0},
      {"cat0_series1", 43, 41, s1},
      {"cat1_series0", 110, 79, s0},
      {"cat1_series1", 110, 49, s1},
      {"inter_bar_bg", 77, 60, bg},
      {"threshold_line", 110, 19, th},
  }};
  std::string err;
  const bool ok = cht::verify_probes(
      "win_charts_component_scene",
      [&s](int x, int y) { return unpremul_chart_pixel(s.pixel(static_cast<UINT>(x), static_cast<UINT>(y))); },
      scene_probes.data(), scene_probes.size(), 4, &err);
  if (!ok) std::fprintf(stderr, "charts WinChartsPaintComponent scene parity failure: %s\n", err.c_str());
  NV_CHECK(ok);
}
#endif

void test_eight_controls_d2d_fallback_pixels() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));

  struct ControlBox {
    const char* name;
    uint32_t id;
    UINT x, y, w, h;
    bool check_accent;
    uint8_t acc_r, acc_g, acc_b;
  };
  std::vector<ControlBox> boxes;
  std::vector<uint32_t> kids;

  [[maybe_unused]] auto add_box = [&](const char* name, uint32_t id, UINT x, UINT y, UINT bw, UINT bh,
                     bool check_accent = false, uint8_t ar = 0u, uint8_t ag = 0u, uint8_t ab = 0u) {
    place_abs(w, id, static_cast<float>(x), static_cast<float>(y), static_cast<float>(bw), static_cast<float>(bh));
    kids.push_back(id);
    boxes.push_back({name, id, x, y, bw, bh, check_accent, ar, ag, ab});
  };

#if NV_MOD_CHECKBOX
  add_box("checkbox", 2u, 10u, 10u, 140u, 32u, true, 37u, 99u, 235u);
  w.set(2u, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
  (void)w.set_str(2u, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_LABEL, "Agree");
  w.set(2u, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_TINT, h::rgba(37, 99, 235));
#endif
#if NV_MOD_SLIDER
  add_box("slider", 3u, 170u, 10u, 160u, 32u, true, 37u, 99u, 235u);
  w.set_f32(3u, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(3u, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_f32(3u, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 60.0f);
  w.set(3u, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_TINT, h::rgba(37, 99, 235));
#endif
#if NV_MOD_SELECT
  add_box("select", 4u, 10u, 52u, 150u, 34u);
  const std::array<nv::select::SelectOptionView, 2> sel_opts{{{"a", "Alpha", false}, {"b", "Beta", false}}};
  w.define_resource(101u, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(sel_opts));
  w.set(4u, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_OPTIONS, 101u);
  w.set(4u, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 0u);
#endif
#if NV_MOD_DATE_PICKER
  add_box("date_picker", 5u, 170u, 52u, 160u, 34u);
  const auto packed_date = nv::date_picker::pack_date(2026, 12, 9);
  NV_CHECK(packed_date.has_value());
  w.set(5u, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, static_cast<uint32_t>(*packed_date));
#endif
#if NV_MOD_SEGMENTED_CONTROL
  add_box("segmented_control", 6u, 10u, 96u, 220u, 34u);
  const std::array<nv::segmented_control::SegmentOptionView, 3> seg_opts{
      {{"d", "Day", false}, {"w", "Week", false}, {"m", "Month", false}}};
  w.define_resource(102u, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(seg_opts));
  w.set(6u, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 102u);
  w.set(6u, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 1u);
#endif
#if NV_MOD_COLOR_PICKER
  add_box("color_picker", 7u, 240u, 96u, 90u, 34u, true, 220u, 38u, 38u);
  w.set(7u, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(220, 38, 38));
#endif
#if NV_MOD_STEPPER
  add_box("stepper", 8u, 10u, 140u, 110u, 34u);
  w.set_f32(8u, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(8u, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);
  w.set_f32(8u, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 5.0f);
  w.set_f32(8u, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_STEP, 1.0f);
#endif
#if NV_MOD_TIME_PICKER
  add_box("time_picker", 9u, 140u, 140u, 150u, 34u);
  const auto packed_time = nv::time_picker::pack_time(14u, 30u, 0u);
  NV_CHECK(packed_time.has_value());
  w.set(9u, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(*packed_time));
  w.set_bool(9u, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, true);
#endif

  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 360.0f, .height = 200.0f});
  nv::host_modules::register_component_plugins(*host_owner);
  NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));

  Offscreen s(360u, 200u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host_owner->visual_tree(),
                                           host_owner->text_measurer(), s.cache)));

  for (const ControlBox& b : boxes) {
    size_t non_white = 0u;
    size_t accent_hits = 0u;
    for (UINT y = b.y; y < b.y + b.h; ++y) {
      for (UINT x = b.x; x < b.x + b.w; ++x) {
        const uint32_t px = s.pixel(x, y);
        if (px != 0xFFFFFFFFu) ++non_white;
        if (b.check_accent) {
          const int r = static_cast<int>((px >> 16u) & 0xFFu);
          const int g = static_cast<int>((px >> 8u) & 0xFFu);
          const int bl = static_cast<int>(px & 0xFFu);
          if (std::abs(r - static_cast<int>(b.acc_r)) <= 6 &&
              std::abs(g - static_cast<int>(b.acc_g)) <= 6 &&
              std::abs(bl - static_cast<int>(b.acc_b)) <= 6) {
            ++accent_hits;
          }
        }
      }
    }
    if (non_white < 64u) {
      std::fprintf(stderr, "control D2D fallback painted too few non-white pixels (%zu): %s\n", non_white, b.name);
    }
    NV_CHECK(non_white >= 64u);
    if (b.check_accent) {
      if (accent_hits < 16u) {
        std::fprintf(stderr, "control D2D fallback missing expected accent pixels (%zu): %s\n", accent_hits, b.name);
      }
      NV_CHECK(accent_hits >= 16u);
    }
  }
}

}  // namespace

void nv_test_win_d2d_parity() {
#if NV_MOD_CANVAS
  test_canvas_canonical_parity_96x96();
#endif
#if NV_MOD_CHARTS
  test_charts_canonical_parity_160x96();
#endif
  test_eight_controls_d2d_fallback_pixels();
}
