// `nv.svg` C++ driver: replays the shared fixture onto a recording path backend and checks the
// exact native call stream (curves, fill rules, strokes, tint, unpainted/empty shapes), the
// `view_box_transform` parity with `nativeview_svg::view_box_transform`, and that every
// hostile payload is rejected before a single backend call.
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <vector>

#include <nv/svg/paint_state.hpp>
#include <nv/svg/svg.hpp>
#include <nv/svg/testing/native_fixture.hpp>

namespace {

int g_failures = 0;
#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                               \
    }                                                                             \
  } while (0)

using namespace nv::svg;

struct Recorder {
  std::string log;
  std::vector<ShapePaint> paints;
  Transform t;
  int resets = 0;

  void transform(const Transform& tr) { t = tr; }
  void move_to(float, float) { log += 'M'; }
  void line_to(float, float) { log += 'L'; }
  void quad_to(float, float, float, float) { log += 'Q'; }
  void cubic_to(float, float, float, float, float, float) { log += 'C'; }
  void close() { log += 'Z'; }
  void paint(const ShapePaint& p) {
    log += '|';
    paints.push_back(p);
  }
  void reset() {
    log += '_';
    ++resets;
  }
};

bool same(float a, float b) { return std::fabs(a - b) < 1e-5f; }

void test_fixture_call_stream() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  Recorder r;
  CHECK(draw_picture(bytes, 100.0f, 100.0f, std::nullopt, r));
  // Two rings, open stroke, quad cap, cubic cap, unpainted triangle, the empty path (emits
  // nothing), and the filled + stroked square.
  CHECK(r.log == "MLLLZMLLLZ|MLLLZMLLLZ|ML|MQZ|MCZ|MLLZ_MLLLZ|");
  CHECK(r.paints.size() == 6u && r.resets == 1);
  if (r.paints.size() != 6u) return;
  CHECK(r.paints[0].even_odd && !r.paints[1].even_odd);
  CHECK(r.paints[0].fill && r.paints[0].fill->r == 255u && !r.paints[0].stroke && !r.paints[0].fill_current_color);
  // Untinted `currentColor` is black at its opacity.
  CHECK(r.paints[1].fill_current_color && r.paints[1].fill->to_u32() == 0xFF000000u);
  CHECK(!r.paints[2].fill && r.paints[2].stroke_current_color && r.paints[2].stroke->to_u32() == 0x99000000u);
  CHECK(r.paints[2].stroke_width == 4.0f);
  CHECK(same(r.t.scale, 1.0f) && same(r.t.tx, 0.0f) && same(r.t.ty, 0.0f));

  // A tint reaches only `currentColor` paints, keeps their opacity, and never adds a paint.
  Recorder tinted;
  const uint32_t tint = fixture::tint();
  CHECK(tint == 0xCCC06020u);
  CHECK(draw_picture(bytes, 100.0f, 100.0f, tint, tinted));
  CHECK(tinted.paints.size() == 6u && !tinted.paints[2].fill && !tinted.paints[0].stroke);
  if (tinted.paints.size() != 6u) return;
  for (size_t i : {0u, 3u, 4u}) CHECK(tinted.paints[i].fill->to_u32() == r.paints[i].fill->to_u32());
  CHECK(tinted.paints[1].fill->to_u32() == tint);
  CHECK(tinted.paints[2].stroke->to_u32() == ((tint & 0x00FFFFFFu) | (122u << 24u)));  // (204 * 153 + 127) / 255
  CHECK(tinted.paints[5].fill->to_u32() == r.paints[5].fill->to_u32() && tinted.paints[5].stroke->to_u32() == tint);
}

/// `resolve_paint` is `nativeview_svg::Paint::resolve`, verified against the shared fixture vectors.
void test_resolve_paint_rounding() {
  const auto with_alpha = [](uint8_t a) { return SvgColor::from_u32(uint32_t{a} << 24u); };
  const auto vectors = fixture::expectations().rounding;
  CHECK(vectors.size() >= 9u);
  for (const fixture::RoundingVector& v : vectors) {
    const uint32_t tint = 0x00C06020u | (uint32_t{v.tint_a} << 24u);
    const SvgColor got = resolve_paint(with_alpha(v.alpha), true, tint);
    CHECK(got.to_u32() == ((tint & 0x00FFFFFFu) | (uint32_t{v.want} << 24u)));
    CHECK(resolve_paint(with_alpha(v.alpha), false, tint).a == v.alpha);
  }
  CHECK(resolve_paint(with_alpha(77u), true, std::nullopt).to_u32() == 77u << 24u);
}

/// Hand-built (validator-legal, never parser-produced) streams: segments without a figure get an
/// implicit `move_to` at the current point; a bare `Close` paints nothing.
void test_implicit_figures() {
  const auto u32 = [](std::vector<uint8_t>& b, uint32_t v) {
    for (unsigned i = 0u; i < 4u; ++i) b.push_back(static_cast<uint8_t>(v >> (8u * i)));
  };
  const auto f32 = [&](std::vector<uint8_t>& b, float v) {
    uint32_t bits = 0u;
    std::memcpy(&bits, &v, 4u);
    u32(b, bits);
  };
  std::vector<uint8_t> b;
  u32(b, 6u);  // ops
  u32(b, 0u);
  u32(b, 0u);
  for (const float v : {0.0f, 0.0f, 10.0f, 10.0f}) f32(b, v);
  u32(b, 2u), f32(b, 5.0f), f32(b, 5.0f);              // LineTo without MoveTo
  u32(b, 5u);                                          // Close
  u32(b, 2u), f32(b, 9.0f), f32(b, 1.0f);              // LineTo after Close: restarts at (0, 0)
  u32(b, 6u), u32(b, 1u), u32(b, 0xFF0000FFu), u32(b, 0u), f32(b, 0.0f);
  u32(b, 5u);                                          // bare Close
  u32(b, 6u), u32(b, 1u), u32(b, 0xFF0000FFu), u32(b, 0u), f32(b, 0.0f);
  struct Points : Recorder {
    std::vector<std::pair<float, float>> moves;
    void move_to(float x, float y) {
      log += 'M';
      moves.emplace_back(x, y);
    }
  } r;
  CHECK(draw_picture(b, 10.0f, 10.0f, std::nullopt, r));
  CHECK(r.log == "MLZML|");
  CHECK(r.moves.size() == 2u && r.moves[0] == std::pair(0.0f, 0.0f) && r.moves[1] == std::pair(0.0f, 0.0f));
}

void test_view_box_transform_parity() {
  picture::Header h{};
  h.view_box_x = 10.0f;
  h.view_box_y = -4.0f;
  h.view_box_width = 20.0f;
  h.view_box_height = 10.0f;
  // Values from `nativeview_svg::view_box_transform((10, -4, 20, 10), 0, 0, w, h)`.
  const std::optional<Transform> wide = view_box_transform(h, 100.0f, 30.0f);
  CHECK(wide && same(wide->scale, 3.0f) && same(wide->tx, -10.0f) && same(wide->ty, 12.0f));
  const std::optional<Transform> tall = view_box_transform(h, 40.0f, 400.0f);
  CHECK(tall && same(tall->scale, 2.0f) && same(tall->tx, -20.0f) && same(tall->ty, 198.0f));
  for (const auto& [w, hh] : {std::pair{0.0f, 10.0f}, {10.0f, -1.0f}, {std::numeric_limits<float>::infinity(), 1.0f},
                              {std::numeric_limits<float>::quiet_NaN(), 1.0f}}) {
    CHECK(!view_box_transform(h, w, hh));
  }
}

void test_hostile_payloads_draw_nothing() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const auto rejects = [](const std::vector<uint8_t>& b) {
    Recorder r;
    return !draw_picture(b, 100.0f, 100.0f, std::nullopt, r) && r.log.empty() && r.paints.empty();
  };
  CHECK(rejects({}));
  for (size_t cut = 0u; cut < bytes.size(); cut += 3u) {
    CHECK(rejects(std::vector<uint8_t>(bytes.begin(), bytes.begin() + static_cast<std::ptrdiff_t>(cut))));
  }
  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 99u;  // first opcode
  CHECK(rejects(unknown));
  std::vector<uint8_t> nan_coord = bytes;
  const float nan = std::numeric_limits<float>::quiet_NaN();
  std::memcpy(&nan_coord[32], &nan, 4u);
  CHECK(rejects(nan_coord));
  std::vector<uint8_t> huge_count = bytes;
  huge_count[3] = 0xFFu;
  CHECK(rejects(huge_count));
  std::vector<uint8_t> trailing = bytes;
  trailing.insert(trailing.end(), {0u, 0u, 0u, 0u});
  CHECK(rejects(trailing));
  // Valid bytes into an empty target draw nothing either.
  Recorder r;
  CHECK(!draw_picture(bytes, 0.0f, 100.0f, std::nullopt, r) && r.log.empty());

  // Strict generated paint-flag validation: unknown bits, missing required paint bit,
  // non-zero absent paint words, and non-zero RGB in currentColor words are all rejected.
  const auto make_paint = [](uint32_t flags, uint32_t fill, uint32_t stroke) {
    std::vector<uint8_t> b;
    const auto u32 = [&](uint32_t v) {
      for (unsigned i = 0u; i < 4u; ++i) b.push_back(static_cast<uint8_t>(v >> (8u * i)));
    };
    const auto f32 = [&](float v) {
      uint32_t bits = 0u;
      std::memcpy(&bits, &v, 4u);
      u32(bits);
    };
    u32(1u); u32(0u); u32(0u);
    f32(0.0f); f32(0.0f); f32(10.0f); f32(10.0f);
    u32(static_cast<uint32_t>(picture::Opcode::PaintPath));
    u32(flags); u32(fill); u32(stroke); f32(1.0f);
    return b;
  };
  CHECK(picture::validate(make_paint(kPaintFill | kPaintFillCurrentColor, 0x80000000u, 0u)).ok());
  CHECK(picture::validate(make_paint(kPaintFill | kPaintFillCurrentColor, 0x80000000u, 0u)).seen_flags ==
        (kPaintFill | kPaintFillCurrentColor));
  CHECK(picture::validate(make_paint(1u << 5u, 0u, 0u)).error == picture::Error::InvalidFlags);
  CHECK(picture::validate(make_paint(kPaintFillCurrentColor, 0u, 0u)).error == picture::Error::InvalidFlags);
  CHECK(picture::validate(make_paint(kPaintStrokeCurrentColor, 0u, 0u)).error == picture::Error::InvalidFlags);
  CHECK(picture::validate(make_paint(0u, 0xFF0000FFu, 0u)).error == picture::Error::InvalidFlags);
  CHECK(picture::validate(make_paint(0u, 0u, 0xFF0000FFu)).error == picture::Error::InvalidFlags);
  CHECK(picture::validate(make_paint(kPaintFill | kPaintFillCurrentColor, 0xFF000001u, 0u)).error ==
        picture::Error::InvalidFlags);
  CHECK(picture::validate(make_paint(kPaintStroke | kPaintStrokeCurrentColor, 0u, 0xFF010000u)).error ==
        picture::Error::InvalidFlags);
}

bool same_color(std::optional<SvgColor> a, std::optional<SvgColor> b) {
  if (!a || !b) return !a && !b;
  return a->r == b->r && a->g == b->g && a->b == b->b && a->a == b->a;
}

/// `record_picture` replays the same shapes as `draw_picture` without a transform, and `tinted`
/// over an untinted recording equals the tinted paints (hosts keep shapes across tint changes).
void test_record_then_tint_matches_draw() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const uint32_t tint = 0xFFC8780Au;  // r 10, g 120, b 200, a 255
  Recorder drawn;
  CHECK(draw_picture(bytes, 100.0f, 100.0f, tint, drawn));
  Recorder recorded;
  recorded.t = Transform{-1.0f, -1.0f, -1.0f};
  const std::optional<picture::Header> header = record_picture(bytes, std::nullopt, recorded);
  CHECK(header && header->view_box_width > 0.0f);
  CHECK(recorded.t.scale == -1.0f);  // no transform call
  CHECK(recorded.log == drawn.log && recorded.paints.size() == drawn.paints.size() && !drawn.paints.empty());
  for (size_t i = 0; i < recorded.paints.size() && i < drawn.paints.size(); ++i) {
    const ShapePaint t = tinted(recorded.paints[i], tint);
    CHECK(same_color(t.fill, drawn.paints[i].fill) && same_color(t.stroke, drawn.paints[i].stroke));
    CHECK(t.stroke_width == drawn.paints[i].stroke_width && t.even_odd == drawn.paints[i].even_odd);
    const ShapePaint plain = tinted(recorded.paints[i], std::nullopt);
    CHECK(same_color(plain.fill, recorded.paints[i].fill) && same_color(plain.stroke, recorded.paints[i].stroke));
  }
  Recorder rejected;
  CHECK(!record_picture(std::span<const uint8_t>(bytes.data(), bytes.size() - 4u), std::nullopt, rejected) &&
        rejected.log.empty());
}

void test_fixture_expectations_parse() {
  const fixture::Expectations e = fixture::expectations();
  CHECK(e.tint == 0xCCC06020u && e.pixels.size() >= 16u);
  if (e.pixels.empty()) return;
  const fixture::Expectation& first = e.pixels[0];
  CHECK(first.x == 15 && first.y == 15 && first.untinted.r == 255u && first.untinted.a == 255u);
  CHECK(first.tinted.r == 255u && first.tinted.a == 255u);
}

void test_svg_table_decodes_mirror_directional() {
  std::array<NvNodeRow, 2> rows{};
  rows[1].flags = NV_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NvLayoutRect, 2> rects{};

  // `nv.svg` sparse row: picture=7, tint=Some(0xFF112233), mirror_directional=true.
  std::array<uint32_t, 3> words{7u, 0x3u, 0xFF112233u};
  std::array<uint32_t, 1> owners{nv::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NvTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NV_TABLE_SVG_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NV_TABLE_SVG_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NV_TABLE_SVG_WORDS;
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
  view.table_count = 1u;
  view.tables = &tbl;
  view.fact_count = static_cast<uint32_t>(facts.size());
  view.facts = facts.data();

  const std::optional<nv::host::SceneReader> scene = nv::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene) return;
  SvgTable table;
  table.bind(*scene);
  CHECK(table.has(1u) && !table.has(0u));
  const SvgData d1 = table.at(1u);
  CHECK(d1.picture == 7u && d1.tint == 0xFF112233u && d1.mirror_directional);
  const SvgData d0 = table.at(0u);
  CHECK((d0 == SvgData{0u, std::nullopt, false}));
}

/// `SvgPaintState` records `has_current_color` once on byte change: tint-invariant pictures skip
/// repaint invalidation on tint changes, while untinted `currentColor` pictures resolve the
/// inherited `nv.typography.color`.
void test_paint_state_tint_invariance_and_inherited_color() {
  const auto make_rect = [](uint32_t flags, uint32_t fill) {
    std::vector<uint8_t> b;
    const auto u32 = [&](uint32_t v) {
      for (unsigned i = 0u; i < 4u; ++i) b.push_back(static_cast<uint8_t>(v >> (8u * i)));
    };
    const auto f32 = [&](float v) {
      uint32_t bits = 0u;
      std::memcpy(&bits, &v, 4u);
      u32(bits);
    };
    u32(5u); u32(0u); u32(0u);
    f32(0.0f); f32(0.0f); f32(10.0f); f32(10.0f);
    u32(static_cast<uint32_t>(picture::Opcode::MoveTo)); f32(0.0f); f32(0.0f);
    u32(static_cast<uint32_t>(picture::Opcode::LineTo)); f32(10.0f); f32(0.0f);
    u32(static_cast<uint32_t>(picture::Opcode::LineTo)); f32(10.0f); f32(10.0f);
    u32(static_cast<uint32_t>(picture::Opcode::Close));
    u32(static_cast<uint32_t>(picture::Opcode::PaintPath));
    u32(flags); u32(fill); u32(0u); f32(0.0f);
    return b;
  };
  const std::vector<uint8_t> fixed_bytes = make_rect(kPaintFill, 0xFF0000FFu);
  const std::vector<uint8_t> cc_bytes = make_rect(kPaintFill | kPaintFillCurrentColor, 0xFF000000u);

  std::array<NvNodeRow, 3> rows{};
  rows[1].flags = NV_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 0u;
  rows[2].flags = NV_NODE_ROW_FLAG_LIVE;
  rows[2].parent = nv::host::make_node_id(1u, 0u);
  rows[2].table_set[0] = 1u;  // slot 0 = nv.svg
  std::array<NvLayoutRect, 3> rects{};

  const uint32_t child_id = nv::host::make_node_id(2u, 0u);
  std::array<uint32_t, 3> svg_words{1u, 0x0u, 0u};  // pic=1 (fixed), untinted
  std::array<uint32_t, 1> owners{child_id};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};
  page[2] = 1u;

  NvTableView svg_tbl{};
  svg_tbl.key_lo = static_cast<uint32_t>(NV_TABLE_SVG_KEY & 0xFFFFFFFFULL);
  svg_tbl.key_hi = static_cast<uint32_t>(NV_TABLE_SVG_KEY >> 32u);
  svg_tbl.slot = 0u;
  svg_tbl.words = NV_TABLE_SVG_WORDS;
  svg_tbl.row_count = 1u;
  svg_tbl.rows = svg_words.data();
  svg_tbl.owners = owners.data();
  svg_tbl.row_index_dir = dir.data();
  svg_tbl.row_index_dir_len = 1u;
  svg_tbl.row_index_pages = page.data();
  svg_tbl.row_index_page_count = 1u;

  std::array<uint8_t, 3> box_kinds{NV_BOX_KIND_BOX, NV_BOX_KIND_BOX, NV_BOX_KIND_BOX};
  std::array<uint8_t, 3> top_layer_states{NV_TOP_LAYER_STATE_NONE, NV_TOP_LAYER_STATE_NONE, NV_TOP_LAYER_STATE_NONE};
  std::array<uint8_t, 3> focusable{0u, 0u, 0u};
  std::array<uint8_t, 3> layout_direction{NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_LTR};
  std::array<uint8_t, 4> zero_scalar{};
  std::array<NvSceneFact, 6> facts{{
      {nv::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 3u, top_layer_states.data()},
      {nv::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
      {nv::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
      {nv::host::SCENE_FACT_BOX_KINDS_ID, 1u, 3u, box_kinds.data()},
      {nv::host::SCENE_FACT_FOCUSABLE_ID, 1u, 3u, focusable.data()},
      {nv::host::SCENE_FACT_LAYOUT_DIRECTION_ID, 1u, 3u, layout_direction.data()},
  }};

  NvSceneView view{};
  view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  view.frame_id = 1u;
  view.scene_epoch = 1u;
  view.node_capacity = 3u;
  view.rows = rows.data();
  view.rects = rects.data();
  view.table_count = 1u;
  view.tables = &svg_tbl;
  view.fact_count = static_cast<uint32_t>(facts.size());
  view.facts = facts.data();

  struct ResCtx {
    const std::vector<uint8_t>* fixed;
    const std::vector<uint8_t>* cc;
  } res_ctx{&fixed_bytes, &cc_bytes};
  const nv::host::ResourceLookup lookup{
      [](void* p, uint32_t id, nv::host::Key64 kind) noexcept -> std::span<const uint8_t> {
        if (kind != kSvgPictureKind) return {};
        const auto* c = static_cast<const ResCtx*>(p);
        if (id == 1u) return *c->fixed;
        if (id == 2u) return *c->cc;
        return {};
      },
      &res_ctx,
  };
  uint32_t invalidations = 0u;
  const nv::host::PaintInvalidator invalidator{
      [](void* p, uint32_t) noexcept { ++(*static_cast<uint32_t*>(p)); },
      &invalidations,
  };

  nv::host::ResourceUsers users;
  nv::host::ResourceBinder binder(users, 0u);
  SvgPaintState state;
  const std::array<uint32_t, 1> dirty{child_id};

  // Frame 1: fixed-color picture (tint-invariant) -> 1 initial invalidation, has_current_color == false.
  {
    const auto scene = nv::host::SceneReader::open(&view);
    CHECK(scene.has_value());
    if (!scene) return;
    nv::host::SceneTables tables;
    tables.bind(*scene);
    const auto tbl = scene->find_table(nv::host::Key64{NV_TABLE_SVG_KEY});
    CHECK(tbl.has_value());
    state.prepare_batch(*scene, tables, *tbl, dirty, {}, {}, binder, lookup, invalidator, true);
    const auto* entry = state.find(child_id);
    CHECK(entry != nullptr && !entry->has_current_color && !entry->tint.has_value());
    CHECK(invalidations == 1u);
  }

  // Frame 2: change tint on fixed-color picture -> ZERO invalidations!
  svg_words[1] = 0x1u;  // tint present
  svg_words[2] = 0xFF112233u;
  view.frame_id = 2u;
  {
    const auto scene = nv::host::SceneReader::open(&view);
    CHECK(scene.has_value());
    nv::host::SceneTables tables;
    tables.bind(*scene);
    const auto tbl = scene->find_table(nv::host::Key64{NV_TABLE_SVG_KEY});
    state.prepare_batch(*scene, tables, *tbl, dirty, {}, {}, binder, lookup, invalidator, false);
    const auto* entry = state.find(child_id);
    CHECK(entry != nullptr && !entry->has_current_color && !entry->tint.has_value());
    CHECK(invalidations == 1u);
  }

  // Frame 3: switch to currentColor picture (pic=2), untinted -> invalidates, resolves default black inherited text color.
  svg_words[0] = 2u;
  svg_words[1] = 0x0u;
  svg_words[2] = 0u;
  view.frame_id = 3u;
  {
    const auto scene = nv::host::SceneReader::open(&view);
    CHECK(scene.has_value());
    nv::host::SceneTables tables;
    tables.bind(*scene);
    const auto tbl = scene->find_table(nv::host::Key64{NV_TABLE_SVG_KEY});
    state.prepare_batch(*scene, tables, *tbl, dirty, {}, {}, binder, lookup, invalidator, false);
    const auto* entry = state.find(child_id);
    CHECK(entry != nullptr && entry->has_current_color && entry->tint == 0xFF000000u);
    CHECK(invalidations == 2u);
  }

  // Frame 4: set explicit tint on currentColor picture -> invalidates and updates effective tint.
  svg_words[1] = 0x1u;
  svg_words[2] = 0xFF445566u;
  view.frame_id = 4u;
  {
    const auto scene = nv::host::SceneReader::open(&view);
    CHECK(scene.has_value());
    nv::host::SceneTables tables;
    tables.bind(*scene);
    const auto tbl = scene->find_table(nv::host::Key64{NV_TABLE_SVG_KEY});
    state.prepare_batch(*scene, tables, *tbl, dirty, {}, {}, binder, lookup, invalidator, false);
    const auto* entry = state.find(child_id);
    CHECK(entry != nullptr && entry->has_current_color && entry->tint == 0xFF445566u);
    CHECK(invalidations == 3u);
  }

  // Frame 5: mirror_directional=true under LTR stays unmirrored; under RTL flips `entry->mirror`
  // and invalidates the node.
  svg_words[1] = 0x3u;  // tint present (bit 0) | mirror_directional (bit 1)
  layout_direction[2] = static_cast<uint8_t>(NV_LAYOUT_DIR_LTR);
  view.frame_id = 5u;
  {
    const auto scene = nv::host::SceneReader::open(&view);
    CHECK(scene.has_value());
    nv::host::SceneTables tables;
    tables.bind(*scene);
    const auto tbl = scene->find_table(nv::host::Key64{NV_TABLE_SVG_KEY});
    state.prepare_batch(*scene, tables, *tbl, dirty, {}, {}, binder, lookup, invalidator, false);
    const auto* entry = state.find(child_id);
    CHECK(entry != nullptr && !entry->mirror);
    CHECK(invalidations == 3u);
  }
  layout_direction[2] = static_cast<uint8_t>(NV_LAYOUT_DIR_RTL);
  view.frame_id = 6u;
  {
    const auto scene = nv::host::SceneReader::open(&view);
    CHECK(scene.has_value());
    nv::host::SceneTables tables;
    tables.bind(*scene);
    const auto tbl = scene->find_table(nv::host::Key64{NV_TABLE_SVG_KEY});
    state.prepare_batch(*scene, tables, *tbl, dirty, {}, {}, binder, lookup, invalidator, false);
    const auto* entry = state.find(child_id);
    CHECK(entry != nullptr && entry->mirror);
    CHECK(invalidations == 4u);
  }

  // Transform reflection parity: 24x24 viewBox in 48x24 box -> LTR ox=12, RTL tx=48-12=36, mirror=true.
  nv::svg::picture::Header h{};
  h.view_box_width = 24.0f;
  h.view_box_height = 24.0f;
  const auto ltr_t = nv::svg::view_box_transform(h, 48.0f, 24.0f, false);
  const auto rtl_t = nv::svg::view_box_transform(h, 48.0f, 24.0f, true);
  CHECK(ltr_t && !ltr_t->mirror && ltr_t->scale == 1.0f && ltr_t->tx == 12.0f);
  CHECK(rtl_t && rtl_t->mirror && rtl_t->scale == 1.0f && rtl_t->tx == 36.0f);
}

}  // namespace

int main() {
  test_fixture_call_stream();
  test_resolve_paint_rounding();
  test_implicit_figures();
  test_view_box_transform_parity();
  test_hostile_payloads_draw_nothing();
  test_fixture_expectations_parse();
  test_record_then_tint_matches_draw();
  test_svg_table_decodes_mirror_directional();
  test_paint_state_tint_invariance_and_inherited_color();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_svg_picture: ok");
  return 0;
}
