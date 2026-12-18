// C++20 unit tests for `nv::select`: generated policy/tables/events, zero-copy `SelectOptions`
// validation & decoding (bounds/flags/padding/UTF-8), index payload codec, RTL trigger geometry,
// scene resolution, `SelectOptionsCache` / `SelectPaintState`, and visual-child deferral.
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/select/nv_select_policy.generated.h>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#include <nv/testing/synthetic_scene.hpp>

#include <array>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace {

using namespace nv::select;
using nv::testing::SyntheticTable;
using nv::testing::write_field_bits;
using nv::testing::write_field_str;

// `measure_select_leaf`: content-sized trigger from the row's placeholder + sizing label.
void test_measure_select_leaf() {
  // Fake measurer: 7px per byte at 14px, scaled by font size; 17px line height.
  const auto measure = [](void*, NvStrSlice text, float font_size, uint16_t, float, float* w, float* h) noexcept {
    *w = static_cast<float>(text.len) * 7.0f * (font_size / 14.0f);
    *h = font_size * 1.2f;
  };
  const char slab[] = "ChooseGermany\nUnited States of America";  // placeholder [0, 6), labels [6, 38)
  std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_SELECT_DEFAULTS, sizeof(row));
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.row_words = row.data();
  in.row_word_count = NV_TABLE_SELECT_WORDS;
  in.text_slab = NvStrSlice{reinterpret_cast<const uint8_t*>(slab), sizeof(slab) - 1u};
  in.measure_text = measure;
  const float chrome = policy_padding_x_px() * 2.0f + policy_chevron_size_px() + policy_chevron_gap_px();
  const auto near = [](float a, float b) { return std::fabs(a - b) < 0.01f; };
  float mw = 0.0f, mh = 0.0f;

  // Empty row: minimum width, policy height.
  assert(measure_select_leaf(in, mw, mh) && near(mw, policy_min_width_px()) && near(mh, policy_default_height_px()));
  // Placeholder only.
  write_field_str(row.data(), NV_TABLE_SELECT_PLACEHOLDER, 0u, 6u);
  assert(measure_select_leaf(in, mw, mh) && near(mw, 42.0f + chrome) && near(mh, policy_default_height_px()));
  // The widest option label wins.
  write_field_str(row.data(), NV_TABLE_SELECT_SIZING_LABELS, 6u, 32u);
  assert(measure_select_leaf(in, mw, mh) && near(mw, 168.0f + chrome));
  // The placeholder sizes the trigger only while no option is selected.
  write_field_str(row.data(), NV_TABLE_SELECT_SIZING_LABELS, 6u, 7u);  // one option: "Germany" (49)
  write_field_str(row.data(), NV_TABLE_SELECT_PLACEHOLDER, 0u, 13u);   // "ChooseGermany" (91)
  assert(measure_select_leaf(in, mw, mh) && near(mw, 91.0f + chrome));
  write_field_bits(row.data(), NV_TABLE_SELECT_SELECTED_INDEX, 0u);
  assert(measure_select_leaf(in, mw, mh) && near(mw, 49.0f + chrome));
  write_field_bits(row.data(), NV_TABLE_SELECT_SELECTED_INDEX, 1u);  // out of range
  assert(measure_select_leaf(in, mw, mh) && near(mw, 91.0f + chrome));
  write_field_bits(row.data(), NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(-1));
  write_field_str(row.data(), NV_TABLE_SELECT_PLACEHOLDER, 0u, 6u);
  write_field_str(row.data(), NV_TABLE_SELECT_SIZING_LABELS, 6u, 32u);
  // Explicit padding replaces the default padding; padding and border leave the content box.
  in.padding_x = 32.0f;
  in.border_width = 2.0f;
  assert(measure_select_leaf(in, mw, mh) && near(mw, 168.0f + policy_chevron_size_px() + policy_chevron_gap_px()));
  in.padding_x = 0.0f;
  in.border_width = 0.0f;
  // Authored font size scales the label and grows the height past the policy height.
  in.flags = NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT;
  in.font_size = 42.0f;
  assert(measure_select_leaf(in, mw, mh) && near(mw, 504.0f + chrome) && near(mh, std::ceil(42.0f * 1.2f)));
  // Inherited (non-authored) font size is ignored in favour of the policy font.
  in.flags = 0u;
  assert(measure_select_leaf(in, mw, mh) && near(mw, 168.0f + chrome));
  // A toolkit control height replaces the policy height.
  assert(measure_select_leaf(in, mw, mh, 22.0f) && near(mh, 22.0f));
  // Definite space clamps; MinContent falls to the floor; known dimensions win.
  in.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  in.avail_width = 100.0f;
  assert(measure_select_leaf(in, mw, mh) && near(mw, 100.0f));
  in.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  assert(measure_select_leaf(in, mw, mh) && near(mw, policy_min_width_px()));
  in.known_width = 240.0f;
  in.known_height = 44.0f;
  assert(measure_select_leaf(in, mw, mh) && near(mw, 240.0f) && near(mh, 44.0f));
  // Without a text measurer the trigger still gets its chrome and floor.
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.measure_text = nullptr;
  assert(measure_select_leaf(in, mw, mh) && near(mw, policy_min_width_px()));

  // `measure_native_select_leaf`: the probed toolkit control sizes the trigger, floored at the
  // minimum width; the probe sees every trigger label; off the UI thread the content measure runs
  // at the last native height.
  in.measure_text = measure;
  nv::host::LeafNativeHeight last;
  bool on_ui_thread = true;
  float native_w = 260.4f;
  std::string seen;
  const auto probe = [&](float& w, float& h) {
    seen.clear();
    for_each_trigger_label(in, [&](std::string_view label) { seen.append(label).push_back('|'); });
    w = native_w;
    h = 21.3f;
    return on_ui_thread;
  };
  assert(measure_native_select_leaf(in, last, probe, mw, mh) && near(mw, 261.0f) && near(mh, 22.0f));
  assert(seen == "Germany|United States of America|Choose|");
  native_w = 30.0f;
  assert(measure_native_select_leaf(in, last, probe, mw, mh) && near(mw, policy_min_width_px()) && near(mh, 22.0f));
  in.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  assert(measure_native_select_leaf(in, last, probe, mw, mh) && near(mw, policy_min_width_px()));
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  on_ui_thread = false;
  assert(measure_native_select_leaf(in, last, probe, mw, mh) && near(mw, 168.0f + chrome) && near(mh, 22.0f));
  nv::host::LeafNativeHeight fresh;
  assert(measure_native_select_leaf(in, fresh, probe, mw, mh) && near(mh, policy_default_height_px()));
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  on_ui_thread = true;
  assert(!measure_native_select_leaf(in, last, probe, mw, mh));
  in.flags = 0u;
  // Visual children take over sizing.
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  assert(!measure_select_leaf(in, mw, mh));
}

void test_policy_codec_and_options_validation() {
  assert(policy_default_height_px() == static_cast<float>(NV_SELECT_DEFAULT_HEIGHT_PX));
  assert(policy_min_width_px() == static_cast<float>(NV_SELECT_MIN_WIDTH_PX));
  assert(policy_corner_radius_px() == static_cast<float>(NV_SELECT_CORNER_RADIUS_PX));
  assert(policy_padding_x_px() == static_cast<float>(NV_SELECT_PADDING_X_PX));
  assert(policy_chevron_size_px() == static_cast<float>(NV_SELECT_CHEVRON_SIZE_PX));
  assert(policy_chevron_gap_px() == static_cast<float>(NV_SELECT_CHEVRON_GAP_PX));
  assert(policy_font_size_px() == static_cast<float>(NV_SELECT_FONT_SIZE_PX));
  assert(policy_bg_color().packed == static_cast<uint32_t>(NV_SELECT_BG_RGBA));
  assert(policy_border_color().packed == static_cast<uint32_t>(NV_SELECT_BORDER_RGBA));
  assert(policy_text_color().packed == static_cast<uint32_t>(NV_SELECT_TEXT_RGBA));
  assert(policy_placeholder_color().packed == static_cast<uint32_t>(NV_SELECT_PLACEHOLDER_RGBA));
  assert(policy_tint_color().packed == static_cast<uint32_t>(NV_SELECT_TINT_RGBA));
  assert(std::fabs(policy_disabled_alpha() - 0.5f) < 1e-6f);
  assert(NV_SELECT_EVENT_CHANGE == 0);

  // Index payload codec.
  assert(encode_select_index(std::nullopt) == kSelectNone);
  assert(encode_select_index(0u) == 0u);
  assert(encode_select_index(42u) == 42u);
  assert(!decode_select_index(kSelectNone).has_value());
  assert(decode_select_index(0u) == 0u);
  assert(decode_select_index(42u) == 42u);

  // Valid roundtrip including disabled option and multibyte UTF-8.
  const std::array<SelectOptionView, 3> items{{
      {"a", "Alpha", false},
      {"b", "Beta", true},
      {"c", "\xCE\x93\xCE\xAC\xCE\xBC\xCE\xBC\xCE\xB1", false},
  }};
  const std::vector<uint8_t> bytes = encode_select_options_bytes(items);
  assert(!bytes.empty() && (bytes.size() % 4u) == 0u);

  const auto view = SelectOptions::from_bytes(bytes);
  assert(view.has_value() && view->size() == 3u && !view->empty());
  assert(view->get(0u) == items[0]);
  assert(view->get(1u) == items[1]);
  assert(view->get(2u) == items[2]);
  assert(!view->get(3u).has_value());

  size_t count = 0u;
  view->for_each([&](SelectOptionView v) {
    assert(v == items[count]);
    ++count;
  });
  assert(count == 3u);

  // Valid empty options buffer (`[0]`).
  const std::array<uint32_t, 1> zero_words{0u};
  const auto empty_view = SelectOptions::from_words(zero_words);
  assert(empty_view.has_value() && empty_view->empty());

  // Malformed buffers rejected strictly.
  assert(!SelectOptions::from_bytes({}).has_value());
  const std::array<uint8_t, 3> short_buf{0u, 0u, 0u};
  assert(!SelectOptions::from_bytes(short_buf).has_value());

  // Count > MAX_SELECT_OPTIONS rejected.
  const std::array<uint32_t, 1> too_many{static_cast<uint32_t>(kMaxSelectOptions + 1u)};
  assert(!SelectOptions::from_words(too_many).has_value());

  // Upper flag bits rejected (word 1 = flags of option 0).
  std::vector<uint8_t> bad_flags = bytes;
  bad_flags[4] = 0x02u;
  assert(!SelectOptions::from_bytes(bad_flags).has_value());

  // Non-zero trailing padding byte rejected (option 0 value is "a" -> len=1 at word 2, data at bytes[12..15]).
  std::vector<uint8_t> bad_pad = bytes;
  bad_pad[13] = 0xFFu;
  assert(!SelectOptions::from_bytes(bad_pad).has_value());

  // Invalid UTF-8 rejected (raw 0xFF, overlong 2-byte, UTF-16 surrogate, > U+10FFFF).
  std::vector<uint8_t> bad_utf8 = bytes;
  bad_utf8[12] = 0xFFu;
  assert(!SelectOptions::from_bytes(bad_utf8).has_value());

  test_measure_select_leaf();

  const auto make_raw_one_opt = [](std::span<const uint8_t> val_bytes) {
    std::vector<uint8_t> out;
    const auto push32 = [&](uint32_t v) {
      out.push_back(static_cast<uint8_t>(v & 0xFFu));
      out.push_back(static_cast<uint8_t>((v >> 8u) & 0xFFu));
      out.push_back(static_cast<uint8_t>((v >> 16u) & 0xFFu));
      out.push_back(static_cast<uint8_t>((v >> 24u) & 0xFFu));
    };
    push32(1u);  // count
    push32(0u);  // flags
    push32(static_cast<uint32_t>(val_bytes.size()));
    out.insert(out.end(), val_bytes.begin(), val_bytes.end());
    out.insert(out.end(), (4u - (val_bytes.size() % 4u)) % 4u, 0u);
    push32(0u);  // empty label
    return out;
  };
  const std::array<uint8_t, 2> overlong_utf8{0xC0u, 0xAFu};
  const std::array<uint8_t, 3> surrogate_utf8{0xEDu, 0xA0u, 0x80u};
  const std::array<uint8_t, 4> above_max_utf8{0xF4u, 0x90u, 0x80u, 0x80u};
  assert(!SelectOptions::from_bytes(make_raw_one_opt(overlong_utf8)).has_value());
  assert(!SelectOptions::from_bytes(make_raw_one_opt(surrogate_utf8)).has_value());
  assert(!SelectOptions::from_bytes(make_raw_one_opt(above_max_utf8)).has_value());

  // Trailing extra word rejected.
  std::vector<uint8_t> extra = bytes;
  extra.insert(extra.end(), 4u, 0u);
  assert(!SelectOptions::from_bytes(extra).has_value());

  // Truncated buffer rejected.
  assert(!SelectOptions::from_bytes(std::span<const uint8_t>(bytes.data(), bytes.size() - 4u)).has_value());
}

void test_geometry_and_scene_resolution() {
  // LTR vs RTL chevron placement + disabled alpha + deferral.
  SelectEntry e{};
  e.display_text = "Alpha";
  e.is_placeholder = false;
  const auto g_ltr = compute_select_geometry(e, 180.0f, 36.0f);
  assert(g_ltr.has_value() && g_ltr->draw_chevron && g_ltr->box.draw_bg && g_ltr->box.draw_border);
  assert(g_ltr->box.icon_cx > 150.0f && g_ltr->box.text_left < g_ltr->box.icon_cx);
  assert(g_ltr->p1y > g_ltr->p0y && g_ltr->p2x > g_ltr->p0x);

  SelectEntry e_rtl = e;
  e_rtl.rtl = true;
  e_rtl.disabled = true;
  const auto g_rtl = compute_select_geometry(e_rtl, 180.0f, 36.0f);
  assert(g_rtl.has_value() && g_rtl->draw_chevron);
  assert(g_rtl->box.icon_cx < 30.0f && g_rtl->box.text_left > g_rtl->box.icon_cx);
  assert(std::fabs(g_rtl->box.disabled_layer_alpha - policy_disabled_alpha()) < 1e-6f);
  assert(g_rtl->box.text_color.a() == policy_text_color().a());

  e_rtl.style.has_explicit_opacity = true;
  const auto g_exp_op = compute_select_geometry(e_rtl, 180.0f, 36.0f);
  assert(g_exp_op.has_value() && std::fabs(g_exp_op->box.disabled_layer_alpha - 1.0f) < 1e-6f);

  // Tight and degenerate bounds never produce NaN/negative slots or inverted text spans.
  assert(!compute_select_geometry(e, 0.0f, 36.0f).has_value());
  assert(!compute_select_geometry(e, -1.0f, 36.0f).has_value());
  assert(!compute_select_geometry(e, std::nanf(""), 36.0f).has_value());
  const auto g_tight = compute_select_geometry(e, 12.0f, 6.0f);
  assert(g_tight.has_value() && !g_tight->draw_chevron && g_tight->box.text_right >= g_tight->box.text_left &&
         g_tight->box.radius <= 3.0f);

  e_rtl.defer_to_children = true;
  assert(!compute_select_geometry(e_rtl, 180.0f, 36.0f).has_value());

  // Synthetic scene decoding + `SelectPaintState` resource binding.
  const std::string slab = "Pick oneCountry";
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

  SyntheticTable sel_tbl, visual_tbl, typo_tbl, inter_tbl;
  sel_tbl.init(NV_TABLE_SELECT_DESC, 0u);
  visual_tbl.init(NV_TABLE_VISUAL_DESC, 1u);
  typo_tbl.init(NV_TABLE_TYPOGRAPHY_DESC, 2u);
  inter_tbl.init(NV_TABLE_INTERACTION_DESC, 3u);

  {
    uint32_t* ir = inter_tbl.add_row(NV_TABLE_INTERACTION_DESC, 2u, rows.data());
    write_field_bits(ir, NV_TABLE_INTERACTION_DISABLED, 1u);
  }
  const auto custom_tint = nv::host::rgba_color(37u, 99u, 235u, 255u);
  {
    uint32_t* r = sel_tbl.add_row(NV_TABLE_SELECT_DESC, 3u, rows.data());
    write_field_bits(r, NV_TABLE_SELECT_OPTIONS, 10u);
    write_field_bits(r, NV_TABLE_SELECT_SELECTED_INDEX, 1u);
    write_field_str(r, NV_TABLE_SELECT_PLACEHOLDER, 0u, 8u);  // "Pick one"
    write_field_str(r, NV_TABLE_SELECT_LABEL, 8u, 7u);        // "Country"
    write_field_bits(r, NV_TABLE_SELECT_TINT, custom_tint.packed);
  }
  {
    uint32_t* r = sel_tbl.add_row(NV_TABLE_SELECT_DESC, 4u, rows.data());
    write_field_bits(r, NV_TABLE_SELECT_OPTIONS, 10u);
  }
  {
    uint32_t* r = sel_tbl.add_row(NV_TABLE_SELECT_DESC, 6u, rows.data());
    write_field_bits(r, NV_TABLE_SELECT_OPTIONS, 10u);
    write_field_bits(r, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(-1));
    write_field_str(r, NV_TABLE_SELECT_PLACEHOLDER, 0u, 8u);  // "Pick one"
    // Explicit `Visual::border_radius(0.0)` with all other `Visual` fields at defaults.
    (void)visual_tbl.add_row(NV_TABLE_VISUAL_DESC, 6u, rows.data());
  }

  const NvTableView views[4] = {sel_tbl.view(), visual_tbl.view(), typo_tbl.view(), inter_tbl.view()};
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
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_SELECT_KEY});
  assert(tbl.has_value());

  const std::array<SelectOptionView, 2> opt_views{{{"us", "United States", false}, {"de", "Germany", true}}};
  std::unordered_map<uint32_t, std::vector<uint8_t>> res_map;
  res_map[10u] = encode_select_options_bytes(opt_views);
  const nv::host::ResourceLookup res_lookup{
      [](void* ctx, uint32_t id, nv::host::Key64 kind) noexcept -> std::span<const uint8_t> {
        if (kind != kSelectOptionsKind) return {};
        const auto* m = static_cast<const std::unordered_map<uint32_t, std::vector<uint8_t>>*>(ctx);
        const auto it = m->find(id);
        return it == m->end() ? std::span<const uint8_t>{} : std::span<const uint8_t>(it->second);
      },
      &res_map,
  };

  nv::host::ResourceUsers users;
  nv::host::ResourceBinder binder(users, 0u);
  SelectOptionsCache cache;
  const uint32_t dirty[] = {3u, 4u, 6u};
  cache.prepare_batch(*reader, *tbl, dirty, {}, {}, binder, res_lookup, true);

  SelectResolvedState s3;
  assert(resolve_select_state(*reader, tables, *tbl, 3u, cache.find(3u), s3));
  assert(s3.core_disabled && s3.effective_disabled());
  assert(s3.options.size() == 2u && s3.is_option_disabled(1u) && !s3.is_option_disabled(0u));
  assert(s3.display_text().first == "Germany" && !s3.display_text().second);
  assert(s3.label == "Country" && s3.tint.has_value() && s3.tint->packed == custom_tint.packed);
  assert(select_subtag(*reader, 3u) == 0u);

  SelectResolvedState s4;
  assert(resolve_select_state(*reader, tables, *tbl, 4u, cache.find(4u), s4));
  assert(s4.defer_to_children() && select_subtag(*reader, 4u) == 1u);

  SelectResolvedState s6;
  assert(resolve_select_state(*reader, tables, *tbl, 6u, cache.find(6u), s6));
  assert(!s6.defer_to_children() && s6.rtl && select_subtag(*reader, 6u) == 0u);
  assert(s6.display_text().first == "Pick one" && s6.display_text().second);
  assert(s6.style.visual_border_radius.has_value() && *s6.style.visual_border_radius == 0.0f);
  const auto g6 = compute_select_geometry(s6.to_paint_entry(), 180.0f, 36.0f);
  assert(g6.has_value() && g6->box.radius == 0.0f);
  assert(!s3.style.visual_border_radius.has_value());

  SelectPaintState paint_state;
  size_t invalidations = 0u;
  nv::host::PaintInvalidator inv{[](void* u, uint32_t) noexcept { ++(*static_cast<size_t*>(u)); }, &invalidations};
  paint_state.prepare_batch(*reader, tables, *tbl, dirty, {}, {}, binder, res_lookup, inv, true);
  assert(paint_state.size() == 3u && invalidations == 3u);
  assert(paint_state.find(3u) != nullptr && paint_state.find(3u)->display_text == "Germany");
  assert(paint_state.find(6u) != nullptr && paint_state.find(6u)->display_text == "Pick one" &&
         paint_state.find(6u)->is_placeholder);

  // In-place resource mutation routed through `resource_dirty_owners` invalidates painted text.
  const std::array<SelectOptionView, 2> updated_opts{{{"us", "USA", false}, {"de", "Deutschland", false}}};
  res_map[10u] = encode_select_options_bytes(updated_opts);
  const uint32_t res_dirty[] = {3u};
  paint_state.prepare_batch(*reader, tables, *tbl, {}, {}, res_dirty, binder, res_lookup, inv, false);
  assert(paint_state.find(3u)->display_text == "Deutschland" && invalidations == 4u);
}

}  // namespace

int main() {
  test_policy_codec_and_options_validation();
  test_geometry_and_scene_resolution();
  std::puts("nv_select_cxx_test: ok");
  return 0;
}
