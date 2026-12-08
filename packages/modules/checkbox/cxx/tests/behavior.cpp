// C++20 unit tests for `nv::checkbox`: generated policy/values/tables, state decoding,
// tri-state ARIA projection, visual/typography overrides, ancestor disabled inheritance,
// fallback geometry, and visual-child deferral.
#include <nv/checkbox/nv_checkbox_policy.generated.h>
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/nv_checkbox_values.generated.h>
#include <nv/checkbox/state.hpp>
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

using namespace nv::checkbox;
using nv::testing::SyntheticTable;
using nv::testing::write_field_bits;
using nv::testing::write_field_f32;
using nv::testing::write_field_str;

void test_policy_and_tri_state_geometry() {
  assert(policy_box_size_px() == static_cast<float>(NV_CHECKBOX_BOX_SIZE_PX));
  assert(policy_radius_px() == static_cast<float>(NV_CHECKBOX_RADIUS_PX));
  assert(policy_border_px() == static_cast<float>(NV_CHECKBOX_BORDER_PX));
  assert(policy_accent_color().packed == static_cast<uint32_t>(NV_CHECKBOX_ACCENT_RGBA));
  assert(policy_border_color().packed == static_cast<uint32_t>(NV_CHECKBOX_BORDER_RGBA));
  assert(policy_check_color().packed == static_cast<uint32_t>(NV_CHECKBOX_CHECK_RGBA));
  assert(policy_fill_color().packed == static_cast<uint32_t>(NV_CHECKBOX_FILL_RGBA));
  assert(policy_disabled_color().packed == static_cast<uint32_t>(NV_CHECKBOX_DISABLED_RGBA));

  assert(clamp_checkbox_state(NV_CHECKBOX_STATE_UNCHECKED) == NV_CHECKBOX_STATE_UNCHECKED);
  assert(clamp_checkbox_state(NV_CHECKBOX_STATE_CHECKED) == NV_CHECKBOX_STATE_CHECKED);
  assert(clamp_checkbox_state(NV_CHECKBOX_STATE_INDETERMINATE) == NV_CHECKBOX_STATE_INDETERMINATE);
  assert(clamp_checkbox_state(99u) == NV_CHECKBOX_STATE_UNCHECKED);

  assert(checkbox_state_to_aria(NV_CHECKBOX_STATE_UNCHECKED) == NV_ARIA_TRI_STATE_FALSE);
  assert(checkbox_state_to_aria(NV_CHECKBOX_STATE_CHECKED) == NV_ARIA_TRI_STATE_TRUE);
  assert(checkbox_state_to_aria(NV_CHECKBOX_STATE_INDETERMINATE) == NV_ARIA_TRI_STATE_MIXED);

  // Checked geometry: centered square with tint fill and checkmark polyline.
  CheckboxEntry checked{};
  checked.state = NV_CHECKBOX_STATE_CHECKED;
  checked.tint = nv::host::rgba_color(16u, 185u, 129u, 255u);
  const auto gc = compute_checkbox_geometry(checked, 40.0f, 20.0f);
  assert(gc.has_value());
  assert(gc->active && gc->is_checked && gc->draw_fill && !gc->draw_border);
  assert(std::fabs(gc->box_x - 10.0f) < 1e-4f && std::fabs(gc->box_y - 0.0f) < 1e-4f);
  assert(std::fabs(gc->box_size - 20.0f) < 1e-4f);
  assert(gc->fill_color.packed == checked.tint->packed);
  assert(gc->p1y > gc->p0y && gc->p2y < gc->p1y);

  // Indeterminate geometry: horizontal dash, disabled halves alpha unless explicit opacity present.
  CheckboxEntry ind{};
  ind.state = NV_CHECKBOX_STATE_INDETERMINATE;
  ind.disabled = true;
  const auto gi = compute_checkbox_geometry(ind, 20.0f, 20.0f);
  assert(gi.has_value() && gi->active && !gi->is_checked);
  assert(std::fabs(gi->p0y - gi->p1y) < 1e-4f && gi->p1x > gi->p0x);
  assert(gi->fill_color.a() == 128u);

  ind.has_explicit_opacity = true;
  const auto gi_exp = compute_checkbox_geometry(ind, 20.0f, 20.0f);
  assert(gi_exp.has_value() && gi_exp->fill_color.a() == 255u);

  // Unchecked geometry: draws border only (default fill is transparent).
  CheckboxEntry unchk{};
  const auto gu = compute_checkbox_geometry(unchk, 20.0f, 20.0f);
  assert(gu.has_value() && !gu->active && !gu->draw_fill && gu->draw_border);

  // Deferred or degenerate bounds return nullopt.
  unchk.defer_to_children = true;
  assert(!compute_checkbox_geometry(unchk, 20.0f, 20.0f).has_value());
  unchk.defer_to_children = false;
  assert(!compute_checkbox_geometry(unchk, 0.0f, 20.0f).has_value());
  assert(!compute_checkbox_geometry(unchk, NAN, 20.0f).has_value());

  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  float mw = 0.0f, mh = 0.0f;
  assert(measure_checkbox_leaf(in, mw, mh));
  assert(std::fabs(mw - policy_box_size_px()) < 0.01f && std::fabs(mh - policy_box_size_px()) < 0.01f);
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_checkbox_leaf(in, mw, mh));
}

void test_scene_resolution_and_deferral() {
  const std::string slab = "AcceptSelect allDeferred";
  constexpr uint32_t kCap = 10u;
  std::array<NvNodeRow, kCap> rows{};
  std::array<NvLayoutRect, kCap> rects{};
  for (uint32_t i = 1u; i <= 8u; ++i) {
    rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[i].primary_slot = NV_PRIMARY_SLOT_NONE;
    rows[i].parent = (i == 1u) ? 0u : 1u;
  }
  rows[3].parent = 2u;  // node 3 under disabled parent 2
  rows[5].parent = 4u;  // node 5 is live visual child of node 4
  rows[7].parent = 6u;  // node 7 is display:none child of node 6
  const uint32_t children_slab[3] = {3u, 5u, 7u};
  rows[2].child_off = 0u;
  rows[2].child_len = 1u;
  rows[4].child_off = 1u;
  rows[4].child_len = 1u;
  rows[6].child_off = 2u;
  rows[6].child_len = 1u;

  SyntheticTable cb_tbl, visual_tbl, typo_tbl, inter_tbl;
  cb_tbl.init(NV_TABLE_CHECKBOX_DESC, 0u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 1u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 2u);
  inter_tbl.init(NV_TABLE_INTERACTION_DESC, 3u);

  // Node 2: disabled parent container.
  {
    uint32_t* ir = inter_tbl.add_row(NV_TABLE_INTERACTION_DESC, 2u, rows.data());
    write_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
  }
  // Node 3: Indeterminate checkbox inheriting disabled from node 2 + Visual/Typography overrides.
  const auto custom_tint = nv::host::rgba_color(37u, 99u, 235u, 255u);
  const auto custom_bg = nv::host::rgba_color(241u, 245u, 249u, 255u);
  const auto custom_fg = nv::host::rgba_color(15u, 23u, 42u, 255u);
  {
    uint32_t* r = cb_tbl.add_row(NV_TABLE_CHECKBOX_DESC, 3u, rows.data());
    write_field_bits(r, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_INDETERMINATE);
    write_field_str(r, NV_TABLE_CHECKBOX_LABEL, 6u, 10u);  // "Select all"
    write_field_bits(r, NV_TABLE_CHECKBOX_TINT, custom_tint.packed);
    uint32_t* vr = visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 3u, rows.data());
    write_field_bits(vr, NV_TABLE_VISUAL_BACKGROUND, custom_bg.packed);
    write_field_f32(vr, NV_TABLE_VISUAL_BORDER_RADIUS, 6.0f);
    write_field_f32(vr, NV_TABLE_VISUAL_OPACITY, 0.75f);
    uint32_t* tr = typo_tbl.add_row(NV_TABLE_TYPOGRAPHY_DESC, 3u, rows.data());
    write_field_bits(tr, NV_TABLE_TYPOGRAPHY_COLOR, custom_fg.packed);
    write_field_f32(tr, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 16.0f);
    write_field_bits(tr, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 600u);
  }
  // Node 4: Checked checkbox with live visual child (node 5).
  {
    uint32_t* r = cb_tbl.add_row(NV_TABLE_CHECKBOX_DESC, 4u, rows.data());
    write_field_bits(r, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
    write_field_str(r, NV_TABLE_CHECKBOX_LABEL, 16u, 8u);  // "Deferred"
  }
  // Node 6: Unchecked checkbox with display:none child (node 7) -> does NOT defer.
  {
    uint32_t* r = cb_tbl.add_row(NV_TABLE_CHECKBOX_DESC, 6u, rows.data());
    write_field_str(r, NV_TABLE_CHECKBOX_LABEL, 0u, 6u);  // "Accept"
  }

  const NvTableView views[4] = {cb_tbl.view(), visual_tbl.view(), typo_tbl.view(), inter_tbl.view()};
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
  facts.layout_direction[3u] = NV_LAYOUT_DIR_RTL;
  facts.bind(sv);

  const auto reader = nv::host::SceneReader::open(&sv);
  assert(reader.has_value());
  nv::host::SceneTables tables;
  tables.bind(*reader);
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_CHECKBOX_KEY});
  assert(tbl.has_value());

  CheckboxResolvedState s3;
  assert(resolve_checkbox_state(*reader, tables, *tbl, 3u, s3));
  assert(s3.is_indeterminate() && !s3.is_checked());
  assert(s3.aria_checked() == NV_ARIA_TRI_STATE_MIXED);
  assert(!s3.disabled && s3.core_disabled && s3.effective_disabled());
  assert(s3.label == "Select all");
  assert(s3.tint.has_value() && s3.tint->packed == custom_tint.packed);
  assert(s3.style.visual_background.has_value() && s3.style.visual_background->packed == custom_bg.packed);
  assert(s3.style.has_explicit_opacity);
  assert(s3.style.text_color.has_value() && s3.style.text_color->packed == custom_fg.packed);
  assert(s3.style.font_size.has_value() && std::fabs(*s3.style.font_size - 16.0f) < 1e-4f);
  assert(s3.style.font_weight.has_value() && *s3.style.font_weight == 600u);
  assert(s3.rtl);
  assert(checkbox_subtag(*reader, 3u) == 0u);

  CheckboxResolvedState s4;
  assert(resolve_checkbox_state(*reader, tables, *tbl, 4u, s4));
  assert(s4.is_checked() && !s4.rtl && s4.defer_to_children() && checkbox_subtag(*reader, 4u) == 1u);

  CheckboxResolvedState s6;
  assert(resolve_checkbox_state(*reader, tables, *tbl, 6u, s6));
  assert(!s6.is_checked() && !s6.defer_to_children() && checkbox_subtag(*reader, 6u) == 0u);
  assert(s6.label == "Accept");

  CheckboxResolvedState missing;
  assert(!resolve_checkbox_state(*reader, tables, *tbl, 1u, missing));

  // Verify CheckboxPaintState batch prepare & pruning.
  CheckboxPaintState paint_state;
  const uint32_t dirty[] = {3u, 4u, 6u};
  size_t invalidations = 0u;
  nv::host::PaintInvalidator inv{[](void* u, uint32_t) noexcept { ++(*static_cast<size_t*>(u)); }, &invalidations};
  paint_state.prepare_batch(*reader, tables, *tbl, dirty, {}, inv, true);
  assert(paint_state.size() == 3u && invalidations == 3u);
  assert(paint_state.find(3u) != nullptr && paint_state.find(3u)->state == NV_CHECKBOX_STATE_INDETERMINATE);
  const uint32_t detached[] = {4u};
  paint_state.prepare_batch(*reader, tables, *tbl, {}, detached, inv, false);
  assert(paint_state.size() == 2u && paint_state.find(4u) == nullptr);
}

}  // namespace

int main() {
  test_policy_and_tri_state_geometry();
  test_scene_resolution_and_deferral();
  std::puts("nv_checkbox_cxx_test: ok");
  return 0;
}
