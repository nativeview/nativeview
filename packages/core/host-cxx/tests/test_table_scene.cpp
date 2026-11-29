// C++20 suite: TableReader / SceneReader over views shaped exactly like the generated
// `NveTableView` / `NveSceneView` (layout locked here with the Rust `offset_of!` values).
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

#include "nve/host/runtime_session.hpp"
#include "nve/host/scene_reader.hpp"
#include "nve/host/table_reader.hpp"
#include "check.h"

namespace {

// Mirrors Rust `nve_abi::table::NveTableView`; its 64-bit layout is locked below.
struct TestTableView {
  uint32_t key_lo, key_hi, slot, words, row_count, dirty_count, row_index_dir_len, row_index_page_count;
  const uint32_t* rows;
  const uint32_t* owners;
  const uint32_t* dirty_rows;
  const uint32_t* row_index_dir;
  const uint32_t* row_index_pages;
};

NVE_STATIC_ASSERT(offsetof(TestTableView, dirty_count) == 20, "NveTableView.dirty_count @20");
NVE_STATIC_ASSERT(offsetof(TestTableView, row_index_page_count) == 28, "NveTableView.row_index_page_count @28");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || sizeof(TestTableView) == 72, "NveTableView is 72 bytes on 64-bit");
NVE_STATIC_ASSERT(sizeof(TestTableView) == sizeof(NveTableView), "mirror matches the generated NveTableView");
NVE_STATIC_ASSERT(sizeof(NveSurfaceMeasure) == 16, "NveSurfaceMeasure is 16 bytes");
NVE_STATIC_ASSERT(offsetof(NveSurfaceMeasure, width) == 0, "NveSurfaceMeasure.width @0");
NVE_STATIC_ASSERT(offsetof(NveSurfaceMeasure, height) == 4, "NveSurfaceMeasure.height @4");
NVE_STATIC_ASSERT(offsetof(NveSurfaceMeasure, first_baseline) == 8, "NveSurfaceMeasure.first_baseline @8");
NVE_STATIC_ASSERT(offsetof(NveSurfaceMeasure, last_baseline) == 12, "NveSurfaceMeasure.last_baseline @12");
NVE_STATIC_ASSERT(sizeof(NveOverlayItem) == 28, "NveOverlayItem is 28 bytes");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, backdrop_color) == 24, "NveOverlayItem.backdrop_color @24");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NveSceneView, top_layer_states) == 216,
                  "NveSceneView.top_layer_states @216 on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NveSceneView, top_layer_states) == 148,
                  "NveSceneView.top_layer_states @148 on 32-bit");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, node_id) == 0, "NveOverlayItem.node_id @0");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, x) == 4, "NveOverlayItem.x @4");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, y) == 8, "NveOverlayItem.y @8");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, width) == 12, "NveOverlayItem.width @12");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, height) == 16, "NveOverlayItem.height @16");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, flags) == 20, "NveOverlayItem.flags @20");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, layer) == 22, "NveOverlayItem.layer @22");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, _pad) == 23, "NveOverlayItem._pad @23");
NVE_STATIC_ASSERT(offsetof(NveSceneView, overlay_count) == 76, "NveSceneView.overlay_count @76");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NveSceneView, overlays) == 208, "NveSceneView.overlays @208 on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || sizeof(NveSceneView) == 224, "NveSceneView is 224 bytes on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NveSceneView, overlays) == 144, "NveSceneView.overlays @144 on 32-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 4 || sizeof(NveSceneView) == 152, "NveSceneView is 152 bytes on 32-bit");

using nve::host::field;
using nve::host::Key64;
using nve::host::LengthValue;
using nve::host::SceneError;
using nve::host::SceneReader;
using nve::host::TableReader;

constexpr Key64 kVisual = Key64::of("nve.visual");
constexpr Key64 kSchema = Key64{NVE_RUNTIME_SCHEMA_HASH};

constexpr auto kOpacity = field(0, 0, 8, NVE_FIELD_U32);
constexpr auto kZ = field(0, 8, 12, NVE_FIELD_I32);
constexpr auto kVisible = field(0, 20, 1, NVE_FIELD_BOOL);
constexpr auto kWidth = field(1, 0, 32, NVE_FIELD_LENGTH);
constexpr auto kColor = field(2, 0, 32, NVE_FIELD_COLOR);
constexpr auto kLabel = field(3, 0, 32, NVE_FIELD_STR);
constexpr auto kScale = field(5, 0, 32, NVE_FIELD_F32);

uint32_t f32_bits(float f) { return std::bit_cast<uint32_t>(f); }

std::vector<uint32_t> make_rows() {
  // Row 0: opacity 200, z -3, visible, width 50 %, color, label "hé" @0, scale 1.5
  // Row 1: opacity 0, z 2047, hidden, width auto, label "" @3, scale -0.0
  const uint32_t w0r0 = 200u | ((static_cast<uint32_t>(-3) & 0xFFFu) << 8) | (1u << 20);
  const uint32_t w0r1 = (2047u << 8);
  return {w0r0, f32_bits(50.0f) | 1u, 0x80402010u, 0u, 3u, f32_bits(1.5f),
          w0r1, 2u,                   0u,          3u, 0u, f32_bits(-0.0f)};
}

void test_table_reader_dense() {
  const std::vector<uint32_t> rows = make_rows();
  const std::array<uint32_t, 1> dirty = {1u};
  const TestTableView view{kVisual.lo(), kVisual.hi(), 4u, 6u, 2u, 1u, 0u, 0u, rows.data(), nullptr, dirty.data(), nullptr, nullptr};
  const std::optional<TableReader> t = TableReader::from_view(view);
  CHECK(t.has_value());
  CHECK(t->key() == kVisual && t->slot() == 4u && t->words() == 6u && t->row_count() == 2u && !t->is_sparse());
  CHECK(t->u32(0, kOpacity) == 200u);
  CHECK(t->i32(0, kZ) == -3);
  CHECK(t->i32(1, kZ) == 2047);
  CHECK(t->boolean(0, kVisible) == true);
  CHECK(t->boolean(1, kVisible) == false);
  CHECK(t->length(0, kWidth) == (LengthValue{NVE_LENGTH_PERCENT, 50.0f}));
  CHECK(t->length(1, kWidth)->unit == NVE_LENGTH_AUTO);
  CHECK(t->color(0, kColor)->a() == 0x80 && t->color(0, kColor)->r() == 0x10);
  CHECK(t->str(0, kLabel) == (nve::host::StrSpan{0u, 3u}));
  CHECK(t->f32(0, kScale) == 1.5f);
  CHECK(t->dirty_rows().size() == 1u && t->dirty_rows()[0] == 1u);
  CHECK(t->owner(1) == 1u);
  CHECK(t->row_of(1) == 1u);
  CHECK(!t->row_of(2).has_value());
  // Out of range rows / words never read.
  CHECK(!t->u32(2, kOpacity).has_value());
  CHECK(!t->word(0, 6).has_value());
  CHECK(!t->str(0, field(5, 0, 32, NVE_FIELD_STR)).has_value());  // second word past the row
  CHECK(t->row(9).empty() && t->row(1).size() == 6u);
}

void test_table_reader_sparse_and_invalid() {
  const std::vector<uint32_t> rows = make_rows();
  const std::array<uint32_t, 2> owners = {0x01000007u, 0x02000003u};
  // Paged row index (`row + 1`): node 7 -> row 0, node 3 -> row 1 in page 0; node 260 sits in
  // page 1 (directory slot 1) with a stale `row + 1` past `row_count`; directory slot 2 is
  // `NO_PAGE`, slot 3 names a page that does not exist.
  std::vector<uint32_t> pages(2u * NVE_ROW_INDEX_PAGE_LEN, 0u);
  pages[7] = 1u;
  pages[3] = 2u;
  pages[NVE_ROW_INDEX_PAGE_LEN + 4u] = 3u;
  const std::array<uint32_t, 4> dir = {0u, 1u, NVE_ROW_INDEX_NO_PAGE, 9u};
  const TestTableView sparse{1u, 2u, 0u, 6u, 2u, 0u, 4u, 2u, rows.data(), owners.data(), nullptr, dir.data(), pages.data()};
  const std::optional<TableReader> t = TableReader::from_view(sparse);
  CHECK(t.has_value() && t->is_sparse());
  CHECK(t->row_of_node(7u) == 0u);
  CHECK(t->row_of_node(3u) == 1u);
  CHECK(!t->row_of_node(4u).has_value());                            // no row
  CHECK(!t->row_of_node(NVE_ROW_INDEX_PAGE_LEN + 4u).has_value());   // row + 1 past row_count
  CHECK(!t->row_of_node(2u * NVE_ROW_INDEX_PAGE_LEN).has_value());   // NO_PAGE
  CHECK(!t->row_of_node(3u * NVE_ROW_INDEX_PAGE_LEN).has_value());   // page out of range
  CHECK(!t->row_of_node(4u * NVE_ROW_INDEX_PAGE_LEN).has_value());   // past the directory
  CHECK(!t->row_of_node(0xFFFFFFFFu).has_value());
  CHECK(t->row_of(0x02000003u) == 1u);
  CHECK(!t->row_of(0x03000003u).has_value());  // same slot, other generation
  CHECK(!t->row_of(1u).has_value());
  CHECK(t->owner(0) == 0x01000007u);
  // Null index spans with non-zero counts are rejected before a span is formed.
  const TestTableView null_dir{1u, 2u, 0u, 6u, 2u, 0u, 4u, 2u, rows.data(), owners.data(), nullptr, nullptr, pages.data()};
  CHECK(!TableReader::from_view(null_dir).has_value());
  const TestTableView null_pages{1u, 2u, 0u, 6u, 2u, 0u, 4u, 2u, rows.data(), owners.data(), nullptr, dir.data(), nullptr};
  CHECK(!TableReader::from_view(null_pages).has_value());
  // A sparse table with rows but no row index (or less than one page) is rejected, never read as
  // "no rows"; one without rows needs none.
  const TestTableView no_index{1u, 2u, 0u, 6u, 2u, 0u, 0u, 0u, rows.data(), owners.data(), nullptr, nullptr, nullptr};
  CHECK(!TableReader::from_view(no_index).has_value());
  CHECK(!TableReader::make(kVisual, 0u, 6u, 2u, rows, owners, {}, dir, std::span(pages).first(10u)).has_value());
  const TestTableView no_dir{1u, 2u, 0u, 6u, 2u, 0u, 0u, 2u, rows.data(), owners.data(), nullptr, nullptr, pages.data()};
  CHECK(!TableReader::from_view(no_dir).has_value());
  const TestTableView empty_sparse{1u, 2u, 0u, 6u, 0u, 0u, 0u, 0u, rows.data(), owners.data(), nullptr, nullptr, nullptr};
  CHECK(TableReader::from_view(empty_sparse).has_value());

  const TestTableView null_rows{1u, 2u, 0u, 6u, 2u, 0u, 0u, 0u, nullptr, nullptr, nullptr, nullptr, nullptr};
  CHECK(!TableReader::from_view(null_rows).has_value());
  const TestTableView null_dirty{1u, 2u, 0u, 6u, 2u, 3u, 0u, 0u, rows.data(), nullptr, nullptr, nullptr, nullptr};
  CHECK(!TableReader::from_view(null_dirty).has_value());
  const TestTableView too_wide{1u, 2u, 0u, 33u, 0u, 0u, 0u, 0u, nullptr, nullptr, nullptr, nullptr, nullptr};
  CHECK(!TableReader::from_view(too_wide).has_value());
  const TestTableView zero_words{1u, 2u, 0u, 0u, 0u, 0u, 0u, 0u, nullptr, nullptr, nullptr, nullptr, nullptr};
  CHECK(!TableReader::from_view(zero_words).has_value());
  CHECK(!TableReader::make(kVisual, 0u, 6u, 3u, rows, {}, {}).has_value());  // 2 rows supplied
}

void test_hostile_specs_and_views() {
  const std::vector<uint32_t> rows = make_rows();
  const auto t = TableReader::make(kVisual, 0u, 6u, 2u, rows, {}, {});
  CHECK(t.has_value());
  // Raw C specs bypass `field()`: every malformed one reads as nullopt, never a UB shift (UBSan).
  const NveFieldSpec bad[] = {
      {0, 0, 0, NVE_FIELD_U32, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {0, 0, 33, NVE_FIELD_U32, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {0, 31, 2, NVE_FIELD_I32, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {0, 255, 255, NVE_FIELD_I32, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {40, 0, 32, NVE_FIELD_U32, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {6, 0, 32, NVE_FIELD_U32, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {5, 0, 32, NVE_FIELD_STR, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {5, 0, 32, NVE_FIELD_U64, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {0, 0, 32, 99, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0},
      {0, 0, 1, NVE_FIELD_F32, NVE_OPT_WIDE_BIT, 6, NVE_NO_EXPLICIT_BIT, 0},
  };
  for (const NveFieldSpec& f : bad) {
    CHECK(!t->bits(0, f).has_value());
    CHECK(!t->i32(0, f).has_value());
    CHECK(!t->f32(0, f).has_value());
    CHECK(!t->u64(0, f).has_value());
    CHECK(!t->str(0, f).has_value());
  }
  // `str()` only reads `Str` specs that fit the row (a U32 spec at word 3 is not a string).
  CHECK(!t->str(0, NveFieldSpec{3, 0, 32, NVE_FIELD_U32, NVE_OPT_REQUIRED, NVE_NO_VAL_WORD, NVE_NO_EXPLICIT_BIT, 0})
             .has_value());
  CHECK(t->str(0, kLabel).has_value());
  // Optional, 64-bit, GridLine, explicit-bit, and EventSet reads.
  constexpr auto kOptBool = field(0, 0, 2, NVE_FIELD_ENUM, NVE_OPT_PLUS_ONE);
  constexpr auto kOptI16 = field(0, 2, 17, NVE_FIELD_I32, NVE_OPT_BIT0_PRESENT);
  constexpr auto kOptWideF = field(0, 19, 1, NVE_FIELD_F32, NVE_OPT_WIDE_BIT, 1);
  constexpr auto kWideF64 = field(2, 0, 32, NVE_FIELD_F64);
  constexpr auto kGrid = field(4, 0, 16, NVE_FIELD_GRID_LINE);
  constexpr auto kOptGrid = field(4, 16, 16, NVE_FIELD_GRID_LINE, NVE_OPT_TAG_XOR);
  const uint64_t f64_bits = std::bit_cast<uint64_t>(3.25);
  const uint32_t gl_bits = nve_grid_line_encode(NveGridLine{NVE_GRID_LINE_SPAN, 0, 4u});
  const uint32_t w0 = 2u | (((static_cast<uint32_t>(-12) & 0xFFFFu) << 1u | 1u) << 2u) | (1u << 19u);
  const std::array<uint32_t, 5> ext_row = {w0, f32_bits(9.5f), static_cast<uint32_t>(f64_bits),
                                           static_cast<uint32_t>(f64_bits >> 32u),
                                           gl_bits | ((gl_bits ^ NVE_GRID_LINE_TAG_NICHE) << 16u)};
  const auto ext = TableReader::make(kVisual, 1u, 5u, 1u, ext_row, {}, {});
  CHECK(ext.has_value());
  CHECK(ext->boolean(0, kOptBool) == true && ext->i32(0, kOptI16) == -12 && ext->f32(0, kOptWideF) == 9.5f);
  CHECK(ext->f64(0, kWideF64) == 3.25 && ext->u64(0, kWideF64) == f64_bits);
  CHECK(ext->grid_line(0, kGrid) == (nve::host::GridLineValue{NVE_GRID_LINE_SPAN, 0, 4u}));
  CHECK(ext->grid_line(0, kOptGrid) == (nve::host::GridLineValue{NVE_GRID_LINE_SPAN, 0, 4u}));
  const std::array<uint32_t, 5> empty_row{};
  const auto ext0 = TableReader::make(kVisual, 1u, 5u, 1u, empty_row, {}, {});
  CHECK(!ext0->boolean(0, kOptBool).has_value() && !ext0->i32(0, kOptI16).has_value() &&
        !ext0->f32(0, kOptWideF).has_value() && !ext0->grid_line(0, kOptGrid).has_value());
  // Hostile word counts are rejected before any span is formed (64-bit overflow / 32-bit hosts).
  const TestTableView huge{1u, 2u, 0u, 0x80000001u, 0xFFFFFFFFu, 0u, 0u, 0u, rows.data(), nullptr, nullptr, nullptr, nullptr};
  CHECK(!TableReader::from_view(huge).has_value());
  const TestTableView max_rows{1u, 2u, 0u, 32u, 0xFFFFFFFFu, 0xFFFFFFFFu, 0u, 0u, rows.data(), nullptr, rows.data(), nullptr, nullptr};
  if constexpr (sizeof(void*) == 4) CHECK(!TableReader::from_view(max_rows).has_value());
}


struct SceneFixture {
  std::vector<NveNodeRow> node_rows = make_node_rows();
  std::vector<NveLayoutRect> rects{{0.f, 0.f, 1.f, 1.f}, {1.f, 1.f, 2.f, 2.f}, {2.f, 2.f, 3.f, 3.f}};
  std::vector<uint8_t> top_layer_states = std::vector<uint8_t>(3, NVE_TOP_LAYER_STATE_NONE);
  std::string_view text = "h\xC3\xA9" "\xF0\x9F\x9A\x80";  // "hé" + rocket
  std::vector<uint32_t> children{2u, 3u};
  std::vector<uint32_t> dirty{0u, 2u};
  std::vector<uint32_t> removed{42u};
  std::vector<uint32_t> rows = make_rows();
  std::vector<NveTableView> tables{{kVisual.lo(), kVisual.hi(), 0u, 6u, 2u, 0u, 0u, 0u, rows.data(), nullptr, nullptr, nullptr, nullptr}};

  static std::vector<NveNodeRow> make_node_rows() {
    std::vector<NveNodeRow> out(3);
    for (NveNodeRow& r : out) r = NveNodeRow{};
    for (NveNodeRow& r : out) r.flags = static_cast<uint8_t>(NVE_NODE_ROW_FLAG_LIVE);
    out[0].child_off = 0u;
    out[0].child_len = 2u;
    out[1].child_off = 2u;
    out[2].child_off = 2u;
    return out;
  }

  NveSceneView view() const {
    NveSceneView v{};
    v.schema_hash = kSchema.value;
    v.frame_id = 7u;
    v.node_capacity = static_cast<uint32_t>(node_rows.size());
    v.rows = node_rows.data();
    v.rects = rects.data();
    v.top_layer_states = top_layer_states.data();
    v.text_slab = reinterpret_cast<const uint8_t*>(text.data());
    v.text_slab_len = static_cast<uint32_t>(text.size());
    v.children_slab = children.data();
    v.children_slab_len = static_cast<uint32_t>(children.size());
    v.dirty_indices = dirty.data();
    v.dirty_count = static_cast<uint32_t>(dirty.size());
    v.removed_ids = removed.data();
    v.removed_count = static_cast<uint32_t>(removed.size());
    v.tables = tables.data();
    v.table_count = static_cast<uint32_t>(tables.size());
    return v;
  }
};

void test_scene_reader() {
  const SceneFixture fx;
  const NveSceneView view = fx.view();
  SceneError err = SceneError::NullView;
  const auto scene = SceneReader::open(&view, kSchema, &err);
  CHECK(scene.has_value() && err == SceneError::None);
  CHECK(scene->frame_id() == 7u && scene->node_capacity() == 3u && scene->table_count() == 1u);
  CHECK(scene->text(0, 3) == "h\xC3\xA9");
  CHECK(scene->text(3, 4) == "\xF0\x9F\x9A\x80");
  CHECK(!scene->text(2, 1).has_value());  // splits "é"
  CHECK(!scene->text(4, 3).has_value());  // starts mid-rocket
  CHECK(!scene->text(7, 1).has_value());  // out of range
  CHECK(scene->text(7, 0) == "");
  CHECK(!scene->text(0xFFFFFFFFu, 2).has_value());
  CHECK(scene->node_children(0)->size() == 2u);
  CHECK(scene->children(0, 2)->size() == 2u);
  CHECK(!scene->children(1, 2).has_value());
  CHECK(!scene->node_children(3).has_value());
  CHECK(scene->row(3) == nullptr && scene->rect(3) == nullptr && scene->row(2) != nullptr);
  uint32_t visited = 0;
  scene->for_each_dirty([&](uint32_t index, const NveNodeRow& n, const NveLayoutRect& r) {
    CHECK(n.child_off == fx.node_rows[index].child_off);
    CHECK(r.width == static_cast<float>(index + 1u));
    ++visited;
  });
  CHECK(visited == 2u);
  CHECK(scene->removed_ids().size() == 1u && scene->removed_ids()[0] == 42u);
  CHECK(scene->find_table(kVisual)->u32(0, kOpacity) == 200u);
  CHECK(!scene->find_table(Key64{1}).has_value());
  CHECK(scene->table(0).has_value() && !scene->table(1).has_value());

  // A leading BOM is text, never stripped.
  SceneFixture bom;
  bom.text = "\xEF\xBB\xBF\xEF\xBB\xBFx";
  const NveSceneView bom_view = bom.view();
  const auto bom_scene = SceneReader::open(&bom_view, kSchema);
  CHECK(bom_scene.has_value() && bom_scene->text(0, 7) == "\xEF\xBB\xBF\xEF\xBB\xBFx");
  CHECK(bom_scene->text(0, 3) == "\xEF\xBB\xBF");
}

void test_scene_reader_rejects() {
  SceneFixture fx;
  SceneError err = SceneError::None;
  CHECK(!SceneReader::open(nullptr, kSchema, &err) && err == SceneError::NullView);

  NveSceneView v = fx.view();
  CHECK(!SceneReader::open(&v, Key64{kSchema.value ^ 1u}, &err) && err == SceneError::SchemaMismatch);

  v = fx.view();
  v.children_slab = nullptr;
  CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::NullSlab);

  v = fx.view();
  v.node_capacity = 0;
  v.rows = nullptr;  // null with zero count is fine
  v.rects = nullptr;
  v.dirty_count = 0;
  CHECK(SceneReader::open(&v, kSchema, &err).has_value());

  // Dirty / moved indices index `rows` / `rects` unchecked: every one must be in range.
  const std::array<uint32_t, 3> out_of_range{0u, 2u, 3u};
  v = fx.view();
  v.dirty_indices = out_of_range.data();
  v.dirty_count = 3u;
  CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::InvalidIndex);
  v = fx.view();
  v.moved_indices = out_of_range.data();
  v.moved_count = 3u;
  CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::InvalidIndex);
  v.moved_count = 2u;
  CHECK(SceneReader::open(&v, kSchema, &err).has_value() && err == SceneError::None);

  // Table slots index the 128-bit row `table_set`: in range and unique.
  for (const uint32_t slot : {128u, 0xFFFFFFFFu}) {
    std::vector<NveTableView> bad = fx.tables;
    bad[0].slot = slot;
    v = fx.view();
    v.tables = bad.data();
    CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::InvalidTable);
  }
  std::vector<NveTableView> twice{fx.tables[0], fx.tables[0]};
  twice[1].key_lo ^= 1u;  // another table, same slot
  v = fx.view();
  v.tables = twice.data();
  v.table_count = 2u;
  CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::InvalidTable);
  twice[1].slot = 127u;
  CHECK(SceneReader::open(&v, kSchema, &err).has_value());

  const std::array<uint8_t, 2> bad_utf8 = {0xC0, 0xAF};
  v = fx.view();
  v.text_slab = bad_utf8.data();
  v.text_slab_len = 2;
  CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::InvalidUtf8);

  fx.tables[0].words = 40u;
  v = fx.view();
  CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::InvalidTable);
}

void test_scene_reader_paragraphs() {
  SceneFixture fx;
  // Slot 0 = paragraph root (gen 0, id 0? Use slot 1 as live root with gen 2 -> id 0x02000001,
  // slot 2 as inline child with gen 1 -> id 0x01000002).
  fx.node_rows[1].generation = 2u;
  fx.node_rows[2].generation = 1u;
  fx.node_rows[2].flags = static_cast<uint8_t>(NVE_NODE_ROW_FLAG_LIVE | NVE_NODE_ROW_FLAG_INLINE);
  const std::string_view para_text = "h\xC3\xA9 world";  // "hé world" (9 bytes: "hé"=3, " world"=6)
  const std::string_view font_slab = "Inter,h\xC3\xA9";   // "Inter" @0..5, "hé" @6..9
  fx.text = font_slab;
  const std::array<uint32_t, 3> n2p = {NVE_PARAGRAPH_NONE, 0u, NVE_PARAGRAPH_NONE};
  NveTextRun r0 = nve::host::make_text_run(0u, 3u, 16.0f, 400u);
  r0.node_id = (2u << 24u) | 1u;
  r0.font_family_off = 0u;
  r0.font_family_len = 5u;
  NveTextRun r1 = nve::host::make_text_run(3u, 6u, 20.0f, 700u);
  r1.node_id = (1u << 24u) | 2u;
  r1.color = 0xFF0000FFu;
  const std::array<NveTextRun, 2> runs = {r0, r1};
  NveParagraphSpan span{};
  span.owner_node_id = (2u << 24u) | 1u;
  span.text_off = 0u;
  span.text_len = static_cast<uint32_t>(para_text.size());
  span.run_off = 0u;
  span.run_len = 2u;
  span.flags = 0u;  // uses `paragraph_text`

  NveSceneView v = fx.view();
  v.node_to_paragraph = n2p.data();
  v.paragraphs = &span;
  v.paragraph_count = 1u;
  v.paragraph_runs = runs.data();
  v.paragraph_run_count = static_cast<uint32_t>(runs.size());
  v.paragraph_text = reinterpret_cast<const uint8_t*>(para_text.data());
  v.paragraph_text_len = static_cast<uint32_t>(para_text.size());

  SceneError err = SceneError::NullView;
  const auto scene = SceneReader::open(&v, kSchema, &err);
  CHECK(scene.has_value() && err == SceneError::None);
  if (!scene) return;
  CHECK(!scene->is_inline(1u) && scene->is_inline(2u));
  CHECK(scene->paragraph_of(0u) == nullptr && scene->paragraph_of(2u) == nullptr);
  const NveParagraphSpan* got = scene->paragraph_of(1u);
  CHECK(got != nullptr && scene->paragraph_text_of(*got) == para_text);
  const auto pv = scene->paragraph_view(1u);
  CHECK(pv.has_value() && pv->run_count == 2u);
  CHECK(nve::host::run_text_view(*pv, pv->runs[0]) == "h\xC3\xA9");
  CHECK(nve::host::run_text_view(*pv, pv->runs[1]) == " world");
  CHECK(nve::host::run_font_family_view(*pv, pv->runs[0]) == "Inter");

  // Dead or wrong-owner node slot returns nullptr from paragraph_of().
  {
    NveParagraphSpan wrong_owner = span;
    wrong_owner.owner_node_id = (9u << 24u) | 1u;
    NveSceneView bv = v;
    bv.paragraphs = &wrong_owner;
    const auto bs = SceneReader::open(&bv, kSchema, &err);
    CHECK(bs.has_value() && bs->paragraph_of(1u) == nullptr);
  }

  // Malformed paragraph slabs MUST be rejected at ingress.
  const std::array<uint32_t, 3> bad_n2p = {NVE_PARAGRAPH_NONE, 1u, NVE_PARAGRAPH_NONE};
  {
    NveSceneView bv = v;
    bv.node_to_paragraph = bad_n2p.data();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    NveParagraphSpan bad_span = span;
    bad_span.text_len = 99u;
    NveSceneView bv = v;
    bv.paragraphs = &bad_span;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    NveParagraphSpan mid_utf8 = span;
    mid_utf8.text_off = 2u;  // splits "é"
    mid_utf8.text_len = 1u;
    NveTextRun r = nve::host::make_text_run(0u, 1u, 16.0f);
    NveSceneView bv = v;
    bv.paragraphs = &mid_utf8;
    bv.paragraph_runs = &r;
    bv.paragraph_run_count = 1u;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    std::array<NveTextRun, 2> gapped = runs;
    gapped[1].text_off = 4u;  // gap at byte 3
    gapped[1].text_len = 5u;
    NveSceneView bv = v;
    bv.paragraph_runs = gapped.data();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    std::array<NveTextRun, 2> split_run = runs;
    split_run[0].text_len = 2u;  // splits "é"
    split_run[1].text_off = 2u;
    split_run[1].text_len = 7u;
    NveSceneView bv = v;
    bv.paragraph_runs = split_run.data();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    std::array<NveTextRun, 2> bad_ff = runs;
    bad_ff[0].font_family_off = 7u;  // splits "é" in font_slab
    bad_ff[0].font_family_len = 1u;
    NveSceneView bv = v;
    bv.paragraph_runs = bad_ff.data();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    NveParagraphSpan empty_with_runs = span;
    empty_with_runs.text_len = 0u;
    NveSceneView bv = v;
    bv.paragraphs = &empty_with_runs;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
}

void test_scene_reader_commands() {
  SceneFixture fx;
  const Key64 web_key = Key64::of("nve.web_view");
  const std::string_view payload = "https://nve.dev";
  const std::array<NveTableCommand, 2> cmds = {
      NveTableCommand{web_key.lo(), web_key.hi(), (1u << 24u) | 1u, 1u, 0u, static_cast<uint32_t>(payload.size())},
      NveTableCommand{web_key.lo(), web_key.hi(), (1u << 24u) | 1u, 2u, static_cast<uint32_t>(payload.size()), 0u},
  };
  NveSceneView v = fx.view();
  v.command_count = static_cast<uint32_t>(cmds.size());
  v.command_bytes_len = static_cast<uint32_t>(payload.size());
  v.commands = cmds.data();
  v.command_bytes = reinterpret_cast<const uint8_t*>(payload.data());

  SceneError err = SceneError::NullView;
  const auto scene = SceneReader::open(&v, kSchema, &err);
  CHECK(scene.has_value() && err == SceneError::None);
  if (scene) {
    CHECK(scene->commands().size() == 2u);
    CHECK(Key64::from_halves(scene->commands()[0].table_key_lo, scene->commands()[0].table_key_hi) == web_key);
    const auto p0 = scene->command_payload(scene->commands()[0]);
    CHECK(std::string_view(reinterpret_cast<const char*>(p0.data()), p0.size()) == payload);
    CHECK(scene->command_payload(scene->commands()[1]).empty());
  }

  // NULL slabs with non-zero counts rejected.
  {
    NveSceneView bv = v;
    bv.commands = nullptr;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
  }
  {
    NveSceneView bv = v;
    bv.command_bytes = nullptr;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
  }
  // Misaligned commands pointer rejected.
  {
    alignas(NveTableCommand) uint8_t unaligned[sizeof(NveTableCommand) + 4u]{};
    NveSceneView bv = v;
    bv.command_count = 1u;
    bv.commands = reinterpret_cast<const NveTableCommand*>(unaligned + 1u);
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::MisalignedSlab);
  }
  // Out-of-bounds payload_off + payload_len (including u32 overflow) rejected.
  {
    NveTableCommand oob = cmds[0];
    oob.payload_off = static_cast<uint32_t>(payload.size());
    oob.payload_len = 1u;
    NveSceneView bv = v;
    bv.command_count = 1u;
    bv.commands = &oob;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidCommand);
  }
  {
    NveTableCommand wrap = cmds[0];
    wrap.payload_off = 0xFFFFFFFFu;
    wrap.payload_len = 2u;
    NveSceneView bv = v;
    bv.command_count = 1u;
    bv.commands = &wrap;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidCommand);
  }
}

void test_count_fits_with_32_bit_limits() {
  // The address-space guard is parameterized, so this 64-bit run exercises 32-bit limits directly.
  constexpr uint64_t kPtrdiff32 = 0x7FFFFFFFu;  // PTRDIFF_MAX on a 32-bit host
  static_assert(nve::host::count_fits(0x1FFFFFFFu, 4u, kPtrdiff32));
  static_assert(!nve::host::count_fits(0x20000000u, 4u, kPtrdiff32));
  static_assert(!nve::host::count_fits(0xFFFFFFFFu, 4u, kPtrdiff32));  // u32::MAX dirty rows
  static_assert(!nve::host::count_fits(0xFFFFFFFFu, 64u, kPtrdiff32));  // u32::MAX 64-byte nodes
  static_assert(nve::host::count_fits(0x1FFFFFFu, 64u, kPtrdiff32));
  static_assert(!nve::host::count_fits(1u, 0u, kPtrdiff32));  // zero-size elements are refused
  static_assert(nve::host::count_fits(0u, 64u, 0u));
  static_assert(!nve::host::count_fits(32ull * 0xFFFFFFFFu, 4u, kPtrdiff32));  // max table rows x 32 words
  static_assert(nve::host::count_fits(32ull * 0xFFFFFFFFu, 4u, static_cast<uint64_t>(INT64_MAX)));
  CHECK(nve::host::count_fits_host(0xFFFFFFFFu, 4u) == (sizeof(void*) == 8));
}

void test_scene_slab_counts_fit_the_address_space() {
  // A slab of u32::MAX records exceeds PTRDIFF_MAX on 32-bit hosts and must be rejected before a
  // span is formed; on 64-bit hosts the same count is representable (the children slab is never
  // read at open).
  SceneFixture fx;
  NveSceneView v = fx.view();
  v.children_slab_len = 0xFFFFFFFFu;
  SceneError err = SceneError::None;
  const bool opened = SceneReader::open(&v, kSchema, &err).has_value();
  if constexpr (sizeof(void*) == 4) {
    CHECK(!opened && err == SceneError::NullSlab);
  } else {
    CHECK(opened);  // representable; no read happens at open
  }
}

void test_scene_reader_and_session_mock() {
  struct MockState {
    int acquires = 0;
    int releases = 0;
    int destroys = 0;
    int wake_fires = 0;
    int intrinsic_fires = 0;
    int measures = 0;
    int frame0_saves = 0;
    int frame0_file_boots = 0;
    int frame0_bytes_boots = 0;
    int host_cb_sets = 0;
    int host_completes = 0;
    int host_pushes = 0;
    int host_channels = 0;
    int direct_reg = 0;
    int direct_unreg = 0;
    int direct_emits = 0;
    bool corrupt_view = false;
    NveSceneView view{};
  };
  static MockState* g_mock = nullptr;
  MockState state{};
  g_mock = &state;

  const std::array<NveNodeRow, 2> rows = {
      NveNodeRow{{0u, 0u, 0u, 0u}, 0u, 0u, 0u, 0u, 0xFFu, 0u, 0u},
      NveNodeRow{{1u, 0u, 0u, 0u}, 0u, 0u, 0u, 1u, 0u, 0u, static_cast<uint8_t>(NVE_NODE_ROW_FLAG_LIVE)},
  };
  const std::array<NveLayoutRect, 2> rects = {
      NveLayoutRect{0.0f, 0.0f, 0.0f, 0.0f},
      NveLayoutRect{10.0f, 20.0f, 120.0f, 40.0f},
  };
  const std::array<uint8_t, 2> top_layer_states = {NVE_TOP_LAYER_STATE_NONE, NVE_TOP_LAYER_STATE_NONE};
  state.view = NveSceneView{};
  state.view.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  state.view.frame_id = 3u;
  state.view.node_capacity = 2u;
  state.view.rows = rows.data();
  state.view.rects = rects.data();
  state.view.top_layer_states = top_layer_states.data();

  auto noop_i32 = [](NveRuntimeHandle) -> int32_t { return NVE_RUNTIME_OK; };
  NveRuntimeApi mock_api{};
  mock_api.abi_version = NVE_RUNTIME_ABI_VERSION;
  mock_api.struct_size = static_cast<uint32_t>(sizeof(NveRuntimeApi));
  mock_api.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  mock_api.create = [](const NveRuntimeConfig*) -> NveRuntimeHandle { return g_mock; };
  mock_api.destroy = [](NveRuntimeHandle) { ++g_mock->destroys; };
  mock_api.set_wake_callback = [](NveRuntimeHandle, NveRuntimeWakeFn cb, void* ctx) -> int32_t {
    if (cb != nullptr) cb(ctx);
    return NVE_RUNTIME_OK;
  };
  mock_api.set_viewport = [](NveRuntimeHandle, float, float, float) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.attach_app_interface = [](NveRuntimeHandle, NveGetInterfaceFn) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.submit_nve2 = [](NveRuntimeHandle, NveBufferSlice) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.tick = [](NveRuntimeHandle, float, uint32_t* c) -> int32_t {
    if (c != nullptr) *c = 0u;
    return NVE_RUNTIME_OK;
  };
  mock_api.dispatch_events = [](NveRuntimeHandle, NveEventBatch, uint32_t*) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.hit_test = [](NveRuntimeHandle, float, float, uint32_t* out) -> int32_t {
    *out = 1u;
    return NVE_RUNTIME_OK;
  };
  mock_api.scroll_by = [](NveRuntimeHandle, uint32_t, float, float, float*, float*) -> int32_t {
    return NVE_RUNTIME_OK;
  };
  mock_api.scene_acquire = [](NveRuntimeHandle, NveSceneView* out) -> int32_t {
    ++g_mock->acquires;
    *out = g_mock->view;
    if (g_mock->corrupt_view) out->schema_hash ^= 1ULL;
    return NVE_RUNTIME_OK;
  };
  mock_api.scene_release = [](NveRuntimeHandle) -> int32_t {
    ++g_mock->releases;
    return NVE_RUNTIME_OK;
  };
  mock_api.get_metrics = [](NveRuntimeHandle, NveRuntimeMetrics* m) -> int32_t {
    *m = NveRuntimeMetrics{};
    return NVE_RUNTIME_OK;
  };
  mock_api.pair_connect = [](NveRuntimeHandle, NveStrSlice, NveStrSlice) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.pair_disconnect = noop_i32;
  mock_api.pair_is_connected = [](NveRuntimeHandle) -> uint32_t { return 0u; };
  mock_api.last_error = [](uint8_t*, size_t) -> size_t { return 0u; };
  // An incomplete vtable (any NULL slot) is refused before `create` runs.
  CHECK(!nve::host::RuntimeSession::create(&mock_api).has_value());
  mock_api.set_paragraph_measurer = [](NveRuntimeHandle, NveRuntimeMeasureParagraphFn, NveRuntimeHitTestParagraphFn,
                                       void*) -> int32_t {
    return NVE_RUNTIME_OK;
  };
  mock_api.set_props = [](NveRuntimeHandle, const NveMapEntry*, uint32_t, uint32_t*) -> int32_t {
    return NVE_RUNTIME_UNSUPPORTED;
  };
  mock_api.drain_emitted_events = [](NveRuntimeHandle, NveEventBatch*) -> int32_t {
    return NVE_RUNTIME_UNSUPPORTED;
  };
  mock_api.snapshot_state = [](NveRuntimeHandle, NveBufferSlice*) -> int32_t { return NVE_RUNTIME_UNSUPPORTED; };
  mock_api.restore_state = [](NveRuntimeHandle, NveBufferSlice) -> int32_t { return NVE_RUNTIME_UNSUPPORTED; };
  mock_api.apply_hot_patch = [](NveRuntimeHandle, NveBufferSlice, uint32_t*) -> int32_t {
    return NVE_RUNTIME_UNSUPPORTED;
  };
  mock_api.resource_payload = [](NveRuntimeHandle, uint32_t, uint64_t*, NveBufferSlice*) -> int32_t {
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.load_app_module = [](NveRuntimeHandle, NveStrSlice, uint32_t) -> int32_t { return NVE_RUNTIME_IO; };
  mock_api.save_state_file = [](NveRuntimeHandle, NveStrSlice, uint32_t) -> int32_t { return NVE_RUNTIME_NOT_FOUND; };
  mock_api.restore_state_file = [](NveRuntimeHandle, NveStrSlice, uint32_t) -> int32_t {
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.clear_state_file = [](NveRuntimeHandle, NveStrSlice) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.measure_surface = [](NveRuntimeHandle, const NveSizeConstraints*, uint32_t, NveSurfaceMeasure* out) -> int32_t {
    ++g_mock->measures;
    if (out != nullptr) *out = NveSurfaceMeasure{120.0f, 40.0f, 32.0f, 32.0f};
    return NVE_RUNTIME_OK;
  };
  mock_api.set_intrinsic_size_invalidated_callback = [](NveRuntimeHandle, NveRuntimeIntrinsicSizeInvalidatedFn cb, void* ctx) -> int32_t {
    if (cb != nullptr) cb(ctx);
    return NVE_RUNTIME_OK;
  };
  mock_api.save_frame0_file = [](NveRuntimeHandle, NveStrSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_saves;
    return NVE_RUNTIME_OK;
  };
  mock_api.boot_frame0_file = [](NveRuntimeHandle, NveStrSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_file_boots;
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.boot_frame0_bytes = [](NveRuntimeHandle, NveBufferSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_bytes_boots;
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.set_host_callbacks = [](NveRuntimeHandle, const NveHostCallbacks*) -> int32_t {
    ++g_mock->host_cb_sets;
    return NVE_RUNTIME_OK;
  };
  mock_api.complete_host_request = [](NveRuntimeHandle, uint64_t, int32_t, NveBufferSlice) -> int32_t {
    ++g_mock->host_completes;
    return NVE_RUNTIME_OK;
  };
  mock_api.push_host_event = [](NveRuntimeHandle, uint32_t, uint32_t, NveBufferSlice) -> int32_t {
    ++g_mock->host_pushes;
    return NVE_RUNTIME_OK;
  };
  mock_api.publish_host_channel = [](NveRuntimeHandle, uint32_t, uint32_t, NveBufferSlice) -> int32_t {
    ++g_mock->host_channels;
    return NVE_RUNTIME_OK;
  };
  mock_api.register_host_ops = [](NveInterfaceId, uint64_t, const void*, size_t) -> int32_t {
    ++g_mock->direct_reg;
    return NVE_MOD_OK;
  };
  mock_api.unregister_host_ops = [](NveInterfaceId, uint64_t, const void*) -> uint32_t {
    ++g_mock->direct_unreg;
    return 1u;
  };
  mock_api.get_host_ops = [](NveInterfaceId, uint64_t, size_t) -> const void* { return nullptr; };
  mock_api.direct_async_done = [](void*, uint64_t, int32_t, const uint8_t*, size_t) {};
  mock_api.direct_event_emit = [](void*, NveSurfaceToken, NveHostServiceId, uint32_t, uint32_t, const uint8_t*,
                                  size_t) -> int32_t {
    ++g_mock->direct_emits;
    return NVE_MOD_OK;
  };
  mock_api.direct_surface_token = [](NveRuntimeHandle, NveSurfaceToken* out) -> int32_t {
    if (out == nullptr) return NVE_RUNTIME_INVALID_ARG;
    *out = NveSurfaceToken{1u, 7u};
    return NVE_RUNTIME_OK;
  };

  {
    auto sess = nve::host::RuntimeSession::create(&mock_api);
    CHECK(sess.has_value());
    if (!sess) return;
    auto wake_cb = [](void* ctx) { ++static_cast<MockState*>(ctx)->wake_fires; };
    CHECK(sess->set_wake_callback(wake_cb, &state) == NVE_RUNTIME_OK);
    CHECK(state.wake_fires == 1);
    CHECK(sess->clear_wake_callback() == NVE_RUNTIME_OK);
    {
      auto guard = sess->acquire_scene();
      CHECK(guard.has_value());
      CHECK(guard->active());
      CHECK((*guard)->frame_id() == 3u && (*guard)->is_live(1u) && (*guard)->has_table(1u, 0u));
      CHECK((*guard)->rect(1u)->width == 120.0f);

      // Move-ctor clears moved-from guard spans so no dangling std::span remains.
      nve::host::RuntimeSceneGuard moved(std::move(*guard));
      CHECK(!guard->active());
      CHECK(guard->reader().rows().empty() && guard->reader().rects().empty());
      CHECK(moved.active() && moved->frame_id() == 3u);

      // Move-assign + self-move safety.
      nve::host::RuntimeSceneGuard assigned(std::move(moved));
      CHECK(!moved.active() && moved.reader().rows().empty());
      nve::host::RuntimeSceneGuard* self_ptr = &assigned;
      assigned = std::move(*self_ptr);
      CHECK(assigned.active() && assigned->frame_id() == 3u);

      // Non-self move-assignment releases prior guard_a lock immediately and clears moved-from guard_b.
      auto guard_b = sess->acquire_scene();
      CHECK(guard_b.has_value() && guard_b->active());
      const int releases_before = state.releases;
      assigned = std::move(*guard_b);
      CHECK(state.releases == releases_before + 1);
      CHECK(!guard_b->active());
      CHECK(guard_b->reader().rows().empty() && guard_b->reader().rects().empty());
      CHECK(guard_b->raw().rows == nullptr && guard_b->raw().node_capacity == 0u);
      CHECK(assigned.active() && assigned->frame_id() == 3u);

      // Explicit release() clears raw_ and reader_ spans immediately.
      assigned.release();
      CHECK(!assigned.active());
      CHECK(assigned.reader().rows().empty() && assigned.reader().rects().empty());
      CHECK(assigned.raw().rows == nullptr && assigned.raw().node_capacity == 0u);
    }
    CHECK(state.acquires == 2 && state.releases == 2);

    // Misaligned slab pointer MUST be rejected by SceneReader::open() with MisalignedSlab.
    alignas(NveNodeRow) uint8_t unaligned_buf[sizeof(NveNodeRow) * 2u + 4u]{};
    NveSceneView misaligned = state.view;
    misaligned.rows = reinterpret_cast<const NveNodeRow*>(unaligned_buf + 1u);
    SceneError align_err = SceneError::None;
    CHECK(!nve::host::SceneReader::open(&misaligned, Key64{NVE_RUNTIME_SCHEMA_HASH}, &align_err)
               .has_value());
    CHECK(align_err == SceneError::MisalignedSlab);
    // `moved_indices`: NULL with a count, or misaligned, is rejected the same way.
    NveSceneView moved = state.view;
    moved.moved_count = 2u;
    moved.moved_indices = nullptr;
    align_err = SceneError::None;
    CHECK(!nve::host::SceneReader::open(&moved, Key64{NVE_RUNTIME_SCHEMA_HASH}, &align_err).has_value());
    CHECK(align_err == SceneError::NullSlab);
    moved.moved_indices = reinterpret_cast<const uint32_t*>(unaligned_buf + 1u);
    align_err = SceneError::None;
    CHECK(!nve::host::SceneReader::open(&moved, Key64{NVE_RUNTIME_SCHEMA_HASH}, &align_err).has_value());
    CHECK(align_err == SceneError::MisalignedSlab);
    alignas(uint32_t) const std::array<uint32_t, 2> moved_ids = {1u, 1u};
    moved.moved_indices = moved_ids.data();
    CHECK(nve::host::SceneReader::open(&moved, Key64{NVE_RUNTIME_SCHEMA_HASH}).has_value());

    // Invoke all 9 Runtime ABI v6 wrapper methods on `RuntimeSession`.
    NveSizeConstraints c{0.0f, 0.0f, 320.0f, 240.0f};
    NveSurfaceMeasure m{};
    CHECK(sess->measure_surface(c, NVE_MEASURE_FLAG_DRY_RUN, &m) == NVE_RUNTIME_OK);
    CHECK(m.width == 120.0f && m.height == 40.0f && m.first_baseline == 32.0f && m.last_baseline == 32.0f);
    CHECK(sess->measure_surface(c, NVE_MEASURE_FLAG_DRY_RUN, nullptr) == NVE_RUNTIME_INVALID_ARG);
    auto intrinsic_cb = [](void* ctx) { ++static_cast<MockState*>(ctx)->intrinsic_fires; };
    CHECK(sess->set_intrinsic_size_invalidated_callback(intrinsic_cb, &state) == NVE_RUNTIME_OK);
    CHECK(state.intrinsic_fires == 1);
    CHECK(sess->clear_intrinsic_size_invalidated_callback() == NVE_RUNTIME_OK);
    CHECK(sess->save_frame0_file("/tmp/mock_frame0.nve2", 1u, 2u) == NVE_RUNTIME_OK);
    CHECK(sess->boot_frame0_file("/tmp/mock_frame0.nve2", 1u, 2u) == NVE_RUNTIME_NOT_FOUND);
    const std::array<uint8_t, 4> payload = {1u, 2u, 3u, 4u};
    CHECK(sess->boot_frame0_bytes(payload, 1u, 2u) == NVE_RUNTIME_NOT_FOUND);
    NveHostCallbacks hcb{};
    CHECK(sess->set_host_callbacks(&hcb) == NVE_RUNTIME_OK);
    CHECK(sess->clear_host_callbacks() == NVE_RUNTIME_OK);
    CHECK(sess->complete_host_request(7u, 0, payload) == NVE_RUNTIME_OK);
    CHECK(sess->push_host_event(0x1001u, 3u, payload) == NVE_RUNTIME_OK);
    CHECK(sess->publish_host_channel(9u, 1u, payload) == NVE_RUNTIME_OK);
    CHECK(state.measures == 1 && state.frame0_saves == 1 && state.frame0_file_boots == 1 &&
          state.frame0_bytes_boots == 1 && state.host_cb_sets == 2 && state.host_completes == 1 &&
          state.host_pushes == 1 && state.host_channels == 1);

    // Corrupted view MUST release reader lock immediately instead of leaking!
    state.corrupt_view = true;
    SceneError err = SceneError::None;
    CHECK(!sess->acquire_scene(nullptr, &err).has_value());
    CHECK(err == SceneError::SchemaMismatch);
    CHECK(state.acquires == 3 && state.releases == 3);
  }
  CHECK(state.destroys == 1);
  g_mock = nullptr;
}

}  // namespace

int main() {
  test_table_reader_dense();
  test_table_reader_sparse_and_invalid();
  test_hostile_specs_and_views();
  test_scene_slab_counts_fit_the_address_space();
  test_count_fits_with_32_bit_limits();
  test_scene_reader();
  test_scene_reader_rejects();
  test_scene_reader_paragraphs();
  test_scene_reader_commands();
  {
    SceneFixture fx;
    fx.top_layer_states[1] = NVE_TOP_LAYER_STATE_HIDDEN;
    fx.top_layer_states[2] = NVE_TOP_LAYER_STATE_HOISTED;
    const NveOverlayItem good{
        nve::host::make_node_id(2u, 0u),
        40.0f,
        50.0f,
        240.0f,
        120.0f,
        static_cast<uint16_t>(NVE_OVERLAY_FLAG_MODAL | NVE_OVERLAY_FLAG_BACKDROP_SCRIM |
                              NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE),
        NVE_OVERLAY_LAYER_MODAL,
        0u,
        0x8C2A170Fu,  // rgba(15, 23, 42, 140) little-endian RGBA8888
    };
    NveSceneView v = fx.view();
    v.overlay_count = 1u;
    v.overlays = &good;
    SceneError err = SceneError::NullView;
    const auto scene = SceneReader::open(&v, kSchema, &err);
    CHECK(scene.has_value() && err == SceneError::None);
    if (scene) {
      CHECK(scene->overlays().size() == 1u);
      const NveOverlayItem* found = scene->find_overlay(good.node_id);
      CHECK(found != nullptr && found->x == 40.0f && found->width == 240.0f);
      CHECK(found != nullptr && found->backdrop_color == 0x8C2A170Fu);
      CHECK(found != nullptr && SceneReader::is_modal(*found) && SceneReader::close_on_escape(*found));
      CHECK(scene->find_overlay(0xDEADu) == nullptr);
      CHECK(scene->top_layer_state(good.node_id) == NVE_TOP_LAYER_STATE_HOISTED);
      CHECK(scene->top_layer_state(nve::host::make_node_id(1u, 0u)) == NVE_TOP_LAYER_STATE_HIDDEN);
      CHECK(scene->top_layer_state(nve::host::make_node_id(0u, 0u)) == NVE_TOP_LAYER_STATE_NONE);
      CHECK(scene->top_layer_state(nve::host::make_node_id(2u, 9u)) == NVE_TOP_LAYER_STATE_NONE);  // stale gen
      CHECK(scene->top_layer_state(nve::host::make_node_id(99u, 0u)) == NVE_TOP_LAYER_STATE_NONE);
    }
    // `top_layer_states`: NULL slab, out-of-range state, overlay item not hoisted.
    {
      NveSceneView bv = v;
      bv.top_layer_states = nullptr;
      CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
    }
    {
      SceneFixture bad_fx = fx;
      bad_fx.top_layer_states[0] = NVE_TOP_LAYER_STATE_HIDDEN + 1u;
      NveSceneView bv = bad_fx.view();
      CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidTopLayerState);
      bad_fx.top_layer_states[0] = NVE_TOP_LAYER_STATE_NONE;
      bad_fx.top_layer_states[2] = NVE_TOP_LAYER_STATE_HIDDEN;
      bv = bad_fx.view();
      bv.overlay_count = 1u;
      bv.overlays = &good;
      CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidTopLayerState);
    }
    // NULL / misaligned / dead node / wrong gen / NaN / negative extent / bad layer / bad flags / bad pad
    {
      NveSceneView bv = v;
      bv.overlays = nullptr;
      CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
    }
    {
      alignas(NveOverlayItem) uint8_t buf[sizeof(NveOverlayItem) + 4u]{};
      NveSceneView bv = v;
      bv.overlays = reinterpret_cast<const NveOverlayItem*>(buf + 1u);
      CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::MisalignedSlab);
    }
    const auto reject_item = [&](NveOverlayItem bad) {
      NveSceneView bv = v;
      bv.overlays = &bad;
      CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidOverlay);
    };
    NveOverlayItem bad = good;
    bad.node_id = 0u;
    reject_item(bad);
    bad = good;
    bad.node_id = nve::host::make_node_id(3u, 0u);  // dead slot
    reject_item(bad);
    bad = good;
    bad.node_id = nve::host::make_node_id(2u, 4u);  // wrong gen
    reject_item(bad);
    bad = good;
    bad.x = NAN;
    reject_item(bad);
    bad = good;
    bad.width = -1.0f;
    reject_item(bad);
    bad = good;
    bad.layer = NVE_OVERLAY_LAYER_MAX + 1u;
    reject_item(bad);
    bad = good;
    bad.flags = 0x80u;
    reject_item(bad);
    bad = good;
    bad.flags = static_cast<uint16_t>(NVE_OVERLAY_FLAG_MASK + 1u);  // first unknown bit
    reject_item(bad);
    bad = good;
    bad._pad = 1u;
    reject_item(bad);
  }
  test_scene_reader_and_session_mock();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_table_scene_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_table_scene_test: ok\n");
  return 0;
}
