// `nv.chart` C++20 unit test: verifies zero-copy decoding of real Rust-format `ChartSpec`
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

#include <nv/charts/model.hpp>

namespace {

int g_failures = 0;
#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                               \
    }                                                                             \
  } while (0)

using namespace nv::charts;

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

  nv::host::Xxh64Hasher hasher(0u);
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

struct CountingVisitor {
  size_t calls = 0u;
  void on_header(const spec_codec::Header&) noexcept { ++calls; }
  void on_axis_label(const spec_codec::AxisLabelOp&) noexcept { ++calls; }
  void on_series_meta(const spec_codec::SeriesMetaOp&) noexcept { ++calls; }
  void on_data_point(const spec_codec::DataPointOp&) noexcept { ++calls; }
  void on_reference_line(const spec_codec::ReferenceLineOp&) noexcept { ++calls; }
  void on_treemap_group(const spec_codec::TreemapGroupOp&) noexcept { ++calls; }
  void on_treemap_tile(const spec_codec::TreemapTileOp&) noexcept { ++calls; }
  void on_heatmap_cell(const spec_codec::HeatmapCellOp&) noexcept { ++calls; }
};

void test_rust_parity_vector() {
  // Exact canonical words emitted by Rust `ChartSpec::write_words` + `ChartPalette::write_words`
  // (`packages/modules/charts/src/tests.rs::parity_vector_rust_emitted_bytes_and_hash_are_pinned`).
  constexpr uint64_t kExpectedHash = UINT64_C(0xfbfaaff05e19f1f4);
  const std::vector<uint32_t> kRustSpecWords = {
      0x0000000cu, 0x5e19f1f4u, 0xfbfaaff0u, 0x00000002u, 0x0000003eu, 0x00000000u, 0x00000002u,
      0x00000001u, 0x00000000u, 0x42c80000u, 0x00000001u, 0x00000002u, 0x00000000u, 0x00000003u,
      0x006e6f4du, 0x00000001u, 0x00000003u, 0x00000000u, 0x00000003u, 0x00746350u, 0x00000001u,
      0x00000000u, 0x00000000u, 0x00000002u, 0x00003151u, 0x00000001u, 0x00000000u, 0x00000001u,
      0x00000002u, 0x00003251u, 0x00000001u, 0x00000001u, 0x00000000u, 0x00000002u, 0x00003052u,
      0x00000002u, 0x00000000u, 0x00000000u, 0x00000003u, 0x00000003u, 0x002b324cu, 0x00000003u,
      0x00000000u, 0x00000000u, 0x41cc0000u, 0x00000001u, 0x00000041u, 0x00000003u, 0x00000000u,
      0x3f800000u, 0x42a40000u, 0x00000004u, 0x6b616550u, 0x00000004u, 0x00000001u, 0x42a00000u,
      0x0000000du, 0x00000001u, 0x00000003u, 0x004f4c53u, 0x00000005u, 0x00000000u, 0x00000001u,
      0x00000000u, 0x00000004u, 0x65726f43u, 0x00000006u, 0x00000000u, 0x42440000u, 0x00000002u,
      0x00000001u, 0x00000006u, 0x72616863u, 0x00007374u, 0x00000002u, 0x0000324cu, 0x00000007u,
      0x00000000u, 0x00000001u, 0x40400000u, 0x00000003u, 0x00000000u, 0x00000002u, 0x00004b4fu,
  };
  const std::vector<uint32_t> kRustPalWords = {
      0xffffffffu, 0xfff5f4f4u, 0x1e1b1818u, 0xff7a7171u, 0xff1b1818u, 0xff5b5252u, 0xffc78402u,
      0xff0953b4u, 0xffc78402u, 0xff699605u, 0xff0953b4u, 0xffed3a7cu, 0xff481de1u, 0xff695547u,
  };

  const std::vector<uint8_t> spec_bytes = words_to_bytes(kRustSpecWords);
  const std::optional<ChartSpecModelView> m = decode_spec_view(spec_bytes);
  CHECK(m.has_value());
  if (!m) return;
  CHECK(m->content_hash == kExpectedHash);
  CHECK(m->kind == ChartKind::Line);
  CHECK(!m->horizontal && m->show_grid && m->show_axes && m->show_legend);
  CHECK(m->y_scale == AxisScale::Linear && m->y_format == AxisFormat::Percent);
  CHECK(m->weighting == TreemapWeighting::Sqrt);
  CHECK(m->y_min == 0.0f && m->y_max == 100.0f);
  CHECK(m->x_title == "Mon" && points_into(m->x_title, spec_bytes));
  CHECK(m->y_title == "Pct" && points_into(m->y_title, spec_bytes));
  CHECK(m->x_labels.size() == 2u && m->x_labels[0] == "Q1" && m->x_labels[1] == "Q2");
  CHECK(m->y_labels.size() == 1u && m->y_labels[0] == "R0");
  CHECK(m->series.size() == 1u && m->series[0].name == "L2+");
  CHECK(m->series[0].color_slot == ColorSlot::Series0 && m->series[0].area_fill && m->series[0].dashed);
  CHECK(m->series[0].points.size() == 2u);
  CHECK(m->series[0].points[0].x == 0.0f && m->series[0].points[0].y == 25.5f && m->series[0].points[0].label == "A");
  CHECK(m->series[0].points[1].x == 1.0f && m->series[0].points[1].y == 82.0f && m->series[0].points[1].label == "Peak");
  CHECK(m->reference_lines.size() == 1u && m->reference_lines[0].axis == kAxisY);
  CHECK(m->reference_lines[0].value == 80.0f && m->reference_lines[0].color_slot == ColorSlot::Threshold);
  CHECK(m->reference_lines[0].dashed && m->reference_lines[0].label == "SLO");
  CHECK(m->treemap_groups.size() == 1u && m->treemap_groups[0].label == "Core");
  CHECK(m->treemap_groups[0].color_slot == ColorSlot::Series1 && m->treemap_groups[0].items.size() == 1u);
  CHECK(m->treemap_groups[0].items[0].label == "charts" && m->treemap_groups[0].items[0].detail == "L2");
  CHECK(m->treemap_groups[0].items[0].weight == 49.0f && m->treemap_groups[0].items[0].color_slot == ColorSlot::Series2);
  CHECK(m->treemap_groups[0].items[0].hatched);
  CHECK(m->heatmap_cells.size() == 1u && m->heatmap_cells[0].row == 0u && m->heatmap_cells[0].col == 1u);
  CHECK(m->heatmap_cells[0].value == 3.0f && m->heatmap_cells[0].color_slot == ColorSlot::Series3);
  CHECK(m->heatmap_cells[0].label == "OK" && points_into(m->heatmap_cells[0].label, spec_bytes));

  const std::vector<uint8_t> pal_bytes = words_to_bytes(kRustPalWords);
  const std::optional<ChartPalette> pal = decode_palette(pal_bytes);
  CHECK(pal.has_value() && *pal == kDefaultLightPalette);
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

  // Empty & EVERY byte truncation prefix (aligned and unaligned)
  CHECK(!validate_spec({}).has_value());
  for (size_t cut = 0u; cut < valid.size(); ++cut) {
    CHECK(!validate_spec(std::span<const uint8_t>(valid.data(), cut)).has_value());
  }
  // Trailing bytes (1, 2, 3, and 4 bytes)
  for (size_t extra = 1u; extra <= 4u; ++extra) {
    std::vector<uint8_t> trailing = valid;
    trailing.insert(trailing.end(), extra, 0u);
    CHECK(!validate_spec(trailing).has_value());
  }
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

  // Invalid UTF-8 in StrSlice (0xFF 0xFE, signed with valid hash)
  {
    const std::vector<uint32_t> bad_utf8 = {
        static_cast<uint32_t>(spec_codec::Opcode::SeriesMeta), 0u, 0u, 0u, 2u, 0x0000FEFFu,
    };
    CHECK(!validate_spec(build_spec_bytes(0u, 0u, 0u, 0u, 1u, 0.0f, 0.0f, 1u, bad_utf8)).has_value());
  }
  // Non-zero StrSlice padding byte (len=2 "ok" with non-zero 3rd byte, signed with valid hash)
  {
    const std::vector<uint32_t> bad_pad = {
        static_cast<uint32_t>(spec_codec::Opcode::SeriesMeta), 0u, 0u, 0u, 2u, 0x00016b6fu,
    };
    CHECK(!validate_spec(build_spec_bytes(0u, 0u, 0u, 0u, 1u, 0.0f, 0.0f, 1u, bad_pad)).has_value());
  }

  // All 17 op-level invalid-bounds/flags/slot cases (signed with valid XXH64 hash) matching Rust `flat.rs`:
  // both `decode_spec_view` and `stream_spec` must reject with zero visitor calls.
  uint32_t one_bits = 0u;
  const float one = 1.0f;
  std::memcpy(&one_bits, &one, 4u);
  const std::vector<std::vector<uint32_t>> bad_ops = {
      {1u, 4u, 0u, 0u},                                          // AxisLabel: axis > 3
      {1u, kAxisX, kMaxAxisLabels, 0u},                          // AxisLabel: idx >= 4096
      {2u, kMaxChartSeries, 0u, 0u, 0u},                         // SeriesMeta: series_idx >= 256
      {2u, 0u, kColorSlotCount, 0u, 0u},                         // SeriesMeta: color_slot >= 14
      {2u, 0u, 0u, 1u << 4u, 0u},                                // SeriesMeta: flags & ~0b11 != 0
      {3u, kMaxChartSeries, 0u, one_bits, 0u},                   // DataPoint: series_idx >= 256
      {4u, 2u, one_bits, 0u, 0u, 0u},                            // ReferenceLine: axis > 1
      {4u, kAxisY, one_bits, kColorSlotCount, 0u, 0u},           // ReferenceLine: color_slot >= 14
      {4u, kAxisY, one_bits, 0u, 1u << 3u, 0u},                  // ReferenceLine: flags & ~0b1 != 0
      {5u, kMaxTreemapGroups, 0u, 0u, 0u},                       // TreemapGroup: group_idx >= 256
      {5u, 0u, 0u, 1u, 0u},                                      // TreemapGroup: flags != 0
      {6u, kMaxTreemapGroups, one_bits, 0u, 0u, 0u, 0u},         // TreemapTile: group_idx >= 256
      {6u, 0u, one_bits, 0u, 1u << 2u, 0u, 0u},                  // TreemapTile: flags & ~0b1 != 0
      {7u, kMaxHeatmapDim, 0u, one_bits, 0u, 0u, 0u},            // HeatmapCell: row >= 1024
      {7u, 0u, 0xFFFFFFFFu, one_bits, 0u, 0u, 0u},               // HeatmapCell: col >= 1024 (u32::MAX)
      {7u, 0u, 0u, one_bits, 99u, 0u, 0u},                       // HeatmapCell: color_slot >= 14
      {7u, 0u, 0u, one_bits, 0u, 1u, 0u},                        // HeatmapCell: flags != 0
  };
  for (const auto& op : bad_ops) {
    const std::vector<uint8_t> b = build_spec_bytes(2u, 0u, 0u, 0u, 0u, 0.0f, 0.0f, 1u, op);
    CHECK(!validate_spec(b).has_value());
    CHECK(!decode_spec_view(b).has_value());
    CountingVisitor visitor{};
    CHECK(!stream_spec(b, visitor));
    CHECK(visitor.calls == 0u);
  }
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

  // `nv.chart` sparse row binding in a minimal `NvSceneView`.
  std::array<NvNodeRow, 2> rows{};
  rows[1].flags = NV_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NvLayoutRect, 2> rects{};

  const std::string_view slab = "Frame BudgetLatency chart";
  std::array<uint32_t, NV_TABLE_CHART_WORDS> words{};
  words[NV_TABLE_CHART_SPEC.word] = 10u;
  words[NV_TABLE_CHART_PALETTE.word] = 20u;
  words[NV_TABLE_CHART_TITLE.word] = 0u;
  words[NV_TABLE_CHART_TITLE.word + 1u] = 12u;
  words[NV_TABLE_CHART_ARIA_LABEL.word] = 12u;
  words[NV_TABLE_CHART_ARIA_LABEL.word + 1u] = 13u;
  std::array<uint32_t, 1> owners{nv::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NvTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NV_TABLE_CHART_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NV_TABLE_CHART_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NV_TABLE_CHART_WORDS;
  tbl.row_count = 1u;
  tbl.rows = words.data();
  tbl.owners = owners.data();
  tbl.row_index_dir = dir.data();
  tbl.row_index_dir_len = 1u;
  tbl.row_index_pages = page.data();
  tbl.row_index_page_count = 1u;

  std::array<uint8_t, 2> box_kinds{NV_BOX_KIND_BOX, NV_BOX_KIND_BOX};
  std::array<uint8_t, 2> top_layer_states{NV_TOP_LAYER_STATE_NONE, NV_TOP_LAYER_STATE_NONE};
  std::array<uint8_t, 2> focusable{0u, 0u};
  std::array<uint8_t, 2> layout_direction{NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_LTR};
  std::array<uint8_t, 4> zero_scalar{};
  std::array<NvSceneFact, 6> facts{{
      {nv::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 2u, top_layer_states.data()},
      {nv::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
      {nv::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
      {nv::host::SCENE_FACT_BOX_KINDS_ID, 1u, 2u, box_kinds.data()},
      {nv::host::SCENE_FACT_FOCUSABLE_ID, 1u, 2u, focusable.data()},
      {nv::host::SCENE_FACT_LAYOUT_DIRECTION_ID, 1u, 2u, layout_direction.data()},
  }};

  NvSceneView view{};
  view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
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

  const std::optional<nv::host::SceneReader> scene = nv::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene) return;
  ChartTable table;
  table.bind(*scene);
  CHECK(table.has(1u) && !table.has(0u));
  const auto set_opt_u16 = [&](NvFieldSpec f, std::optional<uint16_t> val) {
    uint32_t wb = 0u, vw = 0u;
    CHECK(nv_field_opt_encode(f, val.has_value() ? 1 : 0, val.value_or(0u), &wb, &vw) == 1);
    words[f.word] = wb << f.shift;
  };

  // Absent selection (default zeros).
  const ChartRowData d1 = table.at(1u);
  CHECK(d1.spec == 10u && d1.palette == 20u);
  CHECK(d1.title == "Frame Budget" && d1.aria_label == "Latency chart");
  CHECK(!d1.selected.has_value());

  // Present selection including boundary values (0, 0) and (3, UINT16_MAX).
  set_opt_u16(NV_TABLE_CHART_SELECTED_GROUP, 0u);
  set_opt_u16(NV_TABLE_CHART_SELECTED_ITEM, 0u);
  CHECK(table.at(1u).selected == std::optional<ChartSelection>(ChartSelection{0u, 0u}));

  set_opt_u16(NV_TABLE_CHART_SELECTED_GROUP, 3u);
  set_opt_u16(NV_TABLE_CHART_SELECTED_ITEM, UINT16_MAX);
  CHECK(table.at(1u).selected == std::optional<ChartSelection>(ChartSelection{3u, UINT16_MAX}));

  // Partial selection (only group set, or only item set) must decode to nullopt.
  set_opt_u16(NV_TABLE_CHART_SELECTED_GROUP, 2u);
  set_opt_u16(NV_TABLE_CHART_SELECTED_ITEM, std::nullopt);
  CHECK(!table.at(1u).selected.has_value());

  set_opt_u16(NV_TABLE_CHART_SELECTED_GROUP, std::nullopt);
  set_opt_u16(NV_TABLE_CHART_SELECTED_ITEM, 4u);
  CHECK(!table.at(1u).selected.has_value());

  // Cleared back to absent.
  set_opt_u16(NV_TABLE_CHART_SELECTED_GROUP, std::nullopt);
  set_opt_u16(NV_TABLE_CHART_SELECTED_ITEM, std::nullopt);
  CHECK(!table.at(1u).selected.has_value());
}

}  // namespace

int main() {
  test_rust_parity_vector();
  test_line_and_bar_zero_copy_decode();
  test_treemap_and_heatmap_decode();
  test_malformed_inputs_rejected();
  test_palette_and_chart_table_binding();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_chart_spec_decode: ok");
  return 0;
}
