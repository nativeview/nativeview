// C++20 unit tests for `nv::time_picker`: generated light/dark policy/tables/events, wall-clock
// seconds math (`pack_time`, `unpack_time`, `normalize_time_bounds`, `clamp_time`,
// `step_time_seconds`, ISO & 12h/24h formatting/parsing), payload codec, `measure_time_picker_leaf`,
// RTL + dark trigger geometry, and synthetic scene resolution.
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/testing/synthetic_scene.hpp>
#include <nv/time_picker/nv_time_picker_policy.generated.h>
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>

#include <array>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <string>

namespace {

using namespace nv::time_picker;
using nv::testing::SyntheticTable;
using nv::testing::write_field_bits;
using nv::testing::write_field_str;

void test_policy_and_time_math() {
  assert(policy_default_width_px() == static_cast<float>(NV_TIME_PICKER_DEFAULT_WIDTH_PX));
  assert(policy_default_height_px() == static_cast<float>(NV_TIME_PICKER_DEFAULT_HEIGHT_PX));
  assert(policy_min_width_px() == static_cast<float>(NV_TIME_PICKER_MIN_WIDTH_PX));
  assert(policy_corner_radius_px() == static_cast<float>(NV_TIME_PICKER_CORNER_RADIUS_PX));
  assert(policy_border_width_px() == static_cast<float>(NV_TIME_PICKER_BORDER_WIDTH_PX));
  assert(policy_padding_x_px() == static_cast<float>(NV_TIME_PICKER_PADDING_X_PX));
  assert(policy_icon_size_px() == static_cast<float>(NV_TIME_PICKER_ICON_SIZE_PX));
  assert(std::fabs(policy_disabled_alpha() - 0.5f) < 1e-6f);
  assert(policy_surface_color(false).packed == static_cast<uint32_t>(NV_TIME_PICKER_SURFACE_RGBA[0]));
  assert(policy_surface_color(true).packed == static_cast<uint32_t>(NV_TIME_PICKER_SURFACE_RGBA[1]));
  assert(policy_border_color(false).packed == static_cast<uint32_t>(NV_TIME_PICKER_BORDER_RGBA[0]));
  assert(policy_border_color(true).packed == static_cast<uint32_t>(NV_TIME_PICKER_BORDER_RGBA[1]));
  assert(policy_text_color(false).packed == static_cast<uint32_t>(NV_TIME_PICKER_TEXT_RGBA[0]));
  assert(policy_text_color(true).packed == static_cast<uint32_t>(NV_TIME_PICKER_TEXT_RGBA[1]));
  assert(policy_placeholder_color(false).packed == static_cast<uint32_t>(NV_TIME_PICKER_PLACEHOLDER_RGBA[0]));
  assert(policy_placeholder_color(true).packed == static_cast<uint32_t>(NV_TIME_PICKER_PLACEHOLDER_RGBA[1]));
  assert(policy_icon_color(false).packed == static_cast<uint32_t>(NV_TIME_PICKER_ICON_RGBA[0]));
  assert(policy_icon_color(true).packed == static_cast<uint32_t>(NV_TIME_PICKER_ICON_RGBA[1]));
  assert(policy_tint_color(false).packed == static_cast<uint32_t>(NV_TIME_PICKER_TINT_RGBA[0]));
  assert(policy_tint_color(true).packed == static_cast<uint32_t>(NV_TIME_PICKER_TINT_RGBA[1]));
  assert(NV_TIME_PICKER_EVENT_CHANGE == 0);

  // Pack / unpack validation.
  assert(pack_time(0u, 0u, 0u) == 0);
  assert(pack_time(23u, 59u, 59u) == kMaxTimeSeconds);
  assert(!pack_time(24u, 0u, 0u).has_value());
  assert(!pack_time(12u, 60u, 0u).has_value());
  assert(!pack_time(12u, 0u, 60u).has_value());
  assert(!unpack_time(kTimeNone).has_value());
  assert(!unpack_time(-5).has_value());
  assert(!unpack_time(86400).has_value());
  const auto wt = unpack_time(52245);
  assert(wt.has_value() && wt->hour == 14u && wt->minute == 30u && wt->second == 45u);

  // Step normalization & seconds visibility.
  assert(normalize_step_seconds(0u) == 60u);
  assert(normalize_step_seconds(15u) == 15u);
  assert(!shows_seconds(0u));
  assert(!shows_seconds(60u));
  assert(shows_seconds(30u));
  assert(shows_seconds(1u));
  assert(shows_seconds(90u));
  assert(!shows_seconds(120u));

  // Bounds normalization & clamping.
  assert((normalize_time_bounds(61200, 32400) == std::pair<int32_t, int32_t>{32400, 61200}));
  assert((normalize_time_bounds(90000, 61200) == std::pair<int32_t, int32_t>{kTimeNone, 61200}));
  assert(clamp_time(0, 32400, 61200) == 32400);
  assert(clamp_time(80000, 32400, 61200) == 61200);
  assert(clamp_time(45000, 61200, 32400) == 45000);
  assert(clamp_time(kTimeNone, 32400, 61200) == kTimeNone);

  // Stepping & boundary behavior.
  assert(step_time_seconds(kTimeNone, 32400, 61200, 60u, 1) == 32400);
  assert(step_time_seconds(kTimeNone, kTimeNone, kTimeNone, 60u, 1) == 0);
  assert(step_time_seconds(32400, 32400, 61200, 0u, 1) == 32460);
  assert(!step_time_seconds(32400, 32400, 61200, 60u, -1).has_value());
  assert(!step_time_seconds(61200, 32400, 61200, 60u, 1).has_value());
  assert(step_time_seconds(61170, 32400, 61200, 60u, 1) == 61200);
  assert(!step_time_seconds(52200, kTimeNone, kTimeNone, 60u, 0).has_value());
  assert(!step_time_seconds(kMaxTimeSeconds, kTimeNone, kTimeNone, 60u, 1).has_value());
  assert(!step_time_seconds(0, kTimeNone, kTimeNone, 60u, -1).has_value());

  // ISO & display formatting/parsing.
  char iso[8]{};
  assert(format_iso_time(0, false, iso) == std::optional<std::string_view>("00:00"));
  assert(format_iso_time(0, true, iso) == std::optional<std::string_view>("00:00:00"));
  assert(format_iso_time(52245, false, iso) == std::optional<std::string_view>("14:30"));
  assert(format_iso_time(52245, true, iso) == std::optional<std::string_view>("14:30:45"));
  assert(!format_iso_time(kTimeNone, false, iso).has_value());

  assert(parse_iso_time("00:00") == 0);
  assert(parse_iso_time("00:00:00") == 0);
  assert(parse_iso_time("14:30") == 52200);
  assert(parse_iso_time("14:30:45") == 52245);
  assert(parse_iso_time("23:59:59") == kMaxTimeSeconds);
  assert(!parse_iso_time("24:00").has_value());
  assert(!parse_iso_time("12:60").has_value());
  assert(!parse_iso_time("12:00:60").has_value());
  assert(!parse_iso_time("12:00 ").has_value());
  assert(!parse_iso_time("").has_value());

  assert(parse_time_input("12:00 AM") == 0);
  assert(parse_time_input("12:00 PM") == 43200);
  assert(parse_time_input("2:30:45 pm") == 52245);
  assert(parse_time_input("  14:30  ") == 52200);
  assert(!parse_time_input("13:00 PM").has_value());

  char disp[11]{};
  assert(format_display_time(0, false, false, disp) == std::optional<std::string_view>("12:00 AM"));
  assert(format_display_time(0, true, false, disp) == std::optional<std::string_view>("00:00"));
  assert(format_display_time(3905, false, true, disp) == std::optional<std::string_view>("1:05:05 AM"));
  assert(format_display_time(43200, false, false, disp) == std::optional<std::string_view>("12:00 PM"));
  assert(format_display_time(52245, false, true, disp) == std::optional<std::string_view>("2:30:45 PM"));
  assert(format_display_time(kMaxTimeSeconds, false, true, disp) == std::optional<std::string_view>("11:59:59 PM"));
  assert(format_display_time(kMaxTimeSeconds, true, true, disp) == std::optional<std::string_view>("23:59:59"));
  assert(!format_display_time(kTimeNone, false, false, disp).has_value());

  // Payload codec.
  assert(encode_time_payload(0) == 0u);
  assert(encode_time_payload(kMaxTimeSeconds) == static_cast<uint32_t>(kMaxTimeSeconds));
  assert(encode_time_payload(kTimeNone) == kTimePayloadNone);
  assert(encode_time_payload(90000) == kTimePayloadNone);
  assert(decode_time_payload(kTimePayloadNone) == kTimeNone);
  assert(decode_time_payload(0u) == 0);
  assert(decode_time_payload(static_cast<uint32_t>(kMaxTimeSeconds)) == kMaxTimeSeconds);
  assert(!decode_time_payload(86400u).has_value());

  // Leaf measure helper.
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  float mw = 0.0f, mh = 0.0f;
  assert(measure_time_picker_leaf(in, mw, mh));
  assert(std::fabs(mw - policy_default_width_px()) < 0.01f && std::fabs(mh - policy_default_height_px()) < 0.01f);
  in.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  assert(measure_time_picker_leaf(in, mw, mh) && std::fabs(mw - policy_min_width_px()) < 0.01f);
  in.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  in.avail_width = 120.0f;
  assert(measure_time_picker_leaf(in, mw, mh) && std::fabs(mw - 120.0f) < 0.01f);
  in.avail_width = -10.0f;
  assert(measure_time_picker_leaf(in, mw, mh) && mw == 0.0f);
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_time_picker_leaf(in, mw, mh));
}

void test_geometry_and_scene_resolution() {
  TimePickerEntry e{};
  e.value = 52200;
  e.use_24h = true;
  const auto g_ltr = compute_time_picker_geometry(e, 156.0f, 36.0f);
  assert(g_ltr.has_value() && g_ltr->draw_icon && g_ltr->box.draw_bg && g_ltr->box.draw_border);
  assert(g_ltr->clock_cx > 125.0f && g_ltr->box.text_left < g_ltr->clock_cx);
  assert(g_ltr->box.bg_color.packed == policy_surface_color(false).packed);

  TimePickerEntry e_dark_rtl = e;
  e_dark_rtl.rtl = true;
  e_dark_rtl.disabled = true;
  e_dark_rtl.style.is_dark = true;
  const auto g_dark = compute_time_picker_geometry(e_dark_rtl, 156.0f, 36.0f);
  assert(g_dark.has_value() && g_dark->draw_icon && g_dark->clock_cx < 30.0f);
  assert(g_dark->box.bg_color.packed == policy_surface_color(true).packed);
  assert(std::fabs(g_dark->box.disabled_layer_alpha - policy_disabled_alpha()) < 1e-6f);

  assert(!compute_time_picker_geometry(e, 0.0f, 36.0f).has_value());
  assert(!compute_time_picker_geometry(e, std::nanf(""), 36.0f).has_value());
  e_dark_rtl.defer_to_children = true;
  assert(!compute_time_picker_geometry(e_dark_rtl, 156.0f, 36.0f).has_value());

  // Synthetic scene decoding + dark color-scheme inheritance.
  const std::string slab = "Select timeAlarm";
  constexpr uint32_t kCap = 10u;
  std::array<NvNodeRow, kCap> rows{};
  std::array<NvLayoutRect, kCap> rects{};
  for (uint32_t i = 1u; i <= 7u; ++i) {
    rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[i].primary_slot = NV_PRIMARY_SLOT_NONE;
    rows[i].parent = (i == 1u) ? 0u : 1u;
  }
  rows[3].parent = 2u;  // under disabled + dark parent 2
  rows[5].parent = 4u;  // live visual child of node 4
  rows[7].parent = 6u;  // display:none child of node 6
  const uint32_t children_slab[3] = {3u, 5u, 7u};
  rows[2].child_off = 0u;
  rows[2].child_len = 1u;
  rows[4].child_off = 1u;
  rows[4].child_len = 1u;
  rows[6].child_off = 2u;
  rows[6].child_len = 1u;

  SyntheticTable tp_tbl, visual_tbl, typo_tbl, inter_tbl;
  tp_tbl.init(NV_TABLE_TIME_PICKER_DESC, 0u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 1u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 2u);
  inter_tbl.init(NV_TABLE_INTERACTION_DESC, 3u);

  {
    uint32_t* ir = inter_tbl.add_row(NV_TABLE_INTERACTION_DESC, 2u, rows.data());
    write_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
    uint32_t* vr = visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 2u, rows.data());
    write_field_bits(vr, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
  }
  const auto custom_tint = nv::host::rgba_color(37u, 99u, 235u, 255u);
  {
    uint32_t* r = tp_tbl.add_row(NV_TABLE_TIME_PICKER_DESC, 3u, rows.data());
    write_field_bits(r, NV_TABLE_TIME_PICKER_VALUE, 1000u);   // below min -> clamped to 32400
    write_field_bits(r, NV_TABLE_TIME_PICKER_MIN, 61200u);    // inverted -> swapped to [32400, 61200]
    write_field_bits(r, NV_TABLE_TIME_PICKER_MAX, 32400u);
    write_field_bits(r, NV_TABLE_TIME_PICKER_STEP_SECONDS, 15u);
    write_field_bits(r, NV_TABLE_TIME_PICKER_USE_24H, 1u);
    write_field_str(r, NV_TABLE_TIME_PICKER_PLACEHOLDER, 0u, 11u);  // "Select time"
    write_field_str(r, NV_TABLE_TIME_PICKER_LABEL, 11u, 5u);        // "Alarm"
    write_field_bits(r, NV_TABLE_TIME_PICKER_TINT, custom_tint.packed);
  }
  {
    (void)tp_tbl.add_row(NV_TABLE_TIME_PICKER_DESC, 4u, rows.data());
  }
  {
    uint32_t* r = tp_tbl.add_row(NV_TABLE_TIME_PICKER_DESC, 6u, rows.data());
    write_field_bits(r, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(kTimeNone));
    write_field_str(r, NV_TABLE_TIME_PICKER_PLACEHOLDER, 0u, 11u);
  }

  const NvTableView views[4] = {tp_tbl.view(), visual_tbl.view(), typo_tbl.view(), inter_tbl.view()};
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
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_TIME_PICKER_KEY});
  assert(tbl.has_value());

  TimePickerResolvedState s3;
  assert(resolve_time_picker_state(*reader, tables, *tbl, 3u, s3));
  assert(s3.core_disabled && s3.effective_disabled());
  assert(s3.style.is_dark && nv::host::resolve_effective_is_dark(*reader, tables.visual, 3u));
  assert(s3.min == 32400 && s3.max == 61200 && s3.value == 32400 && s3.include_seconds() && s3.use_24h);
  char disp_buf[11]{};
  assert(s3.display_text(disp_buf).first == "09:00:00" && !s3.display_text(disp_buf).second);
  assert(s3.label == "Alarm" && s3.tint.has_value() && s3.tint->packed == custom_tint.packed);
  assert(time_picker_subtag(*reader, 3u) == 0u);

  TimePickerResolvedState s4;
  assert(resolve_time_picker_state(*reader, tables, *tbl, 4u, s4));
  assert(s4.defer_to_children() && time_picker_subtag(*reader, 4u) == 1u);

  TimePickerResolvedState s6;
  assert(resolve_time_picker_state(*reader, tables, *tbl, 6u, s6));
  assert(!s6.defer_to_children() && s6.rtl && !s6.style.is_dark && time_picker_subtag(*reader, 6u) == 0u);
  assert(s6.display_text(disp_buf).first == "Select time" && s6.display_text(disp_buf).second);

  TimePickerPaintState paint_state;
  const uint32_t dirty[] = {3u, 4u, 6u};
  size_t invalidations = 0u;
  nv::host::PaintInvalidator inv{[](void* u, uint32_t) noexcept { ++(*static_cast<size_t*>(u)); }, &invalidations};
  paint_state.prepare_batch(*reader, tables, *tbl, dirty, {}, inv, true);
  assert(paint_state.size() == 3u && invalidations == 3u);
  assert(paint_state.find(3u) != nullptr && paint_state.find(3u)->value == 32400);
  assert(paint_state.find(6u) != nullptr && paint_state.find(6u)->value == kTimeNone);
}

}  // namespace

int main() {
  test_policy_and_time_math();
  test_geometry_and_scene_resolution();
  std::puts("nv_time_picker_cxx_test: ok");
  return 0;
}
