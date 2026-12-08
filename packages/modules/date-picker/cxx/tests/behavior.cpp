// C++20 unit tests for `nv::date_picker`: generated policy/tables/events, Gregorian calendar math
// (`is_leap_year`, `days_in_month`, `pack_date`, `unpack_date`, `normalize_date_bounds`,
// `clamp_date`, ISO-8601 format/parse), payload codec, RTL trigger geometry, and scene resolution.
#include <nv/date_picker/nv_date_picker_policy.generated.h>
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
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

using namespace nv::date_picker;
using nv::testing::SyntheticTable;
using nv::testing::write_field_bits;
using nv::testing::write_field_str;

void test_policy_and_calendar_math() {
  assert(policy_default_width_px() == static_cast<float>(NV_DATE_PICKER_DEFAULT_WIDTH_PX));
  assert(policy_default_height_px() == static_cast<float>(NV_DATE_PICKER_DEFAULT_HEIGHT_PX));
  assert(policy_min_width_px() == static_cast<float>(NV_DATE_PICKER_MIN_WIDTH_PX));
  assert(policy_corner_radius_px() == static_cast<float>(NV_DATE_PICKER_CORNER_RADIUS_PX));
  assert(policy_padding_x_px() == static_cast<float>(NV_DATE_PICKER_PADDING_X_PX));
  assert(policy_icon_size_px() == static_cast<float>(NV_DATE_PICKER_ICON_SIZE_PX));
  assert(policy_bg_color().packed == static_cast<uint32_t>(NV_DATE_PICKER_BG_RGBA));
  assert(policy_border_color().packed == static_cast<uint32_t>(NV_DATE_PICKER_BORDER_RGBA));
  assert(policy_text_color().packed == static_cast<uint32_t>(NV_DATE_PICKER_TEXT_RGBA));
  assert(policy_placeholder_color().packed == static_cast<uint32_t>(NV_DATE_PICKER_PLACEHOLDER_RGBA));
  assert(policy_tint_color().packed == static_cast<uint32_t>(NV_DATE_PICKER_TINT_RGBA));
  assert(std::fabs(policy_disabled_alpha() - 0.5f) < 1e-6f);
  assert(NV_DATE_PICKER_EVENT_CHANGE == 0);

  // Leap year and month lengths (including Gregorian century non-leap 2100 and min/max extremes).
  assert(is_leap_year(2000));
  assert(is_leap_year(2024));
  assert(!is_leap_year(1900));
  assert(!is_leap_year(2100));
  assert(!is_leap_year(2026));
  assert(days_in_month(2024, 2) == 29u);
  assert(days_in_month(2100, 2) == 28u);
  assert(days_in_month(2026, 2) == 28u);
  assert(days_in_month(2026, 4) == 30u);
  assert(days_in_month(2026, 12) == 31u);
  assert(days_in_month(2026, 0) == 0u);
  assert(days_in_month(2026, 13) == 0u);

  // Pack & unpack validation (including Gregorian 0001-01-01 and 9999-12-31 extremes).
  assert(pack_date(1, 1, 1) == 10101);
  assert(pack_date(9999, 12, 31) == 99991231);
  assert(!pack_date(2100, 2, 29).has_value());
  assert(pack_date(2024, 2, 29) == 20240229);
  assert(!pack_date(2026, 2, 29).has_value());
  assert(!pack_date(0, 1, 1).has_value());
  assert(!pack_date(10000, 1, 1).has_value());
  assert(!unpack_date(0).has_value());
  assert(!unpack_date(-20260101).has_value());
  assert(!unpack_date(20260230).has_value());
  const auto leap = unpack_date(20240229);
  assert(leap.has_value() && leap->year == 2024 && leap->month == 2u && leap->day == 29u);

  // Bounds normalization & clamping (inverted bounds swapped, invalid bounds cleared).
  assert((normalize_date_bounds(20261231, 20260101) == std::pair<int32_t, int32_t>{20260101, 20261231}));
  assert((normalize_date_bounds(20260230, 20261231) == std::pair<int32_t, int32_t>{kDateNone, 20261231}));
  assert(clamp_date(20250601, 20260101, 20261231) == 20260101);
  assert(clamp_date(20270601, 20260101, 20261231) == 20261231);
  assert(clamp_date(20260615, 20261231, 20260101) == 20260615);
  assert(clamp_date(kDateNone, 20260101, 20261231) == kDateNone);
  assert(clamp_date(20260230, 20260101, 20261231) == kDateNone);

  // ISO-8601 formatting & parsing.
  char buf[10]{};
  assert(format_iso_date(20261207, buf) == std::optional<std::string_view>("2026-12-07"));
  assert(format_iso_date(50304, buf) == std::optional<std::string_view>("0005-03-04"));
  assert(!format_iso_date(kDateNone, buf).has_value());
  assert(format_iso_date_string(20261207) == "2026-12-07");
  assert(format_iso_date_string(kDateNone).empty());
  assert(parse_iso_date("2026-12-07") == 20261207);
  assert(parse_iso_date("0005-03-04") == 50304);
  assert(!parse_iso_date("2026-02-29").has_value());
  assert(!parse_iso_date("2026/12/07").has_value());
  assert(!parse_iso_date("").has_value());
  assert(!parse_iso_date("2026-12-07 ").has_value());

  // Payload codec.
  assert(encode_date_payload(20261207) == 20261207u);
  assert(encode_date_payload(20260230) == 0u);
  assert(decode_date_payload(0u) == kDateNone);
  assert(decode_date_payload(20261207u) == 20261207);
  assert(!decode_date_payload(20260230u).has_value());
  assert(!decode_date_payload(UINT32_MAX).has_value());

  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  float mw = 0.0f, mh = 0.0f;
  assert(measure_date_picker_leaf(in, mw, mh));
  assert(std::fabs(mw - policy_default_width_px()) < 0.01f && std::fabs(mh - policy_default_height_px()) < 0.01f);
  in.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  assert(measure_date_picker_leaf(in, mw, mh) && std::fabs(mw - policy_min_width_px()) < 0.01f);
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_date_picker_leaf(in, mw, mh));
}

void test_geometry_and_scene_resolution() {
  DatePickerEntry e{};
  e.value = 20261207;
  const auto g_ltr = compute_date_picker_geometry(e, 160.0f, 36.0f);
  assert(g_ltr.has_value() && g_ltr->draw_icon && g_ltr->box.draw_bg && g_ltr->box.draw_border);
  assert(g_ltr->box.icon_cx > 130.0f && g_ltr->box.text_left < g_ltr->box.icon_cx);

  DatePickerEntry e_rtl = e;
  e_rtl.rtl = true;
  e_rtl.disabled = true;
  const auto g_rtl = compute_date_picker_geometry(e_rtl, 160.0f, 36.0f);
  assert(g_rtl.has_value() && g_rtl->draw_icon);
  assert(g_rtl->box.icon_cx < 30.0f && g_rtl->box.text_left > g_rtl->box.icon_cx);
  assert(std::fabs(g_rtl->box.disabled_layer_alpha - policy_disabled_alpha()) < 1e-6f);
  assert(g_rtl->box.text_color.a() == policy_text_color().a());

  e_rtl.style.has_explicit_opacity = true;
  const auto g_exp_op = compute_date_picker_geometry(e_rtl, 160.0f, 36.0f);
  assert(g_exp_op.has_value() && std::fabs(g_exp_op->box.disabled_layer_alpha - 1.0f) < 1e-6f);

  // Tight and degenerate bounds never produce NaN/negative slots or inverted text spans.
  assert(!compute_date_picker_geometry(e, 0.0f, 36.0f).has_value());
  assert(!compute_date_picker_geometry(e, -1.0f, 36.0f).has_value());
  assert(!compute_date_picker_geometry(e, std::nanf(""), 36.0f).has_value());
  const auto g_tight = compute_date_picker_geometry(e, 14.0f, 6.0f);
  assert(g_tight.has_value() && !g_tight->draw_icon && g_tight->box.text_right >= g_tight->box.text_left &&
         g_tight->box.radius <= 3.0f);

  e_rtl.defer_to_children = true;
  assert(!compute_date_picker_geometry(e_rtl, 160.0f, 36.0f).has_value());

  // Synthetic scene decoding.
  const std::string slab = "Select dateBirthday";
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

  SyntheticTable dp_tbl, visual_tbl, typo_tbl, inter_tbl;
  dp_tbl.init(NV_TABLE_DATE_PICKER_DESC, 0u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 1u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 2u);
  inter_tbl.init(NV_TABLE_INTERACTION_DESC, 3u);

  {
    uint32_t* ir = inter_tbl.add_row(NV_TABLE_INTERACTION_DESC, 2u, rows.data());
    write_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
  }
  const auto custom_tint = nv::host::rgba_color(37u, 99u, 235u, 255u);
  {
    uint32_t* r = dp_tbl.add_row(NV_TABLE_DATE_PICKER_DESC, 3u, rows.data());
    write_field_bits(r, NV_TABLE_DATE_PICKER_VALUE, 20250101u);  // below min -> clamped to 20260101
    write_field_bits(r, NV_TABLE_DATE_PICKER_MIN, 20261231u);    // inverted -> swapped to [20260101, 20261231]
    write_field_bits(r, NV_TABLE_DATE_PICKER_MAX, 20260101u);
    write_field_str(r, NV_TABLE_DATE_PICKER_PLACEHOLDER, 0u, 11u);  // "Select date"
    write_field_str(r, NV_TABLE_DATE_PICKER_LABEL, 11u, 8u);        // "Birthday"
    write_field_bits(r, NV_TABLE_DATE_PICKER_TINT, custom_tint.packed);
  }
  {
    (void)dp_tbl.add_row(NV_TABLE_DATE_PICKER_DESC, 4u, rows.data());
  }
  {
    uint32_t* r = dp_tbl.add_row(NV_TABLE_DATE_PICKER_DESC, 6u, rows.data());
    write_field_str(r, NV_TABLE_DATE_PICKER_PLACEHOLDER, 0u, 11u);  // "Select date"
    (void)visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 6u, rows.data());
  }

  const NvTableView views[4] = {dp_tbl.view(), visual_tbl.view(), typo_tbl.view(), inter_tbl.view()};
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
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_DATE_PICKER_KEY});
  assert(tbl.has_value());

  DatePickerResolvedState s3;
  assert(resolve_date_picker_state(*reader, tables, *tbl, 3u, s3));
  assert(s3.core_disabled && s3.effective_disabled());
  assert(s3.min == 20260101 && s3.max == 20261231 && s3.value == 20260101);
  char iso_buf[10]{};
  assert(s3.display_text(iso_buf).first == "2026-01-01" && !s3.display_text(iso_buf).second);
  assert(s3.label == "Birthday" && s3.tint.has_value() && s3.tint->packed == custom_tint.packed);
  assert(date_picker_subtag(*reader, 3u) == 0u);

  DatePickerResolvedState s4;
  assert(resolve_date_picker_state(*reader, tables, *tbl, 4u, s4));
  assert(s4.defer_to_children() && date_picker_subtag(*reader, 4u) == 1u);

  DatePickerResolvedState s6;
  assert(resolve_date_picker_state(*reader, tables, *tbl, 6u, s6));
  assert(!s6.defer_to_children() && s6.rtl && date_picker_subtag(*reader, 6u) == 0u);
  assert(s6.display_text(iso_buf).first == "Select date" && s6.display_text(iso_buf).second);
  assert(s6.style.visual_border_radius.has_value() && *s6.style.visual_border_radius == 0.0f);
  const auto g6 = compute_date_picker_geometry(s6.to_paint_entry(), 160.0f, 36.0f);
  assert(g6.has_value() && g6->box.radius == 0.0f);
  assert(!s3.style.visual_border_radius.has_value());

  DatePickerPaintState paint_state;
  const uint32_t dirty[] = {3u, 4u, 6u};
  size_t invalidations = 0u;
  nv::host::PaintInvalidator inv{[](void* u, uint32_t) noexcept { ++(*static_cast<size_t*>(u)); }, &invalidations};
  paint_state.prepare_batch(*reader, tables, *tbl, dirty, {}, inv, true);
  assert(paint_state.size() == 3u && invalidations == 3u);
  assert(paint_state.find(3u) != nullptr && paint_state.find(3u)->value == 20260101);
  assert(paint_state.find(6u) != nullptr && paint_state.find(6u)->value == kDateNone &&
         paint_state.find(6u)->placeholder == "Select date");
}

}  // namespace

int main() {
  test_policy_and_calendar_math();
  test_geometry_and_scene_resolution();
  std::puts("nv_date_picker_cxx_test: ok");
  return 0;
}
