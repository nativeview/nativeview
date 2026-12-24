#include <algorithm>
#include <array>
#include <bit>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <string_view>
#include <vector>

// Include module headers FIRST and core headers SECOND to prove independent compilation without
// redefinition errors.
#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/nv_button_values.generated.h>
#include <nv/button/state.hpp>
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>

void test_core_first_include_order();

namespace {

using namespace nv::button;

void set_field_bits(uint32_t* row, nv::host::FieldSpec f, uint32_t v) {
  uint32_t* w = row + f.word;
  if (f.opt == NV_OPT_WIDE_BIT) {
    *w |= (uint32_t{1} << f.shift);
    row[f.val_word] = v;
    return;
  }
  const uint32_t mask = (f.bits == 32u ? 0xFFFFFFFFu : ((uint32_t{1} << f.bits) - 1u)) << f.shift;
  uint32_t enc = v;
  if (f.opt == NV_OPT_PLUS_ONE) {
    enc = v + 1u;
  } else if (f.opt == NV_OPT_BIT0_PRESENT) {
    enc = (v << 1u) | 1u;
  }
  *w = (*w & ~mask) | ((enc << f.shift) & mask);
  if (f.explicit_bit != 0xFFu) {
    row[0] |= (uint32_t{1} << f.explicit_bit);
  }
}

void set_field_f32(uint32_t* row, nv::host::FieldSpec f, float v) {
  set_field_bits(row, f, std::bit_cast<uint32_t>(v));
}

void set_field_str(uint32_t* row, nv::host::FieldSpec f, uint32_t off, uint32_t len) {
  row[f.word] = off;
  row[f.word + 1u] = len;
}

struct SparseTableStorage {
  uint64_t key = 0u;
  uint32_t slot = 0u;
  uint32_t words = 0u;
  std::vector<uint32_t> data;
  std::vector<uint32_t> owners;
  uint32_t dir[1] = {0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};

  void init(const NvTableDesc& desc, uint32_t table_slot) {
    key = desc.key;
    slot = table_slot;
    words = desc.words;
    data.clear();
    owners.clear();
    page.fill(0u);
  }

  uint32_t* add_row(const NvTableDesc& desc, uint32_t node_idx, NvNodeRow* rows) {
    const uint32_t r = static_cast<uint32_t>(owners.size());
    owners.push_back(node_idx);
    const size_t off = data.size();
    data.resize(off + words);
    std::memcpy(data.data() + off, desc.defaults, words * sizeof(uint32_t));
    page[node_idx] = r + 1u;
    rows[node_idx].table_set[slot >> 5u] |= (uint32_t{1} << (slot & 31u));
    return data.data() + off;
  }

  NvTableView view() const {
    NvTableView tv{};
    tv.key_lo = static_cast<uint32_t>(key & 0xFFFFFFFFu);
    tv.key_hi = static_cast<uint32_t>(key >> 32u);
    tv.slot = slot;
    tv.words = words;
    tv.row_count = static_cast<uint32_t>(owners.size());
    tv.rows = data.data();
    tv.owners = owners.data();
    tv.row_index_dir = dir;
    tv.row_index_dir_len = 1u;
    tv.row_index_pages = page.data();
    tv.row_index_page_count = 1u;
    return tv;
  }
};

void test_policy_projection_and_clamping() {
  // Policy helpers reflect generated BUTTON_POLICY verbatim and clamp out-of-range enum values.
  assert(policy_height_px(NV_BUTTON_SIZE_SM) == static_cast<float>(NV_BUTTON_HEIGHT_PX[0]));
  assert(policy_height_px(NV_BUTTON_SIZE_MD) == static_cast<float>(NV_BUTTON_HEIGHT_PX[1]));
  assert(policy_height_px(NV_BUTTON_SIZE_LG) == static_cast<float>(NV_BUTTON_HEIGHT_PX[2]));
  assert(policy_height_px(99u) == static_cast<float>(NV_BUTTON_HEIGHT_PX[NV_BUTTON_SIZE_MD]));

  assert(policy_variant_fill(NV_BUTTON_VARIANT_PRIMARY).packed ==
         static_cast<uint32_t>(NV_BUTTON_VARIANT_FILL_RGBA[NV_BUTTON_VARIANT_PRIMARY]));
  assert(policy_variant_fill(NV_BUTTON_VARIANT_DESTRUCTIVE).packed ==
         static_cast<uint32_t>(NV_BUTTON_VARIANT_FILL_RGBA[NV_BUTTON_VARIANT_DESTRUCTIVE]));
  assert(policy_variant_fill(255u).packed ==
         static_cast<uint32_t>(NV_BUTTON_VARIANT_FILL_RGBA[NV_BUTTON_VARIANT_PRIMARY]));
  // The dark scheme reads the generated `*_DARK_RGBA` tables (Secondary differs, Primary does not).
  assert(policy_variant_fill(NV_BUTTON_VARIANT_SECONDARY, true).packed ==
         static_cast<uint32_t>(NV_BUTTON_VARIANT_FILL_DARK_RGBA[NV_BUTTON_VARIANT_SECONDARY]));
  assert(policy_variant_fill(NV_BUTTON_VARIANT_SECONDARY, true).packed !=
         policy_variant_fill(NV_BUTTON_VARIANT_SECONDARY).packed);
  assert(policy_variant_fg(NV_BUTTON_VARIANT_GHOST, true).packed ==
         static_cast<uint32_t>(NV_BUTTON_VARIANT_FG_DARK_RGBA[NV_BUTTON_VARIANT_GHOST]));
  assert(policy_variant_border(NV_BUTTON_VARIANT_OUTLINE, true).packed ==
         static_cast<uint32_t>(NV_BUTTON_VARIANT_BORDER_DARK_RGBA[NV_BUTTON_VARIANT_OUTLINE]));
  assert(policy_variant_fill(255u, true).packed == policy_variant_fill(NV_BUTTON_VARIANT_PRIMARY, true).packed);

  const auto c = nv::host::rgba_color(0x25u, 0x63u, 0xEBu, 200u);
  assert(scale_alpha(c, 0.5f).a() == 100u);
  assert(scale_alpha(c, -1.0f).a() == 0u);
  assert(scale_alpha(c, 2.0f).a() == 200u);

  const auto dots = compute_loading_dots(10.0f, 20.0f, 100.0f, 40.0f);
  assert(std::fabs(dots.radius - 3.2f) < 1e-4f);
  assert(std::fabs(dots.cx - 60.0f) < 1e-4f);
  assert(std::fabs(dots.cy - 40.0f) < 1e-4f);
  assert(std::fabs(dots.spacing - 3.2f * 3.2f) < 1e-4f);

  // `measure_button_leaf` helper (`nv/host/leaf_measure.hpp`).
  std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_BUTTON_DEFAULTS, sizeof(row));
  const char txt[] = "Submit";
  set_field_str(row.data(), NV_TABLE_BUTTON_LABEL, 0u, 6u);
  set_field_bits(row.data(), NV_TABLE_BUTTON_SIZE, NV_BUTTON_SIZE_LG);
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.row_words = row.data();
  in.row_word_count = NV_TABLE_BUTTON_WORDS;
  in.text_slab = NvStrSlice{reinterpret_cast<const uint8_t*>(txt), 6u};
  in.measure_text = [](void*, NvStrSlice, float, uint16_t, float, float* ow, float* oh) {
    *ow = 50.0f;
    *oh = 18.0f;
  };
  float mw = 0.0f, mh = 0.0f;
  assert(measure_button_leaf(in, mw, mh));
  assert(std::fabs(mw - (50.0f + policy_hpad_px(NV_BUTTON_SIZE_LG) * 2.0f)) < 0.01f);
  assert(std::fabs(mh - policy_height_px(NV_BUTTON_SIZE_LG)) < 0.01f);
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_button_leaf(in, mw, mh));
}

void test_button_resolution_overrides_and_visual_children() {
  // Synthetic scene layout (node indices 1..9):
  //   1: Root
  //   2: Default Primary button ("Save") -> policy defaults
  //   3: Primary button with tint + Visual/Typography overrides ("Custom")
  //   4: Outline button with tint + disabled + loading ("Submitting") -> opacity 0.5, border+fg tinted
  //   5: Secondary button with visual child (node 6) -> defer_to_children = true
  //   6: Live visual child of node 5
  //   7: Ghost button with ONLY hidden/display:none child (node 8) -> defer_to_children = false
  //   8: display:none child of node 7
  //   9: Pressable node (role=Reset, loading=true) under disabled interaction parent (node 10)
  //  10: Disabled parent container
  const std::string slab = "SaveCustomSubmittingChildBtnGhost";
  // "Save"       = [0, 4)
  // "Custom"     = [4, 10)
  // "Submitting" = [10, 20)
  // "ChildBtn"   = [20, 28)
  // "Ghost"      = [28, 33)

  constexpr uint32_t kCap = 12u;
  std::array<NvNodeRow, kCap> rows{};
  std::array<NvLayoutRect, kCap> rects{};
  for (uint32_t i = 1u; i <= 10u; ++i) {
    rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[i].generation = 0u;
    rows[i].primary_slot = NV_PRIMARY_SLOT_NONE;
    rows[i].parent = (i == 1u) ? 0u : 1u;
  }
  rows[6].parent = 5u;
  rows[8].parent = 7u;
  rows[9].parent = 10u;

  // Children slab: node 5 -> [6], node 7 -> [8], node 10 -> [9].
  const uint32_t children_slab[3] = {6u, 8u, 9u};
  rows[5].child_off = 0u;
  rows[5].child_len = 1u;
  rows[7].child_off = 1u;
  rows[7].child_len = 1u;
  rows[10].child_off = 2u;
  rows[10].child_len = 1u;

  SparseTableStorage button_tbl, pressable_tbl, visual_tbl, typo_tbl, interaction_tbl;
  button_tbl.init(NV_TABLE_BUTTON_DESC, 0u);
  pressable_tbl.init(NV_TABLE_PRESSABLE_DESC, 1u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 2u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 3u);
  interaction_tbl.init(NV_TABLE_INTERACTION_DESC, 4u);

  // Node 2: default Primary Md button ("Save").
  {
    uint32_t* r = button_tbl.add_row(NV_TABLE_BUTTON_DESC, 2u, rows.data());
    set_field_str(r, NV_TABLE_BUTTON_LABEL, 0u, 4u);
    rows[2].primary_slot = 0u;
  }

  // Node 3: Primary Lg Submit with tint AND explicit Visual + Typography overrides.
  const auto custom_bg = nv::host::rgba_color(0x7Cu, 0x3Au, 0xEDu, 0xFFu);
  const auto custom_border = nv::host::rgba_color(0x4Cu, 0x1Du, 0x95u, 0xFFu);
  const auto custom_fg = nv::host::rgba_color(0xFEu, 0xF0u, 0x8Au, 0xFFu);
  const auto tint_green = nv::host::rgba_color(0x10u, 0xB9u, 0x81u, 0xFFu);
  {
    uint32_t* r = button_tbl.add_row(NV_TABLE_BUTTON_DESC, 3u, rows.data());
    set_field_str(r, NV_TABLE_BUTTON_LABEL, 4u, 6u);
    set_field_bits(r, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_PRIMARY);
    set_field_bits(r, NV_TABLE_BUTTON_SIZE, NV_BUTTON_SIZE_LG);
    set_field_bits(r, NV_TABLE_BUTTON_ROLE, NV_BUTTON_ROLE_SUBMIT);
    set_field_bits(r, NV_TABLE_BUTTON_TINT, tint_green.packed);
    rows[3].primary_slot = 0u;

    uint32_t* vr = visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 3u, rows.data());
    set_field_bits(vr, NV_TABLE_VISUAL_BACKGROUND, custom_bg.packed);
    set_field_bits(vr, NV_TABLE_VISUAL_BORDER_COLOR, custom_border.packed);
    set_field_f32(vr, NV_TABLE_VISUAL_BORDER_WIDTH, 3.0f);
    set_field_f32(vr, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
    set_field_f32(vr, NV_TABLE_VISUAL_OPACITY, 0.8f);

    uint32_t* tr = typo_tbl.add_row(NV_TABLE_TYPOGRAPHY_DESC, 3u, rows.data());
    set_field_bits(tr, NV_TABLE_TYPOGRAPHY_COLOR, custom_fg.packed);
    set_field_f32(tr, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 22.0f);
    set_field_bits(tr, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);
  }

  // Node 4: Outline Sm button with tint + loading -> border & fg adopt tint, opacity drops to 0.5.
  {
    uint32_t* r = button_tbl.add_row(NV_TABLE_BUTTON_DESC, 4u, rows.data());
    set_field_str(r, NV_TABLE_BUTTON_LABEL, 10u, 10u);
    set_field_bits(r, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_OUTLINE);
    set_field_bits(r, NV_TABLE_BUTTON_SIZE, NV_BUTTON_SIZE_SM);
    set_field_bits(r, NV_TABLE_BUTTON_LOADING, 1u);
    set_field_bits(r, NV_TABLE_BUTTON_TINT, tint_green.packed);
    rows[4].primary_slot = 0u;
  }

  // Node 5: Secondary button with live visual child (node 6).
  {
    uint32_t* r = button_tbl.add_row(NV_TABLE_BUTTON_DESC, 5u, rows.data());
    set_field_str(r, NV_TABLE_BUTTON_LABEL, 20u, 8u);
    set_field_bits(r, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_SECONDARY);
    rows[5].primary_slot = 0u;
  }

  // Node 7: Ghost button whose only child (node 8) has `display: none`.
  {
    uint32_t* r = button_tbl.add_row(NV_TABLE_BUTTON_DESC, 7u, rows.data());
    set_field_str(r, NV_TABLE_BUTTON_LABEL, 28u, 5u);
    set_field_bits(r, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_GHOST);
    set_field_bits(r, NV_TABLE_BUTTON_TINT, tint_green.packed);
    rows[7].primary_slot = 0u;
  }

  // Node 9: Pressable under disabled ancestor (node 10).
  {
    uint32_t* r = pressable_tbl.add_row(NV_TABLE_PRESSABLE_DESC, 9u, rows.data());
    set_field_bits(r, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_RESET);
    set_field_bits(r, NV_TABLE_PRESSABLE_LOADING, 1u);
    rows[9].primary_slot = 1u;

    uint32_t* ir = interaction_tbl.add_row(NV_TABLE_INTERACTION_DESC, 10u, rows.data());
    set_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
  }

  const NvTableView table_views[5] = {
      button_tbl.view(), pressable_tbl.view(), visual_tbl.view(), typo_tbl.view(), interaction_tbl.view(),
  };

  NvSceneView sv{};
  sv.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  sv.node_capacity = kCap;
  sv.rows = rows.data();
  sv.rects = rects.data();
  sv.children_slab = children_slab;
  sv.children_slab_len = 3u;
  sv.text_slab = reinterpret_cast<const uint8_t*>(slab.data());
  sv.text_slab_len = static_cast<uint32_t>(slab.size());
  sv.tables = table_views;
  sv.table_count = 5u;

  nv::host::SceneFactsTable facts{};
  facts.top_layer_states.assign(kCap, 0u);
  facts.box_kinds.assign(kCap, NV_BOX_KIND_BOX);
  facts.box_kinds[8u] = NV_BOX_KIND_NONE;  // node 8 is display:none!
  facts.bind(sv);

  const auto reader = nv::host::SceneReader::open(&sv);
  assert(reader.has_value());
  nv::host::SceneTables tables;
  tables.bind(*reader);
  const auto btbl = reader->find_table(nv::host::Key64{NV_TABLE_BUTTON_KEY});
  const auto ptbl = reader->find_table(nv::host::Key64{NV_TABLE_PRESSABLE_KEY});
  assert(btbl.has_value() && ptbl.has_value());

  // 1. Default Primary Md button.
  ButtonResolvedState s2;
  assert(resolve_button_state(*reader, tables, *btbl, 2u, s2));
  assert(s2.label == "Save");
  assert(s2.display_label() == "Save");
  assert(s2.variant == NV_BUTTON_VARIANT_PRIMARY);
  assert(s2.size == NV_BUTTON_SIZE_MD);
  assert(s2.role == NV_BUTTON_ROLE_BUTTON);
  assert(!s2.effective_disabled() && !s2.defer_to_children() && !s2.has_custom_style());
  assert(s2.background_color.packed == policy_variant_fill(NV_BUTTON_VARIANT_PRIMARY).packed);
  assert(s2.foreground_color.packed == policy_variant_fg(NV_BUTTON_VARIANT_PRIMARY).packed);
  assert(s2.border_width == 0.0f);
  assert(s2.border_radius == policy_radius_px());
  assert(s2.font_size == policy_font_size_px(NV_BUTTON_SIZE_MD));
  assert(s2.font_weight == 600u);
  assert(s2.opacity == 1.0f);

  // 2. Explicit Visual + Typography overrides beat tint and policy defaults.
  ButtonResolvedState s3;
  assert(resolve_button_state(*reader, tables, *btbl, 3u, s3));
  assert(s3.label == "Custom" && s3.is_submit() && s3.has_custom_style());
  assert(s3.background_color.packed == custom_bg.packed);
  assert(s3.border_color.packed == custom_border.packed);
  assert(s3.border_width == 3.0f && s3.border_radius == 20.0f);
  assert(std::fabs(s3.opacity - 0.8f) < 1e-5f);
  // Explicit Visual.opacity is applied by the host layer -> disabled_alpha_scale stays 1.0.
  assert(std::fabs(s3.disabled_alpha_scale() - 1.0f) < 1e-5f);
  assert(s3.foreground_color.packed == custom_fg.packed);
  assert(s3.font_size == 22.0f && s3.font_weight == 700u);
  assert(s3.min_height == policy_height_px(NV_BUTTON_SIZE_LG));

  // 3. Outline + tint + loading -> border & fg use tint, opacity = 0.5, effective_disabled = true.
  ButtonResolvedState s4;
  assert(resolve_button_state(*reader, tables, *btbl, 4u, s4));
  assert(s4.loading && s4.effective_disabled());
  assert(s4.display_label() == "\xE2\x80\xA6");
  assert(s4.background_color.a() == 0u);
  assert(s4.border_color.packed == tint_green.packed);
  assert(s4.border_width == policy_border_px());
  assert(s4.foreground_color.packed == tint_green.packed);
  assert(s4.font_size == policy_font_size_px(NV_BUTTON_SIZE_SM));
  assert(std::fabs(s4.opacity - 0.5f) < 1e-5f);
  // No explicit Visual.opacity + disabled/loading -> disabled_alpha_scale is 0.5.
  assert(std::fabs(s4.disabled_alpha_scale() - 0.5f) < 1e-5f);

  // 4. Visual child deferral: node 5 has live visual child (node 6).
  ButtonResolvedState s5;
  assert(resolve_button_state(*reader, tables, *btbl, 5u, s5));
  assert(s5.has_visual_children && s5.defer_to_children());
  assert(s5.display_label().empty());
  assert(button_subtag(*reader, 5u, false) == 1u);
  assert(button_subtag(*reader, 3u, true) == 2u);
  assert(!s5.is_dark && s5.background_color.packed == policy_variant_fill(NV_BUTTON_VARIANT_SECONDARY).packed);

  // 4b. Without an explicit `Visual.color_scheme`, the host's dark default selects the dark palette.
  ButtonResolvedState s5_dark;
  assert(resolve_button_state(*reader, tables, *btbl, 5u, s5_dark, true));
  assert(s5_dark.is_dark);
  assert(s5_dark.background_color.packed == policy_variant_fill(NV_BUTTON_VARIANT_SECONDARY, true).packed);
  assert(s5_dark.foreground_color.packed == policy_variant_fg(NV_BUTTON_VARIANT_SECONDARY, true).packed);
  assert(s5_dark.border_color.packed == policy_variant_border(NV_BUTTON_VARIANT_SECONDARY, true).packed);
  assert(!(s5_dark == s5));

  // 5. display:none child (node 8) is NOT a visual child -> node 7 does NOT defer.
  ButtonResolvedState s7;
  assert(resolve_button_state(*reader, tables, *btbl, 7u, s7));
  assert(!s7.has_visual_children && !s7.defer_to_children());
  assert(s7.display_label() == "Ghost");
  assert(s7.foreground_color.packed == tint_green.packed);
  assert(s7.border_width == 0.0f);
  assert(button_subtag(*reader, 7u, false) == 0u);

  // 6. Absent button node returns false.
  ButtonResolvedState missing;
  assert(!resolve_button_state(*reader, tables, *btbl, 1u, missing));

  // 7. Pressable under disabled ancestor inherits core_disabled.
  PressableState p9;
  assert(resolve_pressable_state(*reader, tables, *ptbl, 9u, p9));
  assert(p9.role == NV_BUTTON_ROLE_RESET && p9.loading && p9.core_disabled && p9.effective_disabled());
}

}  // namespace

// The busy indicator takes the label's place, so `loading` never changes the measured size.
void test_loading_keeps_the_measured_size() {
  const std::string_view labels = "Save changes";
  for (const uint32_t len : {12u, 1u, 0u}) {
    std::array<uint32_t, NV_TABLE_BUTTON_WORDS> row{};
    std::copy(std::begin(NV_TABLE_BUTTON_DEFAULTS), std::end(NV_TABLE_BUTTON_DEFAULTS), row.begin());
    row[NV_TABLE_BUTTON_LABEL.word] = 0u;
    row[NV_TABLE_BUTTON_LABEL.word + 1u] = len;
    NvLeafMeasureInput in{};
    in.known_width = std::numeric_limits<float>::quiet_NaN();
    in.known_height = std::numeric_limits<float>::quiet_NaN();
    in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
    in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
    in.row_words = row.data();
    in.row_word_count = static_cast<uint32_t>(row.size());
    in.text_slab = NvStrSlice{reinterpret_cast<const uint8_t*>(labels.data()), labels.size()};
    float idle_w = 0.0f, idle_h = 0.0f, busy_w = 0.0f, busy_h = 0.0f;
    assert(measure_button_leaf(in, idle_w, idle_h));
    set_field_bits(row.data(), NV_TABLE_BUTTON_LOADING, 1u);
    assert(measure_button_leaf(in, busy_w, busy_h));
    assert(idle_w > 0.0f && idle_w == busy_w && idle_h == busy_h);
  }
}

int main() {
  test_core_first_include_order();
  test_policy_projection_and_clamping();
  test_button_resolution_overrides_and_visual_children();
  test_loading_keeps_the_measured_size();
  std::puts("nv_button_cxx_test: ok");
  return 0;
}
