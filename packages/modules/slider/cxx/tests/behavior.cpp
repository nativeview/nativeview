// C++20 unit tests for `nv::slider`: generated policy/tables/events, pure range math
// (`quantize_slider_value`, `slider_fraction`, `encode_f32_bits`), integer track mapping,
// horizontal/vertical fallback geometry, scene resolution, and visual-child deferral.
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/slider/nv_slider_policy.generated.h>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>
#include <nv/testing/synthetic_scene.hpp>

#include <array>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <string>

namespace {

using namespace nv::slider;
using nv::testing::SyntheticTable;
using nv::testing::write_field_bits;
using nv::testing::write_field_f32;
using nv::testing::write_field_str;

void test_policy_codec_and_range_math() {
  assert(policy_default_length_px() == static_cast<float>(NV_SLIDER_DEFAULT_LENGTH_PX));
  assert(policy_thickness_px() == static_cast<float>(NV_SLIDER_THICKNESS_PX));
  assert(policy_rail_thickness_px() == static_cast<float>(NV_SLIDER_RAIL_THICKNESS_PX));
  assert(policy_thumb_diameter_px() == static_cast<float>(NV_SLIDER_THUMB_DIAMETER_PX));
  assert(policy_fill_color().packed == static_cast<uint32_t>(NV_SLIDER_FILL_RGBA));
  assert(policy_track_color().packed == static_cast<uint32_t>(NV_SLIDER_TRACK_RGBA));
  assert(policy_thumb_color().packed == static_cast<uint32_t>(NV_SLIDER_THUMB_RGBA));
  assert(policy_thumb_border_color().packed == static_cast<uint32_t>(NV_SLIDER_THUMB_BORDER_RGBA));
  assert(policy_disabled_color().packed == static_cast<uint32_t>(NV_SLIDER_DISABLED_RGBA));
  assert(NV_SLIDER_EVENT_CHANGE == 0 && NV_SLIDER_EVENT_COMMIT == 1 && NV_SLIDER_EVENT_STRETCH == 2);
  assert(NV_SLIDER_STYLE_DEFAULT == 0 && NV_SLIDER_STYLE_FLUID == 1);
  assert(policy_fluid_rest_thickness_px() == static_cast<float>(NV_SLIDER_FLUID_REST_THICKNESS_PX));
  assert(policy_fluid_expanded_thickness_px() == static_cast<float>(NV_SLIDER_FLUID_EXPANDED_THICKNESS_PX));
  assert(policy_fluid_stretch_limit_px() == static_cast<float>(NV_SLIDER_FLUID_STRETCH_LIMIT_PX));
  assert(policy_fluid_icon_nudge_px() == static_cast<float>(NV_SLIDER_FLUID_ICON_NUDGE_PX));
  assert(policy_tick_diameter_px() == static_cast<float>(NV_SLIDER_TICK_DIAMETER_PX));
  assert(policy_max_rendered_ticks() == static_cast<uint16_t>(NV_SLIDER_MAX_RENDERED_TICKS));
  assert(policy_max_rendered_ticks() == 128u);
  // Fluid thinning uses generated `NV_SLIDER_FLUID_THINNING_MILLE` (140 -> 0.14).
  assert(std::fabs(fluid_track_thickness(10.0f, 10.0f, 0.0f, 1.0f) -
                   10.0f * (1.0f - static_cast<float>(NV_SLIDER_FLUID_THINNING_MILLE) / 1000.0f)) < 1e-5f);

  // IEEE-754 f32 payload codec.
  const auto dec = decode_f32_bits(encode_f32_bits(37.25f));
  assert(dec.has_value() && *dec == 37.25f);
  assert(!decode_f32_bits(encode_f32_bits(std::numeric_limits<float>::quiet_NaN())).has_value());
  assert(!decode_f32_bits(encode_f32_bits(std::numeric_limits<float>::infinity())).has_value());
  assert(!decode_f32_bits(encode_f32_bits(-std::numeric_limits<float>::infinity())).has_value());

  // Stepped quantization & non-dividing max reachability (matching Rust `quantize_slider_value`).
  assert(quantize_slider_value(23.0f, 0.0f, 100.0f, 5.0f) == 25.0f);
  assert(quantize_slider_value(10.0f, 0.0f, 10.0f, 3.0f) == 10.0f);
  // Fair near-max snap: grid=9 vs max=10 -> 9.6 is closer to 10, 9.4 is closer to 9.
  assert(quantize_slider_value(9.6f, 0.0f, 10.0f, 3.0f) == 10.0f);
  assert(quantize_slider_value(9.4f, 0.0f, 10.0f, 3.0f) == 9.0f);
  assert(quantize_slider_value(150.0f, 0.0f, 100.0f, 5.0f) == 100.0f);
  assert(quantize_slider_value(-10.0f, 0.0f, 100.0f, 5.0f) == 0.0f);
  assert(quantize_slider_value(12.34f, 0.0f, 100.0f, 0.0f) == 12.34f);
  assert(quantize_slider_value(12.34f, 0.0f, 100.0f, std::numeric_limits<float>::quiet_NaN()) == 12.34f);
  assert(quantize_slider_value(23.0f, 100.0f, 0.0f, 5.0f) == 25.0f);
  assert(quantize_slider_value(std::numeric_limits<float>::quiet_NaN(), 10.0f, 50.0f, 5.0f) == 10.0f);
  assert(quantize_slider_value(25.0f, std::numeric_limits<float>::quiet_NaN(), 50.0f, 5.0f) == 0.0f);

  // Fraction edge cases including inverted bounds and overflowing f32 span.
  assert(std::fabs(slider_fraction(50.0f, 0.0f, 100.0f) - 0.5f) < 1e-6f);
  assert(std::fabs(slider_fraction(50.0f, 100.0f, 0.0f) - 0.5f) < 1e-6f);
  assert(slider_fraction(std::numeric_limits<float>::quiet_NaN(), 0.0f, 100.0f) == 0.0f);
  assert(slider_fraction(50.0f, 10.0f, 10.0f) == 0.0f);
  assert(slider_fraction(200.0f, 0.0f, 100.0f) == 1.0f);
  assert(slider_fraction(-50.0f, 0.0f, 100.0f) == 0.0f);
  const float fmax = std::numeric_limits<float>::max();
  assert(std::fabs(slider_fraction(0.0f, -fmax, fmax) - 0.5f) < 1e-5f);

  // Integer range mapping round-trip with step quantization.
  assert(slider_value_to_int(50.0f, 0.0f, 100.0f) == 5000);
  assert(slider_value_to_int(0.0f, 0.0f, 100.0f) == 0);
  assert(slider_value_to_int(100.0f, 0.0f, 100.0f) == 10000);
  assert(slider_int_to_value(2340, 0.0f, 100.0f, 5.0f) == 25.0f);
  assert(slider_int_to_value(10000, 0.0f, 10.0f, 3.0f) == 10.0f);

  // Overflow-safe integer single/page stepping (`step >> span`, huge `f32::MAX`, degenerate bounds).
  assert(slider_int_single_step(0.0f, 100.0f, 5.0f) == 500);
  assert(slider_int_page_step(0.0f, 100.0f, 5.0f) == 5000);
  assert(slider_int_single_step(0.0f, 1e-6f, fmax) == kSliderIntRange);
  assert(slider_int_page_step(0.0f, 1e-6f, fmax) == kSliderIntRange);
  assert(slider_int_single_step(0.0f, 1.0f, 1e30f) == kSliderIntRange);
  assert(slider_int_page_step(0.0f, 1.0f, 1e30f) == kSliderIntRange);
  assert(slider_int_single_step(10.0f, 10.0f, 5.0f) == kSliderIntRange / 100);
  assert(slider_int_page_step(10.0f, 10.0f, 5.0f) == kSliderIntRange / 10);
  assert(slider_int_single_step(-fmax, fmax, 1.0f) >= 1 && slider_int_single_step(-fmax, fmax, 1.0f) <= kSliderIntRange);

  // `measure_slider_leaf` helper (horizontal, vertical, MIN_CONTENT thumb floor, and visual-child deferral).
  std::array<uint32_t, NV_TABLE_SLIDER_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_SLIDER_DEFAULTS, sizeof(row));
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.row_words = row.data();
  in.row_word_count = NV_TABLE_SLIDER_WORDS;
  float mw = 0.0f, mh = 0.0f;
  assert(measure_slider_leaf(in, mw, mh));
  assert(std::fabs(mw - policy_default_length_px()) < 0.01f && std::fabs(mh - policy_thickness_px()) < 0.01f);
  in.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  assert(measure_slider_leaf(in, mw, mh) && std::fabs(mw - policy_thumb_diameter_px()) < 0.01f);
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  write_field_bits(row.data(), NV_TABLE_SLIDER_VERTICAL, 1u);
  assert(measure_slider_leaf(in, mw, mh));
  assert(std::fabs(mw - policy_thickness_px()) < 0.01f && std::fabs(mh - policy_default_length_px()) < 0.01f);
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_slider_leaf(in, mw, mh));
}

void test_geometry_and_scene_resolution() {
  // Horizontal LTR & RTL fallback geometry + zero rail bleed at endpoints.
  SliderEntry h_entry{};
  h_entry.value = 25.0f;
  h_entry.min = 0.0f;
  h_entry.max = 100.0f;
  const auto gh_ltr = compute_slider_geometry(h_entry, 160.0f, 28.0f);
  assert(gh_ltr.has_value() && gh_ltr->draw_inactive && gh_ltr->draw_fill && gh_ltr->draw_thumb_border);
  // Thumb at 25% of travel (10 + 140 * 0.25 = 45), rail starts at thumb_r = 10.
  assert(std::fabs(gh_ltr->thumb_cx - 45.0f) < 1e-4f && std::fabs(gh_ltr->thumb_cy - 14.0f) < 1e-4f);
  assert(std::fabs(gh_ltr->fill_x - 10.0f) < 1e-4f && std::fabs(gh_ltr->fill_w - 35.0f) < 1e-4f);
  assert(std::fabs(gh_ltr->inactive_x - 45.0f) < 1e-4f && std::fabs(gh_ltr->inactive_w - 105.0f) < 1e-4f);

  // Horizontal RTL mirrors thumb and fill to the right half (10 + 140 * 0.75 = 115).
  SliderEntry h_rtl = h_entry;
  h_rtl.rtl = true;
  const auto gh_rtl = compute_slider_geometry(h_rtl, 160.0f, 28.0f);
  assert(gh_rtl.has_value() && gh_rtl->draw_fill && gh_rtl->draw_inactive);
  assert(std::fabs(gh_rtl->thumb_cx - 115.0f) < 1e-4f);
  assert(std::fabs(gh_rtl->fill_x - 115.0f) < 1e-4f && std::fabs(gh_rtl->fill_w - 35.0f) < 1e-4f);
  assert(std::fabs(gh_rtl->inactive_x - 10.0f) < 1e-4f && std::fabs(gh_rtl->inactive_w - 105.0f) < 1e-4f);

  // Endpoint zero-bleed: at 0%, fill does NOT draw a stub under translucent thumb.
  SliderEntry at_zero = h_entry;
  at_zero.value = 0.0f;
  at_zero.disabled = true;
  const auto g0 = compute_slider_geometry(at_zero, 160.0f, 28.0f);
  assert(g0.has_value() && !g0->draw_fill && g0->draw_inactive);

  // Tight 1x1 bounds: centered thumb (0.5, 0.5), radius 0.5, zero rail bleed.
  const auto g_tight = compute_slider_geometry(h_entry, 1.0f, 1.0f);
  assert(g_tight.has_value());
  assert(std::fabs(g_tight->thumb_cx - 0.5f) < 1e-5f && std::fabs(g_tight->thumb_cy - 0.5f) < 1e-5f);
  assert(std::fabs(g_tight->thumb_r - 0.5f) < 1e-5f);
  assert(!g_tight->draw_fill && !g_tight->draw_inactive && !g_tight->draw_thumb_border);

  // Vertical stays bottom=min / top=max even when `rtl == true`.
  SliderEntry v_entry = h_entry;
  v_entry.vertical = true;
  v_entry.rtl = true;
  v_entry.value = 100.0f;  // top of vertical slider
  v_entry.disabled = true;
  const auto gv = compute_slider_geometry(v_entry, 28.0f, 160.0f);
  assert(gv.has_value() && std::fabs(gv->thumb_cx - 14.0f) < 1e-4f);
  assert(std::fabs(gv->thumb_cy - 10.0f) < 1e-4f && !gv->draw_inactive && gv->draw_fill);
  assert(gv->fill_color.a() == 128u);

  v_entry.defer_to_children = true;
  assert(!compute_slider_geometry(v_entry, 28.0f, 160.0f).has_value());

  // `to_paint_entry()` emits quantized value and normalized (lo, hi) bounds.
  SliderResolvedState unquant{};
  unquant.value = 23.0f;
  unquant.min = 100.0f;
  unquant.max = 0.0f;
  unquant.step = 5.0f;
  unquant.rtl = true;
  const SliderEntry pe = unquant.to_paint_entry();
  assert(pe.value == 25.0f && pe.min == 0.0f && pe.max == 100.0f && pe.rtl);
  SliderResolvedState degen{};
  degen.min = 42.0f;
  degen.max = 42.0f;
  assert(degen.has_degenerate_range());

  // Synthetic scene decoding.
  const std::string slab = "VolumeGainCustom";
  constexpr uint32_t kCap = 10u;
  std::array<NvNodeRow, kCap> rows{};
  std::array<NvLayoutRect, kCap> rects{};
  for (uint32_t i = 1u; i <= 7u; ++i) {
    rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[i].primary_slot = NV_PRIMARY_SLOT_NONE;
    rows[i].parent = (i == 1u) ? 0u : 1u;
  }
  rows[3].parent = 2u;  // under disabled parent 2
  rows[5].parent = 4u;  // live visual child of node 4
  rows[7].parent = 6u;  // display:none child of node 6
  const uint32_t children_slab[3] = {3u, 5u, 7u};
  rows[2].child_off = 0u;
  rows[2].child_len = 1u;
  rows[4].child_off = 1u;
  rows[4].child_len = 1u;
  rows[6].child_off = 2u;
  rows[6].child_len = 1u;

  SyntheticTable sl_tbl, visual_tbl, typo_tbl, inter_tbl;
  sl_tbl.init(NV_TABLE_SLIDER_DESC, 0u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 1u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 2u);
  inter_tbl.init(NV_TABLE_INTERACTION_DESC, 3u);

  {
    uint32_t* ir = inter_tbl.add_row(NV_TABLE_INTERACTION_DESC, 2u, rows.data());
    write_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
  }
  const auto custom_tint = nv::host::rgba_color(239u, 68u, 68u, 255u);
  {
    uint32_t* r = sl_tbl.add_row(NV_TABLE_SLIDER_DESC, 3u, rows.data());
    write_field_f32(r, NV_TABLE_SLIDER_VALUE, 42.5f);
    write_field_f32(r, NV_TABLE_SLIDER_MIN, 10.0f);
    write_field_f32(r, NV_TABLE_SLIDER_MAX, 90.0f);
    write_field_f32(r, NV_TABLE_SLIDER_STEP, 2.5f);
    write_field_bits(r, NV_TABLE_SLIDER_VERTICAL, 1u);
    write_field_str(r, NV_TABLE_SLIDER_LABEL, 6u, 4u);  // "Gain"
    write_field_bits(r, NV_TABLE_SLIDER_TINT, custom_tint.packed);
  }
  {
    uint32_t* r = sl_tbl.add_row(NV_TABLE_SLIDER_DESC, 4u, rows.data());
    write_field_str(r, NV_TABLE_SLIDER_LABEL, 10u, 6u);  // "Custom"
  }
  {
    uint32_t* r = sl_tbl.add_row(NV_TABLE_SLIDER_DESC, 6u, rows.data());
    write_field_f32(r, NV_TABLE_SLIDER_VALUE, 25.0f);
    write_field_str(r, NV_TABLE_SLIDER_LABEL, 0u, 6u);  // "Volume"
  }

  const NvTableView views[4] = {sl_tbl.view(), visual_tbl.view(), typo_tbl.view(), inter_tbl.view()};
  NvSceneView sv{};
  sv.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  sv.node_capacity = kCap;
  sv.rows = rows.data();
  sv.rects = rects.data();
  sv.children_slab = children_slab;
  sv.children_slab_len = 3u;
  sv.text_slab = reinterpret_cast<const uint8_t*>(slab.data());
  sv.text_slab_len = static_cast<uint32_t>(slab.size());
  sv.tables = views;
  sv.table_count = 4u;

  nv::host::SceneFactsTable facts{};
  facts.top_layer_states.assign(kCap, 0u);
  facts.box_kinds.assign(kCap, NV_BOX_KIND_BOX);
  facts.box_kinds[7u] = NV_BOX_KIND_NONE;
  facts.layout_direction.assign(kCap, NV_LAYOUT_DIR_LTR);
  facts.layout_direction[6u] = NV_LAYOUT_DIR_RTL;
  facts.bind(sv);

  const auto reader = nv::host::SceneReader::open(&sv);
  assert(reader.has_value());
  nv::host::SceneTables tables;
  tables.bind(*reader);
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_SLIDER_KEY});
  assert(tbl.has_value());

  SliderResolvedState s3;
  assert(resolve_slider_state(*reader, tables, *tbl, 3u, s3));
  assert(s3.vertical && s3.core_disabled && s3.effective_disabled());
  assert(s3.label == "Gain");
  assert(std::fabs(s3.quantized_value() - 42.5f) < 1e-4f);
  assert(s3.tint.has_value() && s3.tint->packed == custom_tint.packed);
  assert(slider_subtag(*reader, 3u) == 0u);

  SliderResolvedState s4;
  assert(resolve_slider_state(*reader, tables, *tbl, 4u, s4));
  assert(s4.defer_to_children() && slider_subtag(*reader, 4u) == 1u);

  SliderResolvedState s6;
  assert(resolve_slider_state(*reader, tables, *tbl, 6u, s6));
  assert(!s6.defer_to_children() && s6.rtl && slider_subtag(*reader, 6u) == 0u);
  assert(s6.to_int_pos() == 2500);

  SliderPaintState paint_state;
  const uint32_t dirty[] = {3u, 4u, 6u};
  size_t invalidations = 0u;
  nv::host::PaintInvalidator inv{[](void* u, uint32_t) noexcept { ++(*static_cast<size_t*>(u)); }, &invalidations};
  paint_state.prepare_batch(*reader, tables, *tbl, dirty, {}, inv, true);
  assert(paint_state.size() == 3u && invalidations == 3u);
  assert(paint_state.find(6u) != nullptr && std::fabs(paint_state.find(6u)->value - 25.0f) < 1e-4f);
}

void test_fluid_geometry_stretch_neutral_and_ticks() {
  // Rubber-band stretch: bounded in (-limit, limit), odd symmetry, 0 on NaN/0.
  const float lim = policy_fluid_stretch_limit_px();
  assert(rubber_band_stretch(0.0f, lim) == 0.0f);
  assert(rubber_band_stretch(std::numeric_limits<float>::quiet_NaN(), lim) == 0.0f);
  const float pos = rubber_band_stretch(24.0f, lim);
  const float neg = rubber_band_stretch(-24.0f, lim);
  assert(pos > 0.0f && pos < lim);
  assert(std::fabs(pos + neg) < 1e-5f);
  assert(rubber_band_stretch(100000.0f, lim) < lim);

  // Tick snapping & neutral fill span.
  assert(slider_neutral_fraction(std::nullopt, -10.0f, 10.0f) == std::nullopt);
  const auto nf = slider_neutral_fraction(0.0f, -10.0f, 10.0f);
  assert(nf.has_value() && std::fabs(*nf - 0.5f) < 1e-6f);
  const auto [s_lo, s_hi] = slider_fill_span(0.25f, nf);
  assert(std::fabs(s_lo - 0.25f) < 1e-6f && std::fabs(s_hi - 0.5f) < 1e-6f);
  const auto [s2_lo, s2_hi] = slider_fill_span(0.75f, nf);
  assert(std::fabs(s2_lo - 0.5f) < 1e-6f && std::fabs(s2_hi - 0.75f) < 1e-6f);
  assert(std::fabs(slider_tick_fraction(0u, 5u) - 0.0f) < 1e-6f);
  assert(std::fabs(slider_tick_fraction(2u, 5u) - 0.5f) < 1e-6f);
  assert(std::fabs(slider_tick_fraction(4u, 5u) - 1.0f) < 1e-6f);
  assert(quantize_slider_ticks(37.0f, 0.0f, 100.0f, 1.0f, 5u, true) == 25.0f);
  assert(quantize_slider_ticks(38.0f, 0.0f, 100.0f, 1.0f, 5u, true) == 50.0f);
  assert(quantize_slider_ticks(37.0f, 0.0f, 100.0f, 5.0f, 5u, false) == 35.0f);

  // Fluid horizontal geometry: thumbless, resting vs expanded thickness, bidirectional neutral fill.
  SliderEntry fe{};
  fe.slider_style = NV_SLIDER_STYLE_FLUID;
  fe.min = -50.0f;
  fe.max = 50.0f;
  fe.value = -25.0f;  // frac = 0.25
  fe.neutral_value = 0.0f;  // neutral_frac = 0.5
  fe.tick_count = 5u;

  const auto g_rest = compute_slider_geometry(fe, 200.0f, 28.0f, 0.0f, 0.0f);
  assert(g_rest.has_value() && !g_rest->draw_thumb && !g_rest->draw_thumb_border);
  assert(g_rest->draw_inactive && g_rest->draw_fill);
  assert(std::fabs(g_rest->inactive_h - policy_fluid_rest_thickness_px()) < 1e-4f);
  assert(std::fabs(g_rest->inactive_x - 0.0f) < 1e-4f && std::fabs(g_rest->inactive_w - 200.0f) < 1e-4f);
  // Fill spans [0.25, 0.5] of 200 -> [50, 100].
  assert(std::fabs(g_rest->fill_x - 50.0f) < 1e-4f && std::fabs(g_rest->fill_w - 50.0f) < 1e-4f);

  // Active press expands thickness; stretch elongates track and slightly thins cross-axis.
  const auto g_active = compute_slider_geometry(fe, 200.0f, 28.0f, 1.0f, 0.0f);
  assert(g_active.has_value());
  assert(std::fabs(g_active->inactive_h - policy_fluid_expanded_thickness_px()) < 1e-4f);

  const auto g_stretch_pos = compute_slider_geometry(fe, 200.0f, 28.0f, 1.0f, 8.0f);
  assert(g_stretch_pos.has_value());
  assert(std::fabs(g_stretch_pos->inactive_x - 0.0f) < 1e-4f);
  assert(std::fabs(g_stretch_pos->inactive_w - 208.0f) < 1e-4f);
  assert(g_stretch_pos->inactive_h < g_active->inactive_h);

  const auto g_stretch_neg = compute_slider_geometry(fe, 200.0f, 28.0f, 1.0f, -8.0f);
  assert(g_stretch_neg.has_value());
  assert(std::fabs(g_stretch_neg->inactive_x - (-8.0f)) < 1e-4f);
  assert(std::fabs(g_stretch_neg->inactive_w - 208.0f) < 1e-4f);

  // Tick center stays inside capsule ends and caps huge tick_count to `policy_max_rendered_ticks()`.
  const auto [t0x, t0y] = slider_tick_center(fe, *g_rest, 0u);
  const auto [t4x, t4y] = slider_tick_center(fe, *g_rest, 4u);
  assert(t0x > 0.0f && t4x < 200.0f && std::fabs(t0y - 14.0f) < 1e-4f && std::fabs(t4y - 14.0f) < 1e-4f);
  SliderEntry fe_many = fe;
  fe_many.tick_count = 65535u;
  const auto [tlast_x, tlast_y] = slider_tick_center(fe_many, *g_rest, policy_max_rendered_ticks() - 1u);
  assert(std::fabs(tlast_x - t4x) < 1e-4f && std::fabs(tlast_y - 14.0f) < 1e-4f);

  // Fluid capsule stays visible with `Visual::background` and uses it as track color.
  SliderEntry fe_bg = fe;
  fe_bg.has_explicit_bg = true;
  fe_bg.visual_background = nv::host::rgba_color(10u, 20u, 30u, 255u);
  const auto g_bg = compute_slider_geometry(fe_bg, 200.0f, 28.0f, 0.0f, 0.0f);
  assert(g_bg.has_value() && g_bg->draw_inactive && g_bg->track_color.packed == fe_bg.visual_background->packed);

  // Fluid vertical geometry with positive stretch (past top=max).
  SliderEntry fv = fe;
  fv.vertical = true;
  const auto gv = compute_slider_geometry(fv, 28.0f, 200.0f, 1.0f, 6.0f);
  assert(gv.has_value() && !gv->draw_thumb && gv->draw_inactive && gv->draw_fill);
  assert(std::fabs(gv->inactive_y - (-6.0f)) < 1e-4f && std::fabs(gv->inactive_h - 206.0f) < 1e-4f);

  // Fluid pointer sampling: interior value, tick snap, and edge overscroll stretch.
  SliderResolvedState st{};
  st.slider_style = NV_SLIDER_STYLE_FLUID;
  st.min = 0.0f;
  st.max = 100.0f;
  st.tick_count = 5u;
  st.snap_to_ticks = true;
  const auto mid = sample_fluid_pointer(st, 74.0f, 14.0f, 200.0f, 28.0f);  // 37% -> snaps to 25
  assert(mid.value == 25.0f && mid.stretch_px == 0.0f);
  const auto over_lo = sample_fluid_pointer(st, -30.0f, 14.0f, 200.0f, 28.0f);
  assert(over_lo.value == 0.0f && over_lo.stretch_px < 0.0f && over_lo.stretch_px > -lim);
  const auto over_hi = sample_fluid_pointer(st, 230.0f, 14.0f, 200.0f, 28.0f);
  assert(over_hi.value == 100.0f && over_hi.stretch_px > 0.0f && over_hi.stretch_px < lim);
}

}  // namespace

int main() {
  test_policy_codec_and_range_math();
  test_geometry_and_scene_resolution();
  test_fluid_geometry_stretch_neutral_and_ticks();
  std::puts("nv_slider_cxx_test: ok");
  return 0;
}
