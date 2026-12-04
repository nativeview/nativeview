// Unit tests for `nve_charts_cxx`: recording mock canvas across all 7 chart kinds, Log10/negative/
// non-finite/reversed/equal axis bounds, AxisFormat, TreemapWeighting, reference lines, heatmap
// labels, axis titles, `ChartLayoutCache`, and `ChartPaintState` decode-once caching.
#include <nve/charts/chart_layout.hpp>
#include <nve/charts/paint_state.hpp>
#include <nve/charts/spec_encoder.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <limits>
#include <string>
#include <vector>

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

struct RecordedRect {
  float x, y, w, h, r;
  uint32_t rgba;
  bool stroked;
};

struct RecordedLine {
  float x0, y0, x1, y1, lw;
  uint32_t rgba;
  bool dashed;
};

struct RecordedText {
  std::string text;
  float x, y, font_size;
  uint32_t rgba;
};

struct MockCanvas {
  std::vector<RecordedRect> rects;
  std::vector<RecordedLine> lines;
  std::vector<RecordedText> texts;
  std::vector<std::vector<Point2f>> polylines;
  std::vector<std::vector<Point2f>> polygons;
  size_t circles = 0u;

  void fill_rrect(float x, float y, float w, float h, float r, uint32_t rgba) {
    rects.push_back({x, y, w, h, r, rgba, false});
  }
  void stroke_rrect(float x, float y, float w, float h, float r, uint32_t rgba, float) {
    rects.push_back({x, y, w, h, r, rgba, true});
  }
  void draw_line(float x0, float y0, float x1, float y1, uint32_t rgba, float lw, bool dashed) {
    lines.push_back({x0, y0, x1, y1, lw, rgba, dashed});
  }
  void fill_circle(float, float, float, uint32_t) { ++circles; }
  void draw_polyline(std::span<const Point2f> pts, uint32_t, float, bool) {
    polylines.emplace_back(pts.begin(), pts.end());
  }
  void fill_polygon(std::span<const Point2f> pts, uint32_t) {
    polygons.emplace_back(pts.begin(), pts.end());
  }
  void draw_text(std::string_view text, float x, float y, float font_size, uint32_t rgba) {
    texts.push_back({std::string(text), x, y, font_size, rgba});
  }

  [[nodiscard]] bool has_text(std::string_view needle) const {
    return std::any_of(texts.begin(), texts.end(), [&](const RecordedText& t) { return t.text == needle; });
  }
};

void test_axis_formatting_and_bounds() {
  CHECK(format_axis_value(42.5, AxisFormat::Percent) == "42.5%");
  CHECK(format_axis_value(500.0, AxisFormat::DurationNs) == "500ns");
  CHECK(format_axis_value(2500.0, AxisFormat::DurationNs) == "2.5us");
  CHECK(format_axis_value(1500000.0, AxisFormat::DurationNs) == "1.5ms");
  CHECK(format_axis_value(2500000000.0, AxisFormat::DurationNs) == "2.5s");
  CHECK(format_axis_value(512.0, AxisFormat::Bytes) == "512B");
  CHECK(format_axis_value(2048.0, AxisFormat::Bytes) == "2KB");
  CHECK(format_axis_value(2.0 * 1048576.0, AxisFormat::Bytes) == "2MB");
  CHECK(format_axis_value(3.0 * 1073741824.0, AxisFormat::Bytes) == "3GB");
  CHECK(format_axis_value(25000.0, AxisFormat::Number) == "25k");
  CHECK(format_axis_value(2500000.0, AxisFormat::Auto) == "2.5M");
  CHECK(format_axis_value(std::numeric_limits<double>::quiet_NaN(), AxisFormat::Auto) == "0");

  // NaN / Inf y_min and y_max must fall back to data range instead of corrupting nice_min / nice_max.
  ChartSpecModelView nan_spec{};
  nan_spec.kind = ChartKind::Bar;
  nan_spec.y_min = std::numeric_limits<float>::quiet_NaN();
  nan_spec.y_max = std::numeric_limits<float>::infinity();
  nan_spec.series.push_back({"S", ColorSlot::Series0, false, false, {{0.0f, 10.0f, {}}, {1.0f, 40.0f, {}}}});
  const AxisLayout nan_ax = compute_value_axis(nan_spec);
  CHECK(std::isfinite(nan_ax.min) && std::isfinite(nan_ax.max) && nan_ax.min == 0.0f && nan_ax.max >= 40.0f);

  // Reversed bounds (y_min > y_max) swap cleanly.
  ChartSpecModelView rev_spec = nan_spec;
  rev_spec.y_min = 100.0f;
  rev_spec.y_max = 20.0f;
  const AxisLayout rev_ax = compute_value_axis(rev_spec);
  CHECK(rev_ax.min == 20.0f && rev_ax.max == 100.0f);

  // Equal bounds (0 == 0 and 50 == 50).
  ChartSpecModelView eq0{};
  eq0.kind = ChartKind::Bar;
  eq0.y_format = AxisFormat::Percent;
  eq0.series.push_back({"S", ColorSlot::Series0, false, false, {{0.0f, 0.0f, {}}}});
  const AxisLayout eq0_ax = compute_value_axis(eq0);
  CHECK(eq0_ax.min == 0.0f && eq0_ax.max == 100.0f);

  ChartSpecModelView eq50{};
  eq50.kind = ChartKind::Bar;
  eq50.y_min = 50.0f;
  eq50.y_max = 50.0f;
  const AxisLayout eq50_ax = compute_value_axis(eq50);
  CHECK(eq50_ax.max > eq50_ax.min);
}

void test_log10_negative_and_clamped_bars() {
  // Log10 Bar: y <= 0 must be skipped; positive bars stay strictly inside plot.
  ChartSpecEncoder log_bar(ChartKind::Bar, kChartFlagShowGrid | kChartFlagShowAxes);
  log_bar.y_scale(AxisScale::Log10)
      .y_format(AxisFormat::Number)
      .series_meta(0u, ColorSlot::Series0, "Pos")
      .data_point(0u, 0.0f, -10.0f)
      .data_point(0u, 1.0f, 0.0f)
      .data_point(0u, 2.0f, 10.0f)
      .data_point(0u, 3.0f, 1000.0f)
      .reference_line(kAxisY, -5.0f, ColorSlot::Threshold, kRefLineFlagDashed, "BadRef")
      .reference_line(kAxisY, 100.0f, ColorSlot::Threshold, kRefLineFlagDashed, "GoodRef");
  const auto bytes = log_bar.finish();
  const auto spec = decode_spec_view(bytes);
  CHECK(spec.has_value());
  if (!spec) return;

  const ChartFrame frame = compute_chart_frame(*spec, 300.0f, 200.0f);
  const AxisLayout ax = compute_value_axis(*spec);
  CHECK(ax.scale == AxisScale::Log10 && ax.min >= 1.0f && ax.max >= 1000.0f);
  const auto bars = compute_bar_rects(*spec, frame.plot, ax);
  CHECK(bars.size() == 2u);  // -10 and 0 skipped!
  for (const BarRect& b : bars) {
    CHECK(b.x >= frame.plot.x - 1e-3f && b.x + b.w <= frame.plot.right() + 1e-3f);
    CHECK(b.y >= frame.plot.y - 1e-3f && b.y + b.h <= frame.plot.bottom() + 1e-3f);
  }
  MockCanvas mc;
  CHECK(draw_chart(*spec, kDefaultDarkPalette, 300.0f, 200.0f, mc));
  size_t dashed_refs = 0u;
  for (const auto& l : mc.lines) {
    if (l.dashed) ++dashed_refs;
  }
  CHECK(dashed_refs == 1u);  // -5.0 ref line skipped on Log10; 100.0 drawn!

  // Linear y_min > 0 with negative yv < 0: out-of-domain bar must be skipped (never protrudes below plot).
  ChartSpecEncoder pos_min(ChartKind::Bar, kChartFlagShowAxes);
  pos_min.y_bounds(20.0f, 100.0f)
      .series_meta(0u, ColorSlot::Series0, "S")
      .data_point(0u, 0.0f, -15.0f)
      .data_point(0u, 1.0f, 10.0f)
      .data_point(0u, 2.0f, 60.0f);
  const auto pm_bytes = pos_min.finish();
  const auto pm_spec = decode_spec_view(pm_bytes);
  CHECK(pm_spec.has_value());
  const ChartFrame pm_frame = compute_chart_frame(*pm_spec, 240.0f, 160.0f);
  const AxisLayout pm_ax = compute_value_axis(*pm_spec);
  const auto pm_bars = compute_bar_rects(*pm_spec, pm_frame.plot, pm_ax);
  CHECK(pm_bars.size() == 1u);
  CHECK(pm_bars[0].y >= pm_frame.plot.y - 1e-3f && pm_bars[0].y + pm_bars[0].h <= pm_frame.plot.bottom() + 1e-3f);

  // Linear negative & positive bars spanning [-50, 50] stay strictly inside plot (both vertical and horizontal).
  for (uint32_t horiz : {0u, kChartFlagHorizontal}) {
    ChartSpecEncoder neg_bar(ChartKind::Bar, kChartFlagShowAxes | horiz);
    neg_bar.y_bounds(-50.0f, 50.0f)
        .series_meta(0u, ColorSlot::Series0, "Delta")
        .data_point(0u, 0.0f, -40.0f)
        .data_point(0u, 1.0f, 30.0f);
    const auto nb = neg_bar.finish();
    const auto ns = decode_spec_view(nb);
    CHECK(ns.has_value());
    const ChartFrame nf = compute_chart_frame(*ns, 260.0f, 160.0f);
    const auto nbars = compute_bar_rects(*ns, nf.plot, compute_value_axis(*ns));
    CHECK(nbars.size() == 2u);
    for (const BarRect& b : nbars) {
      CHECK(b.x >= nf.plot.x - 1e-3f && b.x + b.w <= nf.plot.right() + 1e-3f);
      CHECK(b.y >= nf.plot.y - 1e-3f && b.y + b.h <= nf.plot.bottom() + 1e-3f);
    }
  }
}

void test_all_seven_kinds_and_titles() {
  // 1. StackedBar + horizontal + titles + legend + reference line
  {
    ChartSpecEncoder enc(ChartKind::StackedBar,
                         kChartFlagHorizontal | kChartFlagShowAxes | kChartFlagShowGrid | kChartFlagShowLegend);
    enc.x_title("Throughput")
        .y_title("Worker")
        .axis_label(kAxisX, 0u, "W0")
        .axis_label(kAxisX, 1u, "W1")
        .series_meta(0u, ColorSlot::Series0, "CPU")
        .series_meta(1u, ColorSlot::Series1, "GPU")
        .data_point(0u, 0.0f, 30.0f)
        .data_point(1u, 0.0f, 50.0f)
        .data_point(0u, 1.0f, 40.0f)
        .data_point(1u, 1.0f, 20.0f)
        .reference_line(kAxisY, 75.0f, ColorSlot::Threshold, kRefLineFlagDashed);
    const auto b = enc.finish();
    const auto s = decode_spec_view(b);
    CHECK(s.has_value());
    MockCanvas mc;
    CHECK(draw_chart(*s, kDefaultDarkPalette, 320.0f, 200.0f, mc));
    CHECK(mc.has_text("Throughput") && mc.has_text("Worker") && mc.has_text("W0") && mc.has_text("CPU") &&
          mc.has_text("GPU"));
    CHECK(mc.rects.size() >= 7u);  // bg + 2 legend swatches + 4 stacked bars
  }

  // 2. Area + Log10 (non-positive points skipped) + Sparkline
  {
    ChartSpecEncoder enc(ChartKind::Area, kChartFlagShowAxes | kChartFlagShowGrid);
    enc.y_scale(AxisScale::Log10)
        .x_title("Time")
        .y_title("Latency")
        .series_meta(0u, ColorSlot::Series0, "P99", kSeriesFlagDashed)
        .data_point(0u, 0.0f, -1.0f)
        .data_point(0u, 1.0f, 10.0f)
        .data_point(0u, 2.0f, 100.0f);
    const auto b = enc.finish();
    const auto s = decode_spec_view(b);
    CHECK(s.has_value());
    MockCanvas mc;
    CHECK(draw_chart(*s, kDefaultDarkPalette, 300.0f, 180.0f, mc));
    CHECK(mc.polygons.size() == 1u && mc.polylines.size() == 1u && mc.polylines[0].size() == 2u);
    CHECK(mc.has_text("Time") && mc.has_text("Latency"));
  }
  {
    ChartSpecEncoder enc(ChartKind::Sparkline, 0u);
    enc.series_meta(0u, ColorSlot::Series0, "S")
        .data_point(0u, 0.0f, 5.0f)
        .data_point(0u, 1.0f, 15.0f)
        .data_point(0u, 2.0f, 10.0f);
    const auto b = enc.finish();
    const auto s = decode_spec_view(b);
    CHECK(s.has_value());
    MockCanvas mc;
    CHECK(draw_chart(*s, kDefaultDarkPalette, 120.0f, 40.0f, mc));
    CHECK(mc.polylines.size() == 1u && mc.polylines[0].size() == 3u && mc.texts.empty());
  }

  // 3. Treemap weighting modes (Raw, Sqrt, Equal) produce distinct layouts
  std::array<float, 3> first_tile_area{};
  const std::array<TreemapWeighting, 3> weightings{
      TreemapWeighting::Raw, TreemapWeighting::Sqrt, TreemapWeighting::Equal};
  for (size_t wi = 0u; wi < weightings.size(); ++wi) {
    ChartSpecEncoder enc(ChartKind::Treemap, 0u);
    enc.weighting(weightings[wi])
        .treemap_group(0u, ColorSlot::Series0, "All")
        .treemap_tile(0u, 100.0f, ColorSlot::Series0, "Big")
        .treemap_tile(0u, 1.0f, ColorSlot::Series1, "Small");
    const auto b = enc.finish();
    const auto s = decode_spec_view(b);
    CHECK(s.has_value());
    ChartLayoutCache cache;
    MockCanvas mc;
    CHECK(draw_chart(*s, kDefaultDarkPalette, 300.0f, 200.0f, mc, &cache, 1u));
    CHECK(cache.treemap_tiles.size() == 2u);
    first_tile_area[wi] = cache.treemap_tiles[0].rect.w * cache.treemap_tiles[0].rect.h;
  }
  CHECK(first_tile_area[0] > first_tile_area[1] && first_tile_area[1] > first_tile_area[2]);

  // 4. Heatmap renders x_labels, y_labels, x_title, y_title, and cell labels
  {
    ChartSpecEncoder enc(ChartKind::Heatmap, 0u);
    enc.x_title("Platform")
        .y_title("Module")
        .axis_label(kAxisX, 0u, "GTK")
        .axis_label(kAxisX, 1u, "Qt")
        .axis_label(kAxisY, 0u, "Charts")
        .heatmap_cell(0u, 0u, 1.0f, ColorSlot::Series0, "L2")
        .heatmap_cell(0u, 1u, 0.8f, ColorSlot::Series1, "L2");
    const auto b = enc.finish();
    const auto s = decode_spec_view(b);
    CHECK(s.has_value());
    MockCanvas mc;
    CHECK(draw_chart(*s, kDefaultDarkPalette, 300.0f, 180.0f, mc));
    CHECK(mc.has_text("Platform") && mc.has_text("Module") && mc.has_text("GTK") && mc.has_text("Qt") &&
          mc.has_text("Charts") && mc.has_text("L2"));
  }
}

void test_paint_state_decode_once_and_layout_cache() {
  ChartSpecEncoder bar(ChartKind::Bar, kChartFlagShowAxes);
  bar.y_bounds(0.0f, 100.0f).series_meta(0u, ColorSlot::Series0, "S").data_point(0u, 0.0f, 80.0f);
  std::vector<uint8_t> spec_bytes = bar.finish();
  ChartPalette pal = kDefaultDarkPalette;
  std::vector<uint8_t> pal_bytes = encode_palette(pal);

  std::array<NveNodeRow, 2> rows{};
  rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NveLayoutRect, 2> rects{};
  std::array<uint32_t, 6> words{10u, 20u, 0u, 0u, 0u, 0u};
  const uint32_t nid = nve::host::make_node_id(1u, 0u);
  std::array<uint32_t, 1> owners{nid};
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
  std::array<uint8_t, 2> top_layer{NVE_TOP_LAYER_STATE_NONE, NVE_TOP_LAYER_STATE_NONE};
  std::array<uint8_t, 2> focusable{0u, 0u};
  std::array<uint8_t, 32> image_dest{};
  std::array<uint8_t, 8> value_gen{};
  std::array<uint8_t, 4> zero_scalar{};
  std::array<NveSceneFact, 7> facts{{
      {nve::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 2u, top_layer.data()},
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
  view.table_count = 1u;
  view.tables = &tbl;
  view.fact_count = static_cast<uint32_t>(facts.size());
  view.facts = facts.data();

  const auto scene = nve::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  const auto reader = scene->table(0u);
  CHECK(reader.has_value());

  struct LookupCtx {
    std::vector<uint8_t>* spec;
    std::vector<uint8_t>* pal;
  } ctx{&spec_bytes, &pal_bytes};
  nve::host::ResourceLookup lookup{
      [](void* p, uint32_t id, nve::host::Key64 kind) noexcept -> std::span<const uint8_t> {
        auto* c = static_cast<LookupCtx*>(p);
        if (id == 10u && kind == kChartSpecKind) return *c->spec;
        if (id == 20u && kind == kChartPaletteKind) return *c->pal;
        return {};
      },
      &ctx};
  nve::host::ResourceUsers users;
  users.reserve_views(4u);
  nve::host::ResourceBinder binder(users, 0u);
  size_t inv_count = 0u;
  nve::host::PaintInvalidator inv{[](void* p, uint32_t) noexcept { ++(*static_cast<size_t*>(p)); }, &inv_count};

  ChartPaintState state;
  const uint32_t dirty[] = {nid};
  state.prepare_batch(*scene, *reader, dirty, {}, {}, binder, lookup, inv, false);
  CHECK(state.decode_count() == 1u && inv_count == 1u);

  const ChartPaintState::Entry* e = state.find(nid);
  CHECK(e != nullptr && e->decoded_spec.has_value() && e->spec_generation == 1u);
  MockCanvas mc1, mc2;
  CHECK(draw_chart(*e->decoded_spec, e->palette, 200.0f, 120.0f, mc1, &e->layout_cache, e->spec_generation));
  const BarRect* cached_bars_ptr = e->layout_cache.bars.data();
  CHECK(draw_chart(*e->decoded_spec, e->palette, 200.0f, 120.0f, mc2, &e->layout_cache, e->spec_generation));
  CHECK(e->layout_cache.bars.data() == cached_bars_ptr);  // warm cache hit, zero realloc
  CHECK(state.decode_count() == 1u);

  // Palette-only update must NOT re-decode spec_bytes.
  pal.series[0] = pack_rgba(10u, 240u, 60u);
  pal_bytes = encode_palette(pal);
  state.prepare_batch(*scene, *reader, {}, {}, dirty, binder, lookup, inv, false);
  CHECK(state.decode_count() == 1u && inv_count == 2u && e->spec_generation == 1u);

  // Title/aria-only table mutation (same spec/palette) must NOT re-decode or invalidate!
  words[2] = 0u;
  words[3] = 5u;
  state.prepare_batch(*scene, *reader, dirty, {}, {}, binder, lookup, inv, false);
  CHECK(state.decode_count() == 1u && inv_count == 2u);
}

}  // namespace

int main() {
  test_axis_formatting_and_bounds();
  test_log10_negative_and_clamped_bars();
  test_all_seven_kinds_and_titles();
  test_paint_state_decode_once_and_layout_cache();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_chart_layout: ok");
  return 0;
}
