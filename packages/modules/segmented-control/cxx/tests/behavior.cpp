// C++20 unit tests for `nv::segmented_control`: generated policy/tables/events, zero-copy
// `SegmentedOptions` validation & decoding (bounds/flags/padding/UTF-8), index payload codec,
// RTL-aware navigation & hit-testing, `measure_segmented_control_leaf`, light/dark geometry,
// scene resolution, `SegmentedOptionsCache` / `SegmentedControlPaintState`, and child deferral.
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/segmented_control/nv_segmented_control_policy.generated.h>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#include <nv/testing/synthetic_scene.hpp>

#include <array>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace {

using namespace nv::segmented_control;
using nv::testing::SyntheticTable;
using nv::testing::write_field_bits;
using nv::testing::write_field_str;

void test_policy_codec_and_options_validation() {
  assert(policy_default_height_px() == static_cast<float>(NV_SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX));
  assert(policy_min_segment_width_px() == static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX));
  assert(policy_segment_padding_x_px() == static_cast<float>(NV_SEGMENTED_CONTROL_SEGMENT_PADDING_X_PX));
  assert(policy_outer_radius_px() == static_cast<float>(NV_SEGMENTED_CONTROL_OUTER_RADIUS_PX));
  assert(policy_pill_radius_px() == static_cast<float>(NV_SEGMENTED_CONTROL_PILL_RADIUS_PX));
  assert(policy_inner_inset_px() == static_cast<float>(NV_SEGMENTED_CONTROL_INNER_INSET_PX));
  assert(std::fabs(policy_disabled_alpha() - 0.5f) < 1e-6f);
  assert(policy_track_color(false).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_TRACK_RGBA[0]));
  assert(policy_track_color(true).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_TRACK_RGBA[1]));
  assert(policy_pill_color(false).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_PILL_RGBA[0]));
  assert(policy_pill_color(true).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_PILL_RGBA[1]));
  assert(policy_border_color(false).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_BORDER_RGBA[0]));
  assert(policy_border_color(true).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_BORDER_RGBA[1]));
  assert(policy_text_color(false).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_TEXT_RGBA[0]));
  assert(policy_text_color(true).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_TEXT_RGBA[1]));
  assert(policy_accent_color(false).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_ACCENT_RGBA[0]));
  assert(policy_accent_color(true).packed == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_ACCENT_RGBA[1]));
  assert(NV_SEGMENTED_CONTROL_EVENT_CHANGE == 0);

  // Contrasting foreground text selection.
  assert(contrasting_text_on(nv::host::rgba_color(255u, 255u, 255u, 255u)).packed == policy_text_color(false).packed);
  assert(contrasting_text_on(nv::host::rgba_color(37u, 99u, 235u, 255u)).packed == 0xFFFFFFFFu);

  // Index payload codec.
  assert(encode_segment_index(std::nullopt) == kSegmentNone);
  assert(encode_segment_index(0u) == 0u);
  assert(encode_segment_index(5u) == 5u);
  assert(!decode_segment_index(kSegmentNone).has_value());
  assert(decode_segment_index(0u) == 0u);
  assert(decode_segment_index(5u) == 5u);

  // Valid roundtrip including disabled segment and multibyte UTF-8.
  const std::array<SegmentOptionView, 3> items{{
      {"day", "Day", false},
      {"week", "Week", true},
      {"month", "\xCE\x9C\xCE\xAE\xCE\xBD\xCE\xB1\xCF\x82", false},
  }};
  const std::vector<uint8_t> bytes = encode_segmented_options_bytes(items);
  assert(!bytes.empty() && (bytes.size() % 4u) == 0u);

  const auto view = SegmentedOptions::from_bytes(bytes);
  assert(view.has_value() && view->size() == 3u && !view->empty());
  assert(view->disabled_mask() == (1u << 1u));
  assert(view->get(0u) == items[0]);
  assert(view->get(1u) == items[1]);
  assert(view->get(2u) == items[2]);
  assert(!view->get(3u).has_value());

  size_t count = 0u;
  view->for_each([&](SegmentOptionView v) {
    assert(v == items[count]);
    ++count;
  });
  assert(count == 3u);

  // Valid empty options buffer (`[0]`).
  const std::array<uint32_t, 1> zero_words{0u};
  const auto empty_view = SegmentedOptions::from_words(zero_words);
  assert(empty_view.has_value() && empty_view->empty() && empty_view->disabled_mask() == 0u);

  // Malformed buffers rejected strictly.
  assert(!SegmentedOptions::from_bytes({}).has_value());
  const std::array<uint8_t, 3> short_buf{0u, 0u, 0u};
  assert(!SegmentedOptions::from_bytes(short_buf).has_value());

  // Count > MAX_SEGMENTS (32) rejected.
  const std::array<uint32_t, 1> too_many{static_cast<uint32_t>(kMaxSegments + 1u)};
  assert(!SegmentedOptions::from_words(too_many).has_value());

  // Upper flag bits rejected.
  std::vector<uint8_t> bad_flags = bytes;
  bad_flags[4] = 0x02u;
  assert(!SegmentedOptions::from_bytes(bad_flags).has_value());

  // Non-zero trailing padding byte rejected ("day" = len 3 -> pad byte at offset 15).
  std::vector<uint8_t> bad_pad = bytes;
  bad_pad[15] = 0x01u;
  assert(!SegmentedOptions::from_bytes(bad_pad).has_value());

  // Invalid UTF-8 rejected.
  std::vector<uint8_t> bad_utf8 = bytes;
  bad_utf8[12] = 0xFFu;
  assert(!SegmentedOptions::from_bytes(bad_utf8).has_value());

  // Trailing extra word rejected.
  std::vector<uint8_t> extra = bytes;
  extra.insert(extra.end(), 4u, 0u);
  assert(!SegmentedOptions::from_bytes(extra).has_value());

  // Truncated buffer rejected.
  assert(!SegmentedOptions::from_bytes(std::span<const uint8_t>(bytes.data(), bytes.size() - 4u)).has_value());
}

void test_navigation_hit_testing_and_measure() {
  // Hit-testing LTR & RTL + disabled segments.
  assert(segment_index_from_norm(0.0f, 3u, false) == 0u);
  assert(segment_index_from_norm(0.5f, 3u, false) == 1u);
  assert(segment_index_from_norm(1.0f, 3u, false) == 2u);
  assert(segment_index_from_norm(0.0f, 3u, true) == 2u);
  assert(segment_index_from_norm(0.99f, 3u, true) == 0u);
  assert(!segment_index_from_norm(std::nanf(""), 3u, false).has_value());
  assert(!segment_index_from_norm(0.5f, 0u, false).has_value());

  const uint32_t mask = 1u << 1u;
  assert(hit_test_segment(10.0f, 180.0f, 3u, mask, false) == 0u);
  assert(!hit_test_segment(90.0f, 180.0f, 3u, mask, false).has_value());  // disabled middle
  assert(hit_test_segment(150.0f, 180.0f, 3u, mask, false) == 2u);
  assert(hit_test_segment(10.0f, 180.0f, 3u, mask, true) == 2u);
  assert(hit_test_segment(150.0f, 180.0f, 3u, mask, true) == 0u);
  assert(!hit_test_segment(10.0f, 180.0f, 3u, mask, false, /*control_disabled=*/true).has_value());
  assert(!hit_test_segment(-1.0f, 180.0f, 3u, mask, false).has_value());

  // RTL-aware keyboard navigation skipping disabled segment 1 and wrapping.
  assert(resolve_segment_nav(SegmentNavKey::ArrowRight, 0u, mask, 3u, false) == 2u);
  assert(resolve_segment_nav(SegmentNavKey::ArrowRight, 2u, mask, 3u, false) == 0u);
  assert(resolve_segment_nav(SegmentNavKey::ArrowLeft, 0u, mask, 3u, false) == 2u);
  assert(resolve_segment_nav(SegmentNavKey::ArrowRight, 0u, mask, 3u, true) == 2u);
  assert(resolve_segment_nav(SegmentNavKey::ArrowLeft, 2u, mask, 3u, true) == 0u);
  assert(resolve_segment_nav(SegmentNavKey::Home, 2u, 1u << 0u, 3u, false) == 1u);
  assert(resolve_segment_nav(SegmentNavKey::End, 0u, 1u << 2u, 3u, false) == 1u);
  assert(resolve_segment_nav(SegmentNavKey::ArrowRight, std::nullopt, mask, 3u, false) == 0u);
  assert(resolve_segment_nav(SegmentNavKey::ArrowLeft, std::nullopt, mask, 3u, false) == 2u);
  assert(!resolve_segment_nav(SegmentNavKey::ArrowRight, 0u, 0b111u, 3u, false).has_value());

  // `measure_segmented_control_leaf`: equal segments fitting the widest `sizing_labels` line.
  const char slab[] = "Day\nExtended Label\nYear";
  std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_SEGMENTED_CONTROL_DEFAULTS, sizeof(row));
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.font_size = 13.0f;
  in.font_weight = 500u;
  in.row_words = row.data();
  in.row_word_count = NV_TABLE_SEGMENTED_CONTROL_WORDS;
  in.text_slab = NvStrSlice{reinterpret_cast<const uint8_t*>(slab), sizeof(slab) - 1u};
  in.measure_text = [](void*, NvStrSlice text, float, uint16_t, float, float* w, float* h) noexcept {
    *w = static_cast<float>(text.len) * 8.0f;  // "Extended Label" = 14 * 8 = 112px -> +24 = 136px
    *h = 16.0f;
  };

  float w = 0.0f;
  float h = 0.0f;
  // No labels: one empty segment at the minimum width.
  assert(measure_segmented_control_leaf(in, w, h));
  assert(std::fabs(w - (policy_min_segment_width_px() + policy_inner_inset_px() * 2.0f)) < 0.01f);
  write_field_str(row.data(), NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, 0u, sizeof(slab) - 1u);
  assert(measure_segmented_control_leaf(in, w, h));
  const float expected_pref = 3.0f * (112.0f + 24.0f) + 4.0f;
  assert(std::fabs(w - expected_pref) < 0.01f);
  assert(std::fabs(h - policy_default_height_px()) < 0.01f);
  // A toolkit control height replaces the policy height.
  assert(measure_segmented_control_leaf(in, w, h, 24.0f) && std::fabs(h - 24.0f) < 0.01f);
  const auto ordinary = in.measure_text;
  in.measure_text = [](void*, NvStrSlice, float, uint16_t, float, float* width, float* height) noexcept {
    *width = 45.0f;
    *height = 57.25f;
  };
  assert(measure_segmented_control_leaf(in, w, h));
  assert(h == 58.0f + 2.0f * policy_inner_inset_px());
  in.known_height = 22.0f;
  assert(measure_segmented_control_leaf(in, w, h) && h == 22.0f);
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.measure_text = ordinary;
  // Short labels floor each segment at the minimum segment width.
  write_field_str(row.data(), NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, 0u, 3u);
  assert(measure_segmented_control_leaf(in, w, h));
  assert(std::fabs(w - (policy_min_segment_width_px() + 4.0f)) < 0.01f);
  write_field_str(row.data(), NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, 0u, sizeof(slab) - 1u);

  // MinContent falls back to `3 * min_segment_width + inset * 2`.
  in.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  assert(measure_segmented_control_leaf(in, w, h));
  assert(std::fabs(w - (3.0f * policy_min_segment_width_px() + 4.0f)) < 0.01f);

  // `measure_native_segmented_control_leaf`: the probed toolkit control (holding every label) sizes
  // the control; MinContent shrinks to the minimum segments, never past the native width; off the
  // UI thread the content measure runs at the last native height.
  nv::host::LeafNativeHeight last;
  bool on_ui_thread = true;
  float native_w = 301.2f;
  uint32_t seen = 0u;
  const auto probe = [&](float& pw, float& ph) {
    seen = 0u;
    for_each_segment_label(in, [&](std::string_view) { ++seen; });
    pw = native_w;
    ph = 23.6f;
    return on_ui_thread;
  };
  assert(measure_native_segmented_control_leaf(in, last, probe, w, h) && seen == 3u);
  assert(std::fabs(w - (3.0f * policy_min_segment_width_px() + 4.0f)) < 0.01f && std::fabs(h - 24.0f) < 0.01f);
  native_w = 50.0f;
  assert(measure_native_segmented_control_leaf(in, last, probe, w, h) && std::fabs(w - 50.0f) < 0.01f);
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  native_w = 301.2f;
  assert(measure_native_segmented_control_leaf(in, last, probe, w, h) && std::fabs(w - 302.0f) < 0.01f);
  on_ui_thread = false;
  assert(measure_native_segmented_control_leaf(in, last, probe, w, h));
  assert(std::fabs(w - expected_pref) < 0.01f && std::fabs(h - 24.0f) < 0.01f);

  // Visual children cause deferral (`false`).
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_segmented_control_leaf(in, w, h));
  on_ui_thread = true;
  assert(!measure_native_segmented_control_leaf(in, last, probe, w, h));
}

void test_geometry_light_dark_and_scene_resolution() {
  // Light vs Dark geometry & RTL slot mirroring.
  SegmentedControlEntry e{};
  e.options = {{"a", "One", false}, {"b", "Two", true}, {"c", "Three", false}};
  e.selected_index = 0;
  const auto g_light = compute_segmented_geometry(e, 244.0f, 32.0f);
  assert(g_light.has_value() && g_light->count == 3u && g_light->selected_visual_slot == 0u);
  assert(g_light->track_color.packed == policy_track_color(false).packed);
  assert(g_light->pill_color.packed == policy_pill_color(false).packed);
  assert(std::fabs(g_light->seg_w - 80.0f) < 1e-4f);
  assert(std::fabs(g_light->segment_rect(0u).x - 2.0f) < 1e-4f);
  assert(std::fabs(g_light->segment_rect(2u).x - 162.0f) < 1e-4f);

  SegmentedControlEntry e_dark = e;
  e_dark.style.is_dark = true;
  e_dark.rtl = true;
  e_dark.disabled = true;
  const auto g_dark = compute_segmented_geometry(e_dark, 244.0f, 32.0f);
  assert(g_dark.has_value() && g_dark->selected_visual_slot == 2u);
  assert(g_dark->track_color.packed == policy_track_color(true).packed);
  assert(g_dark->pill_color.packed == policy_pill_color(true).packed);
  assert(std::fabs(g_dark->disabled_layer_alpha - policy_disabled_alpha()) < 1e-6f);
  assert(std::fabs(g_dark->segment_rect(0u).x - 162.0f) < 1e-4f);

  assert(!compute_segmented_geometry(e, 0.0f, 32.0f).has_value());
  assert(!compute_segmented_geometry(e, std::nanf(""), 32.0f).has_value());
  e_dark.defer_to_children = true;
  assert(!compute_segmented_geometry(e_dark, 244.0f, 32.0f).has_value());

  // Synthetic scene decoding with ancestor `Visual::color_scheme = Dark` + `SegmentedControlPaintState`.
  const std::string slab = "Period";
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

  SyntheticTable seg_tbl, visual_tbl, typo_tbl, inter_tbl;
  seg_tbl.init(NV_TABLE_SEGMENTED_CONTROL_DESC, 0u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 1u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 2u);
  inter_tbl.init(NV_TABLE_INTERACTION_DESC, 3u);

  {
    uint32_t* vr = visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 2u, rows.data());
    write_field_bits(vr, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
    uint32_t* ir = inter_tbl.add_row(NV_TABLE_INTERACTION_DESC, 2u, rows.data());
    write_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
  }
  const auto custom_tint = nv::host::rgba_color(37u, 99u, 235u, 255u);
  {
    uint32_t* r = seg_tbl.add_row(NV_TABLE_SEGMENTED_CONTROL_DESC, 3u, rows.data());
    write_field_bits(r, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 20u);
    write_field_bits(r, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 2u);
    write_field_str(r, NV_TABLE_SEGMENTED_CONTROL_LABEL, 0u, 6u);  // "Period"
    write_field_bits(r, NV_TABLE_SEGMENTED_CONTROL_TINT, custom_tint.packed);
  }
  {
    uint32_t* r = seg_tbl.add_row(NV_TABLE_SEGMENTED_CONTROL_DESC, 4u, rows.data());
    write_field_bits(r, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 20u);
  }
  {
    uint32_t* r = seg_tbl.add_row(NV_TABLE_SEGMENTED_CONTROL_DESC, 6u, rows.data());
    write_field_bits(r, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 20u);
    write_field_bits(r, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, static_cast<uint32_t>(-1));
    uint32_t* vr = visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 6u, rows.data());
    write_field_bits(vr, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_LIGHT);
  }

  const NvTableView views[4] = {seg_tbl.view(), visual_tbl.view(), typo_tbl.view(), inter_tbl.view()};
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
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_SEGMENTED_CONTROL_KEY});
  assert(tbl.has_value());

  const std::array<SegmentOptionView, 3> opt_views{
      {{"d", "Day", false}, {"w", "Week", true}, {"m", "Month", false}}};
  std::unordered_map<uint32_t, std::vector<uint8_t>> res_map;
  res_map[20u] = encode_segmented_options_bytes(opt_views);
  const nv::host::ResourceLookup res_lookup{
      [](void* ctx, uint32_t id, nv::host::Key64 kind) noexcept -> std::span<const uint8_t> {
        if (kind != kSegmentedOptionsKind) return {};
        const auto* m = static_cast<const std::unordered_map<uint32_t, std::vector<uint8_t>>*>(ctx);
        const auto it = m->find(id);
        return it == m->end() ? std::span<const uint8_t>{} : std::span<const uint8_t>(it->second);
      },
      &res_map,
  };

  nv::host::ResourceUsers users;
  nv::host::ResourceBinder binder(users, 0u);
  SegmentedOptionsCache cache;
  const uint32_t dirty[] = {3u, 4u, 6u};
  cache.prepare_batch(*reader, *tbl, dirty, {}, {}, binder, res_lookup, true);
  // Re-running with identical resource bytes keeps the decoded options.
  cache.prepare_batch(*reader, *tbl, dirty, {}, {}, binder, res_lookup, false);

  SegmentedControlResolvedState s3;
  assert(resolve_segmented_control_state(*reader, tables, *tbl, 3u, cache.find(3u), s3));
  assert(s3.core_disabled && s3.effective_disabled() && s3.style.is_dark);
  assert(s3.options.size() == 3u && s3.is_option_disabled(1u) && s3.selected_label() == "Month");
  assert(s3.label == "Period" && s3.tint.has_value() && s3.tint->packed == custom_tint.packed);
  assert(segmented_control_subtag(*reader, 3u) == 0u);

  SegmentedControlResolvedState s4;
  assert(resolve_segmented_control_state(*reader, tables, *tbl, 4u, cache.find(4u), s4));
  assert(s4.defer_to_children() && segmented_control_subtag(*reader, 4u) == 1u);

  SegmentedControlResolvedState s6;
  assert(resolve_segmented_control_state(*reader, tables, *tbl, 6u, cache.find(6u), s6));
  assert(!s6.defer_to_children() && s6.rtl && !s6.style.is_dark && !s6.style.visual_border_radius.has_value());

  SegmentedControlPaintState paint_state;
  size_t invalidations = 0u;
  nv::host::PaintInvalidator inv{[](void* u, uint32_t) noexcept { ++(*static_cast<size_t*>(u)); }, &invalidations};
  paint_state.prepare_batch(*reader, tables, *tbl, dirty, {}, {}, binder, res_lookup, inv, true);
  assert(paint_state.size() == 3u && invalidations == 3u);
  assert(paint_state.find(3u) != nullptr && paint_state.find(3u)->style.is_dark);

  // In-place resource mutation updates options and invalidates node 3.
  const std::array<SegmentOptionView, 3> opt_views2{
      {{"d", "24h", false}, {"w", "7d", false}, {"m", "30d", false}}};
  res_map[20u] = encode_segmented_options_bytes(opt_views2);
  const uint32_t res_dirty[] = {3u};
  paint_state.prepare_batch(*reader, tables, *tbl, {}, {}, res_dirty, binder, res_lookup, inv, false);
  assert(paint_state.find(3u)->options[2].label == "30d" && invalidations == 4u);
}

}  // namespace

int main() {
  test_policy_codec_and_options_validation();
  test_navigation_hit_testing_and_measure();
  test_geometry_light_dark_and_scene_resolution();
  std::puts("nv_segmented_control_cxx_test: ok");
  return 0;
}
