// Unit tests for `nv_charts_cxx`: recording mock canvas across all 7 chart kinds, Log10/negative/
// non-finite/reversed/equal axis bounds, AxisFormat, TreemapWeighting, reference lines, heatmap
// labels, axis titles, `ChartLayoutCache`, and `ChartPaintState` decode-once caching.
#include <nv/charts/view_state.hpp>
#include <nv/charts/layout.hpp>
#include <nv/charts/paint_state.hpp>
#include <nv/charts/spec_encoder.hpp>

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

using namespace nv::charts;

struct RecordedRect {
  float x, y, w, h, r;
  uint32_t rgba;
  bool stroked;
  float line_width = 0.0f;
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
    rects.push_back({x, y, w, h, r, rgba, false, 0.0f});
  }
  void stroke_rrect(float x, float y, float w, float h, float r, uint32_t rgba, float lw) {
    rects.push_back({x, y, w, h, r, rgba, true, lw});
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
  nan_spec.series.push_back({"S", ColorSlot::Series0, false, false, false, false, 0u, {{0.0f, 10.0f, {}, std::nullopt}, {1.0f, 40.0f, {}, std::nullopt}}});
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
  eq0.series.push_back({"S", ColorSlot::Series0, false, false, false, false, 0u, {{0.0f, 0.0f, {}, std::nullopt}}});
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

  std::array<NvNodeRow, 2> rows{};
  rows[1].flags = NV_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NvLayoutRect, 2> rects{};
  std::array<uint32_t, NV_TABLE_CHART_WORDS> words{};
  words[NV_TABLE_CHART_SPEC.word] = 10u;
  words[NV_TABLE_CHART_PALETTE.word] = 20u;
  const uint32_t nid = nv::host::make_node_id(1u, 0u);
  std::array<uint32_t, 1> owners{nid};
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

  nv::host::SceneFactsTable facts;
  facts.box_kinds = {NV_BOX_KIND_BOX, NV_BOX_KIND_BOX};
  facts.top_layer_states = {NV_TOP_LAYER_STATE_NONE, NV_TOP_LAYER_STATE_NONE};
  facts.focusable = {0u, 0u};
  facts.layout_direction = {NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_LTR};

  NvSceneView view{};
  view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  view.frame_id = 1u;
  view.scene_epoch = 1u;
  view.node_capacity = 2u;
  view.rows = rows.data();
  view.rects = rects.data();
  view.table_count = 1u;
  view.tables = &tbl;
  facts.bind(view);

  const auto scene = nv::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  const auto reader = scene->table(0u);
  CHECK(reader.has_value());

  struct LookupCtx {
    std::vector<uint8_t>* spec;
    std::vector<uint8_t>* pal;
  } ctx{&spec_bytes, &pal_bytes};
  nv::host::ResourceLookup lookup{
      [](void* p, uint32_t id, nv::host::Key64 kind) noexcept -> std::span<const uint8_t> {
        auto* c = static_cast<LookupCtx*>(p);
        if (id == 10u && kind == kChartSpecKind) return *c->spec;
        if (id == 20u && kind == kChartPaletteKind) return *c->pal;
        return {};
      },
      &ctx};
  nv::host::ResourceUsers users;
  users.reserve_views(4u);
  nv::host::ResourceBinder binder(users, 0u);
  size_t inv_count = 0u;
  nv::host::PaintInvalidator inv{[](void* p, uint32_t) noexcept { ++(*static_cast<size_t*>(p)); }, &inv_count};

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

  // Title/aria-only table mutation (same spec/palette/selection) must NOT re-decode or invalidate!
  words[NV_TABLE_CHART_TITLE.word] = 0u;
  words[NV_TABLE_CHART_TITLE.word + 1u] = 5u;
  state.prepare_batch(*scene, *reader, dirty, {}, {}, binder, lookup, inv, false);
  CHECK(state.decode_count() == 1u && inv_count == 2u);

  // Selection-only update must invalidate paint WITHOUT re-decoding spec_bytes.
  const auto set_opt_u16 = [&](NvFieldSpec f, std::optional<uint16_t> val) {
    uint32_t wb = 0u, vw = 0u;
    CHECK(nv_field_opt_encode(f, val.has_value() ? 1 : 0, val.value_or(0u), &wb, &vw) == 1);
    words[f.word] = wb << f.shift;
  };
  CHECK(!e->selected.has_value());
  set_opt_u16(NV_TABLE_CHART_SELECTED_GROUP, uint16_t{0u});
  set_opt_u16(NV_TABLE_CHART_SELECTED_ITEM, uint16_t{1u});
  state.prepare_batch(*scene, *reader, dirty, {}, {}, binder, lookup, inv, false);
  CHECK(state.decode_count() == 1u && inv_count == 3u && e->spec_generation == 1u);
  CHECK(e->selected == std::optional<ChartSelection>(ChartSelection{0u, 1u}));

  // Repeating identical selection does not re-decode or spuriously invalidate.
  state.prepare_batch(*scene, *reader, dirty, {}, {}, binder, lookup, inv, false);
  CHECK(state.decode_count() == 1u && inv_count == 3u);

  // Partial selection clears `e->selected` and invalidates without re-decoding.
  set_opt_u16(NV_TABLE_CHART_SELECTED_ITEM, std::nullopt);
  state.prepare_batch(*scene, *reader, dirty, {}, {}, binder, lookup, inv, false);
  CHECK(state.decode_count() == 1u && inv_count == 4u && !e->selected.has_value());
}

void test_hit_test_and_selection_rendering() {
  // 1. Treemap hit-testing and selected tile focus stroke / fill alpha.
  {
    ChartSpecEncoder enc(ChartKind::Treemap, 0u);
    enc.weighting(TreemapWeighting::Sqrt)
        .treemap_group(0u, ColorSlot::Series0, "Core")
        .treemap_tile(0u, 80.0f, ColorSlot::Series0, "abi")
        .treemap_tile(0u, 40.0f, ColorSlot::Series1, "store")
        .treemap_group(1u, ColorSlot::Series2, "Modules")
        .treemap_tile(1u, 50.0f, ColorSlot::Series2, "charts");
    const auto bytes = enc.finish();
    const auto spec = decode_spec_view(bytes);
    CHECK(spec.has_value());
    if (!spec) return;

    ChartLayoutCache cache;
    MockCanvas mc_unselected;
    CHECK(draw_chart(*spec, kDefaultDarkPalette, 400.0f, 240.0f, mc_unselected, &cache, 1u));
    CHECK(cache.treemap_tiles.size() == 3u);

    // Every laid-out tile center hits its exact (group_idx, item_idx) with and without cache.
    for (const TreemapTileBox& t : cache.treemap_tiles) {
      const float cx = t.rect.x + t.rect.w * 0.5f;
      const float cy = t.rect.y + t.rect.h * 0.5f;
      const auto expected = std::optional<ChartSelection>(ChartSelection{t.group_idx, t.item_idx});
      CHECK(hit_test_chart(*spec, 400.0f, 240.0f, cx, cy, &cache, 1u) == expected);
      CHECK(hit_test_chart(*spec, 400.0f, 240.0f, cx, cy) == expected);
    }

    // NaN / Inf / out-of-bounds / degenerate size return nullopt.
    const float nan_v = std::numeric_limits<float>::quiet_NaN();
    const float inf_v = std::numeric_limits<float>::infinity();
    CHECK(!hit_test_chart(*spec, 400.0f, 240.0f, nan_v, 10.0f).has_value());
    CHECK(!hit_test_chart(*spec, 400.0f, 240.0f, 10.0f, inf_v).has_value());
    CHECK(!hit_test_chart(*spec, 400.0f, 240.0f, -5.0f, 50.0f).has_value());
    CHECK(!hit_test_chart(*spec, 400.0f, 240.0f, 500.0f, 50.0f).has_value());
    CHECK(!hit_test_chart(*spec, 0.0f, 240.0f, 10.0f, 10.0f).has_value());
    CHECK(!hit_test_chart(*spec, 400.0f, -1.0f, 10.0f, 10.0f).has_value());

    // Unselected draw has zero focus strokes (2.25f).
    const auto count_focus_strokes = [&](const MockCanvas& c) {
      return static_cast<size_t>(std::count_if(c.rects.begin(), c.rects.end(), [&](const RecordedRect& r) {
        return r.stroked && r.rgba == kDefaultDarkPalette.focus && std::abs(r.line_width - 2.25f) < 1e-4f;
      }));
    };
    CHECK(count_focus_strokes(mc_unselected) == 0u);

    // Selected tile (0, 1) paints 0.38f fill alpha + focus stroke width 2.25f.
    MockCanvas mc_selected;
    const ChartSelection sel{0u, 1u};
    CHECK(draw_chart(*spec, kDefaultDarkPalette, 400.0f, 240.0f, mc_selected, &cache, 1u, sel));
    CHECK(count_focus_strokes(mc_selected) == 1u);
    const uint32_t expected_fill = with_alpha_scale(kDefaultDarkPalette.color(ColorSlot::Series1), 0.38f);
    CHECK(std::any_of(mc_selected.rects.begin(), mc_selected.rects.end(), [&](const RecordedRect& r) {
      return !r.stroked && r.rgba == expected_fill;
    }));
  }

  // 2. Heatmap hit-testing and selected cell focus stroke / fill alpha.
  {
    ChartSpecEncoder enc(ChartKind::Heatmap, 0u);
    enc.axis_label(kAxisX, 0u, "C0")
        .axis_label(kAxisX, 1u, "C1")
        .axis_label(kAxisY, 0u, "R0")
        .axis_label(kAxisY, 1u, "R1")
        .heatmap_cell(0u, 0u, 1.0f, ColorSlot::Series0, "A")
        .heatmap_cell(0u, 1u, 2.0f, ColorSlot::Series1, "B")
        .heatmap_cell(1u, 1u, 3.0f, ColorSlot::Series2, "D");  // (1, 0) intentionally absent
    const auto bytes = enc.finish();
    const auto spec = decode_spec_view(bytes);
    CHECK(spec.has_value());
    if (!spec) return;

    const ChartFrame frame = compute_chart_frame(*spec, 320.0f, 200.0f);
    const float gap = 2.0f;
    const float cw = std::max(2.0f, (frame.plot.w - gap) / 2.0f);
    const float ch = std::max(2.0f, (frame.plot.h - gap) / 2.0f);
    const auto cell_center = [&](uint32_t row, uint32_t col) -> Point2f {
      return {frame.plot.x + static_cast<float>(col) * (cw + gap) + cw * 0.5f,
              frame.plot.y + static_cast<float>(row) * (ch + gap) + ch * 0.5f};
    };

    const Point2f c00 = cell_center(0u, 0u);
    const Point2f c01 = cell_center(0u, 1u);
    const Point2f c10 = cell_center(1u, 0u);
    const Point2f c11 = cell_center(1u, 1u);
    CHECK(hit_test_chart(*spec, 320.0f, 200.0f, c00.x, c00.y) ==
          std::optional<ChartSelection>(ChartSelection{0u, 0u}));
    CHECK(hit_test_chart(*spec, 320.0f, 200.0f, c01.x, c01.y) ==
          std::optional<ChartSelection>(ChartSelection{0u, 1u}));
    CHECK(!hit_test_chart(*spec, 320.0f, 200.0f, c10.x, c10.y).has_value());  // sparse empty cell
    CHECK(hit_test_chart(*spec, 320.0f, 200.0f, c11.x, c11.y) ==
          std::optional<ChartSelection>(ChartSelection{1u, 1u}));
    CHECK(!hit_test_chart(*spec, 320.0f, 200.0f, std::numeric_limits<float>::quiet_NaN(), c00.y).has_value());
    CHECK(!hit_test_chart(*spec, 320.0f, 200.0f, 1.0f, 1.0f).has_value());  // in margin, outside plot

    MockCanvas mc;
    CHECK(draw_chart(*spec, kDefaultDarkPalette, 320.0f, 200.0f, mc, nullptr, 0u, ChartSelection{1u, 1u}));
    const size_t focus_strokes = static_cast<size_t>(std::count_if(mc.rects.begin(), mc.rects.end(), [&](const RecordedRect& r) {
      return r.stroked && r.rgba == kDefaultDarkPalette.focus && std::abs(r.line_width - 2.25f) < 1e-4f;
    }));
    CHECK(focus_strokes == 1u);
    const uint32_t expected_fill = with_alpha_scale(kDefaultDarkPalette.color(ColorSlot::Series2), 0.42f);
    CHECK(std::any_of(mc.rects.begin(), mc.rects.end(), [&](const RecordedRect& r) {
      return !r.stroked && r.rgba == expected_fill;
    }));
  }

  // 3. Cartesian charts (Bar) resolve interior hits and return nullopt outside/empty.
  {
    ChartSpecEncoder bar(ChartKind::Bar, kChartFlagShowAxes);
    bar.series_meta(0u, ColorSlot::Series0, "S").data_point(0u, 0.0f, 42.0f);
    const auto bytes = bar.finish();
    const auto spec = decode_spec_view(bytes);
    CHECK(spec.has_value());
    const ChartSelection expected{0u, 0u};
    CHECK(hit_test_chart(*spec, 300.0f, 200.0f, 150.0f, 100.0f) == expected);
    CHECK(!hit_test_chart(*spec, 300.0f, 200.0f, -5.0f, -5.0f).has_value());
  }
}

void test_chart_view_state_standalone() {
  ChartViewState state;
  CHECK(!state.has_spec());
  CHECK(!state.hit_test(320.0f, 200.0f, 50.0f, 50.0f).has_value());

  ChartSpecEncoder hm(ChartKind::Heatmap, 0u);
  hm.axis_label(kAxisX, 0u, "C0")
      .axis_label(kAxisX, 1u, "C1")
      .axis_label(kAxisY, 0u, "R0")
      .axis_label(kAxisY, 1u, "R1")
      .heatmap_cell(0u, 0u, 1.0f, ColorSlot::Series0, "1")
      .heatmap_cell(0u, 1u, 5.0f, ColorSlot::Series1, "5");
  const auto bytes = hm.finish();
  CHECK(state.set_spec_bytes(bytes));
  CHECK(state.has_spec());
  const uint64_t gen1 = state.spec_generation();
  // Setting identical bytes is a no-op and preserves spec_generation.
  CHECK(state.set_spec_bytes(bytes));
  CHECK(state.spec_generation() == gen1);

  state.set_palette(kDefaultLightPalette);
  CHECK(state.palette().bg == kDefaultLightPalette.bg);
  state.set_selected(ChartSelection{0u, 1u});
  CHECK(state.selected() == std::optional<ChartSelection>(ChartSelection{0u, 1u}));

  const ChartFrame frame = compute_chart_frame(*state.spec(), 320.0f, 200.0f);
  const auto hit = state.hit_test(320.0f, 200.0f, frame.plot.x + 12.0f, frame.plot.y + 12.0f);
  CHECK(hit == std::optional<ChartSelection>(ChartSelection{0u, 0u}));

  // Malformed bytes clear spec cleanly.
  auto bad = bytes;
  bad[4] ^= 0xFFu;
  CHECK(!state.set_spec_bytes(bad));
  CHECK(!state.has_spec());
}

}  // namespace

int main() {
  test_axis_formatting_and_bounds();
  test_log10_negative_and_clamped_bars();
  test_all_seven_kinds_and_titles();
  test_paint_state_decode_once_and_layout_cache();
  test_hit_test_and_selection_rendering();
  test_chart_view_state_standalone();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_chart_layout: ok");
  return 0;
}
