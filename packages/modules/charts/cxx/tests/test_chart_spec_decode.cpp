// `nve.chart` C++20 unit test: verifies zero-copy decoding of real Rust-format `ChartSpec`
// buffers across Bar, StackedBar, Line, Area, Sparkline, Treemap, Heatmap, `ChartPalette`,
// `ChartTable` scene binding, zero-copy `std::string_view` provenance, and malformed input
// rejection.
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string_view>
#include <vector>

#include <nve/charts/chart_model.hpp>

namespace {

int g_failures = 0;
#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                               \
    }                                                                             \
  } while (0)

using namespace nve::charts;

void push_u32(std::vector<uint32_t>& out, uint32_t v) { out.push_back(v); }

void push_f32(std::vector<uint32_t>& out, float v) {
  uint32_t bits = 0u;
  std::memcpy(&bits, &v, 4u);
  out.push_back(bits);
}

void push_str(std::vector<uint32_t>& out, std::string_view s) {
  out.push_back(static_cast<uint32_t>(s.size()));
  const size_t padded = (s.size() + 3u) & ~size_t{3u};
  for (size_t i = 0u; i < padded; i += 4u) {
    uint32_t w = 0u;
    for (size_t b = 0u; b < 4u; ++b) {
      if (i + b < s.size()) w |= static_cast<uint32_t>(static_cast<uint8_t>(s[i + b])) << (8u * b);
    }
    out.push_back(w);
  }
}

std::vector<uint8_t> words_to_bytes(const std::vector<uint32_t>& words) {
  std::vector<uint8_t> bytes;
  bytes.reserve(words.size() * 4u);
  for (uint32_t w : words) {
    for (unsigned i = 0u; i < 4u; ++i) bytes.push_back(static_cast<uint8_t>(w >> (8u * i)));
  }
  return bytes;
}

std::vector<uint8_t> build_spec_bytes(
    uint32_t kind, uint32_t flags, uint32_t y_scale, uint32_t y_fmt, uint32_t weighting,
    float y_min, float y_max, uint32_t op_count, const std::vector<uint32_t>& ops) {
  std::vector<uint32_t> body;
  body.reserve(7u + ops.size());
  push_u32(body, kind);
  push_u32(body, flags);
  push_u32(body, y_scale);
  push_u32(body, y_fmt);
  push_u32(body, weighting);
  push_f32(body, y_min);
  push_f32(body, y_max);
  body.insert(body.end(), ops.begin(), ops.end());

  nve::host::Xxh64Hasher hasher(0u);
  for (uint32_t w : body) hasher.update_u32(w);
  const uint64_t digest = hasher.digest();

  std::vector<uint32_t> words;
  words.reserve(3u + body.size());
  push_u32(words, op_count);
  push_u32(words, static_cast<uint32_t>(digest));
  push_u32(words, static_cast<uint32_t>(digest >> 32u));
  words.insert(words.end(), body.begin(), body.end());
  return words_to_bytes(words);
}

bool points_into(std::string_view sv, std::span<const uint8_t> buf) {
  if (sv.empty()) return true;
  const auto* base = reinterpret_cast<const char*>(buf.data());
  const auto* end = base + buf.size();
  return sv.data() >= base && (sv.data() + sv.size()) <= end;
}

void test_line_and_bar_zero_copy_decode() {
  std::vector<uint32_t> ops;
  uint32_t count = 0u;
  const auto add_axis = [&](uint32_t axis, uint32_t idx, std::string_view text) {
    push_u32(ops, static_cast<uint32_t>(spec_codec::Opcode::AxisLabel));
    push_u32(ops, axis);
    push_u32(ops, idx);
    push_str(ops, text);
    ++count;
  };
  add_axis(kAxisXTitle, 0u, "Month");
  add_axis(kAxisYTitle, 0u, "Score");
  add_axis(kAxisX, 0u, "Jan");
  add_axis(kAxisX, 1u, "Feb");
  add_axis(kAxisX, 2u, "Mar");

  push_u32(ops, static_cast<uint32_t>(spec_codec::Opcode::SeriesMeta));
  push_u32(ops, 0u);
  push_u32(ops, 0u);
  push_u32(ops, kSeriesFlagAreaFill);
  push_str(ops, "L2+");
  ++count;

  for (uint32_t i = 0u; i < 3u; ++i) {
    push_u32(ops, static_cast<uint32_t>(spec_codec::Opcode::DataPoint));
    push_u32(ops, 0u);
    push_f32(ops, static_cast<float>(i));
    push_f32(ops, 25.0f * static_cast<float>(i + 1u));
    push_str(ops, i == 2u ? "Peak" : "");
    ++count;
  }

  push_u32(ops, static_cast<uint32_t>(spec_codec::Opcode::ReferenceLine));
  push_u32(ops, kAxisY);
  push_f32(ops, 80.0f);
  push_u32(ops, static_cast<uint32_t>(ColorSlot::Threshold));
  push_u32(ops, kRefLineFlagDashed);
  push_str(ops, "Target 80%");
  ++count;

  const uint32_t flags = kChartFlagShowGrid | kChartFlagShowAxes | kChartFlagShowLegend | kChartFlagHasYMin | kChartFlagHasYMax;
  const std::vector<uint8_t> bytes = build_spec_bytes(
      static_cast<uint32_t>(ChartKind::Line), flags, static_cast<uint32_t>(AxisScale::Linear),
      static_cast<uint32_t>(AxisFormat::Percent), static_cast<uint32_t>(TreemapWeighting::Sqrt),
      0.0f, 100.0f, count, ops);

  const std::optional<ChartSpecModelView> view = decode_spec_view(bytes);
  CHECK(view.has_value());
  if (!view) return;
  CHECK(view->kind == ChartKind::Line);
  CHECK(view->show_legend && view->show_grid && view->show_axes && !view->horizontal);
  CHECK(view->y_format == AxisFormat::Percent);
  CHECK(view->y_min == 0.0f && view->y_max == 100.0f);
  CHECK(view->x_title == "Month" && points_into(view->x_title, bytes));
  CHECK(view->y_title == "Score" && points_into(view->y_title, bytes));
  CHECK(view->x_labels.size() == 3u && view->x_labels[1] == "Feb" && points_into(view->x_labels[1], bytes));
  CHECK(view->series.size() == 1u && view->series[0].name == "L2+" && points_into(view->series[0].name, bytes));
  CHECK(view->series[0].area_fill && !view->series[0].dashed);
  CHECK(view->series[0].points.size() == 3u && view->series[0].points[2].label == "Peak");
  CHECK(points_into(view->series[0].points[2].label, bytes));
  CHECK(view->reference_lines.size() == 1u && view->reference_lines[0].label == "Target 80%");
  CHECK(points_into(view->reference_lines[0].label, bytes));

  // Verify Bar, StackedBar, Area, Sparkline headers decode cleanly too.
  for (ChartKind k : {ChartKind::Bar, ChartKind::StackedBar, ChartKind::Area, ChartKind::Sparkline}) {
    const std::vector<uint8_t> b = build_spec_bytes(
        static_cast<uint32_t>(k), kChartFlagShowAxes, 0u, 0u, 1u, 0.0f, 0.0f, count, ops);
    const std::optional<ChartSpecModelView> m = decode_spec_view(b);
    CHECK(m.has_value() && m->kind == k);
  }
}

void test_treemap_and_heatmap_decode() {
  // Treemap
  std::vector<uint32_t> tm_ops;
  push_u32(tm_ops, static_cast<uint32_t>(spec_codec::Opcode::TreemapGroup));
  push_u32(tm_ops, 0u);
  push_u32(tm_ops, 0u);
  push_u32(tm_ops, 0u);
  push_str(tm_ops, "Core");

  push_u32(tm_ops, static_cast<uint32_t>(spec_codec::Opcode::TreemapTile));
  push_u32(tm_ops, 0u);
  push_f32(tm_ops, 64.0f);
  push_u32(tm_ops, 2u);
  push_u32(tm_ops, kTileFlagHatched);
  push_str(tm_ops, "legacy");
  push_str(tm_ops, "L1");

  const std::vector<uint8_t> tm_bytes = build_spec_bytes(
      static_cast<uint32_t>(ChartKind::Treemap), 0u, 0u, 0u,
      static_cast<uint32_t>(TreemapWeighting::Sqrt), 0.0f, 0.0f, 2u, tm_ops);
  const std::optional<ChartSpecModelView> tm = decode_spec_view(tm_bytes);
  CHECK(tm.has_value());
  if (tm) {
    CHECK(tm->kind == ChartKind::Treemap);
    CHECK(tm->treemap_groups.size() == 1u && tm->treemap_groups[0].label == "Core");
    CHECK(points_into(tm->treemap_groups[0].label, tm_bytes));
    CHECK(tm->treemap_groups[0].items.size() == 1u);
    CHECK(tm->treemap_groups[0].items[0].label == "legacy");
    CHECK(tm->treemap_groups[0].items[0].detail == "L1");
    CHECK(tm->treemap_groups[0].items[0].hatched);
    CHECK(points_into(tm->treemap_groups[0].items[0].detail, tm_bytes));
  }

  // Heatmap
  std::vector<uint32_t> hm_ops;
  push_u32(hm_ops, static_cast<uint32_t>(spec_codec::Opcode::HeatmapCell));
  push_u32(hm_ops, 1u);
  push_u32(hm_ops, 2u);
  push_f32(hm_ops, 3.0f);
  push_u32(hm_ops, 1u);
  push_u32(hm_ops, 0u);
  push_str(hm_ops, "L3");
  const std::vector<uint8_t> hm_bytes = build_spec_bytes(
      static_cast<uint32_t>(ChartKind::Heatmap), 0u, 0u, 0u, 1u, 0.0f, 0.0f, 1u, hm_ops);
  const std::optional<ChartSpecModelView> hm = decode_spec_view(hm_bytes);
  CHECK(hm.has_value());
  if (hm) {
    CHECK(hm->kind == ChartKind::Heatmap && hm->heatmap_cells.size() == 1u);
    CHECK(hm->heatmap_cells[0].row == 1u && hm->heatmap_cells[0].col == 2u);
    CHECK(hm->heatmap_cells[0].label == "L3" && points_into(hm->heatmap_cells[0].label, hm_bytes));
  }
}

void test_malformed_inputs_rejected() {
  std::vector<uint32_t> ops;
  push_u32(ops, static_cast<uint32_t>(spec_codec::Opcode::SeriesMeta));
  push_u32(ops, 0u);
  push_u32(ops, 0u);
  push_u32(ops, 0u);
  push_str(ops, "ok");
  const std::vector<uint8_t> valid = build_spec_bytes(0u, 0u, 0u, 0u, 1u, 0.0f, 0.0f, 1u, ops);
  CHECK(validate_spec(valid).has_value());

  // Empty & every truncation prefix
  CHECK(!validate_spec({}).has_value());
  for (size_t cut = 0u; cut < valid.size(); cut += 3u) {
    CHECK(!validate_spec(std::span<const uint8_t>(valid.data(), cut)).has_value());
  }
  // Trailing bytes
  std::vector<uint8_t> trailing = valid;
  trailing.insert(trailing.end(), {0u, 0u, 0u, 0u});
  CHECK(!validate_spec(trailing).has_value());
  // Spoofed content_hash
  std::vector<uint8_t> spoofed = valid;
  spoofed[4] ^= 0x01u;
  CHECK(!validate_spec(spoofed).has_value());
  // Invalid ChartKind / unknown header flags
  CHECK(!validate_spec(build_spec_bytes(99u, 0u, 0u, 0u, 1u, 0.0f, 0.0f, 0u, {})).has_value());
  CHECK(!validate_spec(build_spec_bytes(0u, 1u << 8u, 0u, 0u, 1u, 0.0f, 0.0f, 0u, {})).has_value());
  // NaN float
  CHECK(!validate_spec(build_spec_bytes(0u, 0u, 0u, 0u, 1u, std::numeric_limits<float>::quiet_NaN(), 0.0f, 0u, {})).has_value());
  // Negative treemap tile weight
  std::vector<uint32_t> neg_tile;
  push_u32(neg_tile, static_cast<uint32_t>(spec_codec::Opcode::TreemapTile));
  push_u32(neg_tile, 0u);
  push_f32(neg_tile, -2.0f);
  push_u32(neg_tile, 0u);
  push_u32(neg_tile, 0u);
  push_str(neg_tile, "bad");
  push_str(neg_tile, "");
  CHECK(!validate_spec(build_spec_bytes(5u, 0u, 0u, 0u, 1u, 0.0f, 0.0f, 1u, neg_tile)).has_value());
  // Unknown opcode
  CHECK(!validate_spec(build_spec_bytes(0u, 0u, 0u, 0u, 1u, 0.0f, 0.0f, 1u, {777u})).has_value());
}

void test_palette_and_chart_table_binding() {
  std::vector<uint32_t> pal_words = {
      kDefaultLightPalette.bg, kDefaultLightPalette.surface, kDefaultLightPalette.grid,
      kDefaultLightPalette.axis, kDefaultLightPalette.text, kDefaultLightPalette.text_muted,
      kDefaultLightPalette.focus, kDefaultLightPalette.threshold,
      kDefaultLightPalette.series[0], kDefaultLightPalette.series[1], kDefaultLightPalette.series[2],
      kDefaultLightPalette.series[3], kDefaultLightPalette.series[4], kDefaultLightPalette.series[5],
  };
  const std::vector<uint8_t> pal_bytes = words_to_bytes(pal_words);
  const std::optional<ChartPalette> decoded = decode_palette(pal_bytes);
  CHECK(decoded.has_value() && *decoded == kDefaultLightPalette);
  CHECK(decoded->color(ColorSlot::Threshold) == kDefaultLightPalette.threshold);
  CHECK(decoded->color(ColorSlot::Series0) == kDefaultLightPalette.series[0]);
  CHECK(!decode_palette(std::span<const uint8_t>(pal_bytes.data(), pal_bytes.size() - 4u)).has_value());

  // `nve.chart` sparse row binding in a minimal `NveSceneView`.
  std::array<NveNodeRow, 2> rows{};
  rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NveLayoutRect, 2> rects{};

  const std::string_view slab = "Frame BudgetLatency chart";
  std::array<uint32_t, 6> words{10u, 20u, 0u, 12u, 12u, 13u};
  std::array<uint32_t, 1> owners{nve::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NveTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NVE_TABLE_CHART_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NVE_TABLE_CHART_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NVE_TABLE_CHART_WORDS;
  tbl.row_count = 1u;
  tbl.rows = words.data();
  tbl.owners = owners.data();
  tbl.row_index_dir = dir.data();
  tbl.row_index_dir_len = 1u;
  tbl.row_index_pages = page.data();
  tbl.row_index_page_count = 1u;

  std::array<uint8_t, 2> box_kinds{NVE_BOX_KIND_BOX, NVE_BOX_KIND_BOX};
  std::array<uint8_t, 2> top_layer_states{NVE_TOP_LAYER_STATE_NONE, NVE_TOP_LAYER_STATE_NONE};
  std::array<uint8_t, 2> focusable{0u, 0u};
  std::array<uint8_t, 32> image_dest{};
  std::array<uint8_t, 8> value_gen{};
  std::array<uint8_t, 4> zero_scalar{};
  std::array<NveSceneFact, 7> facts{{
      {nve::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 2u, top_layer_states.data()},
      {nve::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
      {nve::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
      {nve::host::SCENE_FACT_BOX_KINDS_ID, 1u, 2u, box_kinds.data()},
      {nve::host::SCENE_FACT_FOCUSABLE_ID, 1u, 2u, focusable.data()},
      {nve::host::SCENE_FACT_IMAGE_DEST_RECT_ID, 16u, 2u, image_dest.data()},
      {nve::host::SCENE_FACT_VALUE_GENERATION_ID, 4u, 2u, value_gen.data()},
  }};

  NveSceneView view{};
  view.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  view.frame_id = 1u;
  view.scene_epoch = 1u;
  view.node_capacity = 2u;
  view.rows = rows.data();
  view.rects = rects.data();
  view.text_slab = reinterpret_cast<const uint8_t*>(slab.data());
  view.text_slab_len = static_cast<uint32_t>(slab.size());
  view.table_count = 1u;
  view.tables = &tbl;
  view.fact_count = static_cast<uint32_t>(facts.size());
  view.facts = facts.data();

  const std::optional<nve::host::SceneReader> scene = nve::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene) return;
  ChartTable table;
  table.bind(*scene);
  CHECK(table.has(1u) && !table.has(0u));
  const ChartRowData d1 = table.at(1u);
  CHECK(d1.spec == 10u && d1.palette == 20u);
  CHECK(d1.title == "Frame Budget" && d1.aria_label == "Latency chart");
}

}  // namespace

int main() {
  test_line_and_bar_zero_copy_decode();
  test_treemap_and_heatmap_decode();
  test_malformed_inputs_rejected();
  test_palette_and_chart_table_binding();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_chart_spec_decode: ok");
  return 0;
}
