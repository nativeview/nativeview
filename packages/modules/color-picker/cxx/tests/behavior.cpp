// C++20 unit tests for `nv::color_picker`: generated policy/tables/events, RGBA8888 payload
// codec, `supports_alpha` masking, `#rrggbb` / `#rrggbbaa` formatting & parsing, HSV hue nudge,
// `measure_color_picker_leaf`, light/dark swatch + checkerboard geometry, and scene resolution.
#include <nv/color_picker/nv_color_picker_policy.generated.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/testing/synthetic_scene.hpp>

#include <array>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <string>

namespace {

using namespace nv::color_picker;
using nv::testing::SyntheticTable;
using nv::testing::write_field_bits;
using nv::testing::write_field_str;

void test_policy_codec_hex_and_measure() {
  assert(policy_default_width_px() == static_cast<float>(NV_COLOR_PICKER_DEFAULT_WIDTH_PX));
  assert(policy_default_height_px() == static_cast<float>(NV_COLOR_PICKER_DEFAULT_HEIGHT_PX));
  assert(policy_corner_radius_px() == static_cast<float>(NV_COLOR_PICKER_CORNER_RADIUS_PX));
  assert(policy_border_width_px() == static_cast<float>(NV_COLOR_PICKER_BORDER_WIDTH_PX));
  assert(policy_checker_size_px() == static_cast<float>(NV_COLOR_PICKER_CHECKER_SIZE_PX));
  assert(std::fabs(policy_disabled_alpha() - 0.5f) < 1e-6f);
  assert(policy_border_color(false).packed == static_cast<uint32_t>(NV_COLOR_PICKER_BORDER_RGBA[0]));
  assert(policy_border_color(true).packed == static_cast<uint32_t>(NV_COLOR_PICKER_BORDER_RGBA[1]));
  assert(policy_surface_color(false).packed == static_cast<uint32_t>(NV_COLOR_PICKER_SURFACE_RGBA[0]));
  assert(policy_surface_color(true).packed == static_cast<uint32_t>(NV_COLOR_PICKER_SURFACE_RGBA[1]));
  assert(policy_text_color(false).packed == static_cast<uint32_t>(NV_COLOR_PICKER_TEXT_RGBA[0]));
  assert(policy_text_color(true).packed == static_cast<uint32_t>(NV_COLOR_PICKER_TEXT_RGBA[1]));
  assert(policy_checker_light_color(false).packed == static_cast<uint32_t>(NV_COLOR_PICKER_CHECKER_LIGHT_RGBA[0]));
  assert(policy_checker_light_color(true).packed == static_cast<uint32_t>(NV_COLOR_PICKER_CHECKER_LIGHT_RGBA[1]));
  assert(policy_checker_dark_color(false).packed == static_cast<uint32_t>(NV_COLOR_PICKER_CHECKER_DARK_RGBA[0]));
  assert(policy_checker_dark_color(true).packed == static_cast<uint32_t>(NV_COLOR_PICKER_CHECKER_DARK_RGBA[1]));
  assert(NV_COLOR_PICKER_EVENT_CHANGE == 0);
  assert(NV_COLOR_PICKER_EVENT_COMMIT == 1);

  // RGBA8888 payload codec & `supports_alpha` masking.
  const auto sample = nv::host::rgba_color(0x0Au, 0xBCu, 0xEFu, 0x80u);
  const auto opaque = nv::host::rgba_color(0x0Au, 0xBCu, 0xEFu, 0xFFu);
  assert(normalize_color_alpha(sample, false).packed == opaque.packed);
  assert(normalize_color_alpha(sample, true).packed == sample.packed);
  assert(decode_color_payload(encode_color_payload(sample, false)).packed == opaque.packed);
  assert(decode_color_payload(encode_color_payload(sample, true)).packed == sample.packed);

  // Hex formatting & parsing.
  char rgb_buf[7]{};
  char rgba_buf[9]{};
  assert(format_hex_rgb(sample, rgb_buf) == "#0abcef");
  assert(format_hex_rgba(sample, rgba_buf) == "#0abcef80");
  assert(format_hex_string(sample, false) == "#0abcef");
  assert(format_hex_string(sample, true) == "#0abcef80");
  assert(format_hex_string(opaque, true) == "#0abcef");

  assert(parse_hex_color("#0abcef").has_value() && parse_hex_color("#0abcef")->packed == opaque.packed);
  assert(parse_hex_color(" #0ABCEF80 ").has_value() && parse_hex_color(" #0ABCEF80 ")->packed == sample.packed);
  assert(parse_hex_color("#f0a").has_value() &&
         parse_hex_color("#f0a")->packed == nv::host::rgba_color(0xFFu, 0x00u, 0xAAu, 0xFFu).packed);
  assert(parse_hex_color("#f0a8").has_value() &&
         parse_hex_color("#f0a8")->packed == nv::host::rgba_color(0xFFu, 0x00u, 0xAAu, 0x88u).packed);
  assert(!parse_hex_color("0abcef").has_value());
  assert(!parse_hex_color("#12345").has_value());
  assert(!parse_hex_color("#gggggg").has_value());
  assert(!parse_hex_color("").has_value());

  // HSV hue nudge parity with Rust.
  const auto black = nv::host::rgba_color(0u, 0u, 0u, 255u);
  const auto nudged_black = nudge_color_hue(black, 15.0f, false);
  assert(nudged_black.packed != black.packed && nudged_black.a() == 255u);
  const auto red_half = nv::host::rgba_color(255u, 0u, 0u, 0x80u);
  assert(nudge_color_hue(red_half, 120.0f, true).packed == nv::host::rgba_color(0u, 255u, 0u, 0x80u).packed);
  assert(nudge_color_hue(red_half, 120.0f, false).packed == nv::host::rgba_color(0u, 255u, 0u, 255u).packed);

  // `measure_color_picker_leaf` helper (`nv/host/leaf_measure.hpp`).
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  float w = 0.0f;
  float h = 0.0f;
  assert(measure_color_picker_leaf(in, w, h));
  assert(std::fabs(w - policy_default_width_px()) < 0.01f);
  assert(std::fabs(h - policy_default_height_px()) < 0.01f);

  in.padding_x = 8.0f;
  in.padding_y = 4.0f;
  in.border_width = 2.0f;
  assert(measure_color_picker_leaf(in, w, h));
  assert(std::fabs(w - (policy_default_width_px() - 12.0f)) < 0.01f);
  assert(std::fabs(h - (policy_default_height_px() - 8.0f)) < 0.01f);

  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_color_picker_leaf(in, w, h));
}

void test_geometry_light_dark_and_scene_resolution() {
  ColorPickerEntry e{};
  e.value = nv::host::rgba_color(37u, 99u, 235u, 128u);
  e.supports_alpha = true;
  const auto g_compact = compute_color_picker_geometry(e, 44.0f, 32.0f);
  assert(g_compact.has_value() && !g_compact->show_hex && g_compact->draw_checkerboard);
  assert(g_compact->surface_color.packed == policy_surface_color(false).packed);
  assert(g_compact->border_color.packed == policy_border_color(false).packed);

  // Wide mode (`w >= 100px`) shows hex label + RTL swatch placement + dark colors.
  ColorPickerEntry e_wide = e;
  e_wide.style.is_dark = true;
  e_wide.rtl = true;
  e_wide.disabled = true;
  const auto g_wide = compute_color_picker_geometry(e_wide, 140.0f, 32.0f);
  assert(g_wide.has_value() && g_wide->show_hex && g_wide->draw_checkerboard);
  assert(g_wide->swatch_x > 100.0f && g_wide->text_right < g_wide->swatch_x);
  assert(g_wide->surface_color.packed == policy_surface_color(true).packed);
  assert(g_wide->border_color.packed == policy_border_color(true).packed);
  assert(std::fabs(g_wide->disabled_layer_alpha - policy_disabled_alpha()) < 1e-6f);

  // `supports_alpha == false` masks alpha -> no checkerboard.
  e_wide.supports_alpha = false;
  const auto g_opaque = compute_color_picker_geometry(e_wide, 140.0f, 32.0f);
  assert(g_opaque.has_value() && !g_opaque->draw_checkerboard && g_opaque->swatch_color.a() == 255u);

  // Short wide control (`h < 16`, `w >= 100`) clamps swatch to `inner_h` without vertical overflow.
  const auto g_short_wide = compute_color_picker_geometry(e_wide, 140.0f, 10.0f);
  assert(g_short_wide.has_value() && g_short_wide->show_hex);
  assert(g_short_wide->swatch_y >= 0.0f && g_short_wide->swatch_y + g_short_wide->swatch_h <= 10.0f + 1e-4f);
  assert(std::fabs(g_short_wide->swatch_w - g_short_wide->swatch_h) < 1e-4f);

  assert(!compute_color_picker_geometry(e, 0.0f, 32.0f).has_value());
  assert(!compute_color_picker_geometry(e, std::nanf(""), 32.0f).has_value());
  e_wide.defer_to_children = true;
  assert(!compute_color_picker_geometry(e_wide, 140.0f, 32.0f).has_value());

  // Synthetic scene decoding + `ColorPickerPaintState`.
  const std::string slab = "Fill color";
  constexpr uint32_t kCap = 10u;
  std::array<NvNodeRow, kCap> rows{};
  std::array<NvLayoutRect, kCap> rects{};
  for (uint32_t i = 1u; i <= 7u; ++i) {
    rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[i].primary_slot = NV_PRIMARY_SLOT_NONE;
    rows[i].parent = (i == 1u) ? 0u : 1u;
  }
  rows[3].parent = 2u;  // under dark + disabled parent 2
  rows[5].parent = 4u;  // live visual child of node 4
  rows[7].parent = 6u;  // display:none child of node 6
  const uint32_t children_slab[3] = {3u, 5u, 7u};
  rows[2].child_off = 0u;
  rows[2].child_len = 1u;
  rows[4].child_off = 1u;
  rows[4].child_len = 1u;
  rows[6].child_off = 2u;
  rows[6].child_len = 1u;

  SyntheticTable cp_tbl, visual_tbl, typo_tbl, inter_tbl;
  cp_tbl.init(NV_TABLE_COLOR_PICKER_DESC, 0u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 1u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 2u);
  inter_tbl.init(NV_TABLE_INTERACTION_DESC, 3u);

  {
    uint32_t* vr = visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 2u, rows.data());
    write_field_bits(vr, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
    uint32_t* ir = inter_tbl.add_row(NV_TABLE_INTERACTION_DESC, 2u, rows.data());
    write_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
  }
  const auto alpha_blue = nv::host::rgba_color(37u, 99u, 235u, 128u);
  {
    uint32_t* r = cp_tbl.add_row(NV_TABLE_COLOR_PICKER_DESC, 3u, rows.data());
    write_field_bits(r, NV_TABLE_COLOR_PICKER_VALUE, alpha_blue.packed);
    write_field_bits(r, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, 1u);
    write_field_str(r, NV_TABLE_COLOR_PICKER_LABEL, 0u, 10u);  // "Fill color"
  }
  {
    (void)cp_tbl.add_row(NV_TABLE_COLOR_PICKER_DESC, 4u, rows.data());
  }
  {
    uint32_t* r = cp_tbl.add_row(NV_TABLE_COLOR_PICKER_DESC, 6u, rows.data());
    write_field_bits(r, NV_TABLE_COLOR_PICKER_VALUE, alpha_blue.packed);
    write_field_bits(r, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, 0u);  // alpha masked to 0xFF
  }

  const NvTableView views[4] = {cp_tbl.view(), visual_tbl.view(), typo_tbl.view(), inter_tbl.view()};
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
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_COLOR_PICKER_KEY});
  assert(tbl.has_value());

  ColorPickerResolvedState s3;
  assert(resolve_color_picker_state(*reader, tables, *tbl, 3u, s3));
  assert(s3.core_disabled && s3.effective_disabled() && s3.style.is_dark);
  assert(s3.supports_alpha && s3.value.packed == alpha_blue.packed && s3.hex_string() == "#2563eb80");
  assert(s3.label == "Fill color" && color_picker_subtag(*reader, 3u) == 0u);

  ColorPickerResolvedState s4;
  assert(resolve_color_picker_state(*reader, tables, *tbl, 4u, s4));
  assert(s4.defer_to_children() && color_picker_subtag(*reader, 4u) == 1u);

  ColorPickerResolvedState s6;
  assert(resolve_color_picker_state(*reader, tables, *tbl, 6u, s6));
  assert(!s6.defer_to_children() && s6.rtl && !s6.supports_alpha && s6.value.a() == 255u &&
         s6.hex_string() == "#2563eb");

  ColorPickerPaintState paint_state;
  const uint32_t dirty[] = {3u, 4u, 6u};
  size_t invalidations = 0u;
  nv::host::PaintInvalidator inv{[](void* u, uint32_t) noexcept { ++(*static_cast<size_t*>(u)); }, &invalidations};
  paint_state.prepare_batch(*reader, tables, *tbl, dirty, {}, inv, true);
  assert(paint_state.size() == 3u && invalidations == 3u);
  assert(paint_state.find(3u) != nullptr && paint_state.find(3u)->value.a() == 128u && paint_state.find(3u)->style.is_dark);
  assert(paint_state.find(6u) != nullptr && paint_state.find(6u)->value.a() == 255u);
}

}  // namespace

int main() {
  test_policy_codec_hex_and_measure();
  test_geometry_light_dark_and_scene_resolution();
  std::puts("nv_color_picker_cxx_test: ok");
  return 0;
}
