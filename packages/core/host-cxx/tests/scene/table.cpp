// C++20 suite: TableReader / SceneReader over views shaped exactly like the generated
// `NvTableView` / `NvSceneView` (layout locked here with the Rust `offset_of!` values).
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

#include "nv/generated/nv_jni_frame.generated.hpp"
#include "nv/host/retained_tree.hpp"
#include "nv/host/runtime_session.hpp"
#include "nv/host/scene_reader.hpp"
#include "nv/host/table_reader.hpp"
#include "../check.h"
#include "../scene_fixture.hpp"

namespace {

// Mirrors Rust `nativeview_abi::table::NvTableView`; its 64-bit layout is locked below.
struct TestTableView {
  uint32_t key_lo, key_hi, slot, words, row_count, dirty_count, detached_count, row_index_dir_len, row_index_page_count,
      _pad0;
  const uint32_t* rows;
  const uint32_t* owners;
  const uint32_t* dirty_owners;
  const uint32_t* detached_owners;
  const uint32_t* row_index_dir;
  const uint32_t* row_index_pages;
};

NV_STATIC_ASSERT(offsetof(TestTableView, dirty_count) == 20, "NvTableView.dirty_count @20");
NV_STATIC_ASSERT(offsetof(TestTableView, detached_count) == 24, "NvTableView.detached_count @24");
NV_STATIC_ASSERT(offsetof(TestTableView, row_index_page_count) == 32, "NvTableView.row_index_page_count @32");
NV_STATIC_ASSERT(offsetof(TestTableView, _pad0) == 36, "NvTableView._pad0 @36");
NV_STATIC_ASSERT(sizeof(void*) != 8 || sizeof(TestTableView) == 88, "NvTableView is 88 bytes on 64-bit");
NV_STATIC_ASSERT(sizeof(void*) != 4 || sizeof(TestTableView) == 64, "NvTableView is 64 bytes on 32-bit");
NV_STATIC_ASSERT(sizeof(TestTableView) == sizeof(NvTableView), "mirror matches the generated NvTableView");
NV_STATIC_ASSERT(sizeof(NvSurfaceMeasure) == 16, "NvSurfaceMeasure is 16 bytes");
NV_STATIC_ASSERT(offsetof(NvSurfaceMeasure, width) == 0, "NvSurfaceMeasure.width @0");
NV_STATIC_ASSERT(offsetof(NvSurfaceMeasure, height) == 4, "NvSurfaceMeasure.height @4");
NV_STATIC_ASSERT(offsetof(NvSurfaceMeasure, first_baseline) == 8, "NvSurfaceMeasure.first_baseline @8");
NV_STATIC_ASSERT(offsetof(NvSurfaceMeasure, last_baseline) == 12, "NvSurfaceMeasure.last_baseline @12");

using nv::host::field;
using nv::host::Key64;
using nv::host::LengthValue;
using nv::host::SceneError;
using nv::host::SceneReader;
using nv::host::TableReader;
using nv::host::test_fixture::f32_bits;
using nv::host::test_fixture::kSchema;
using nv::host::test_fixture::kVisual;
using nv::host::test_fixture::make_rows;
using nv::host::test_fixture::SceneFixture;

constexpr auto kOpacity = field(0, 0, 8, NV_FIELD_U32);
constexpr auto kZ = field(0, 8, 12, NV_FIELD_I32);
constexpr auto kVisible = field(0, 20, 1, NV_FIELD_BOOL);
constexpr auto kWidth = field(1, 0, 32, NV_FIELD_LENGTH);
constexpr auto kColor = field(2, 0, 32, NV_FIELD_COLOR);
constexpr auto kLabel = field(3, 0, 32, NV_FIELD_STR);
constexpr auto kScale = field(5, 0, 32, NV_FIELD_F32);

void test_table_reader_dense() {
  const std::vector<uint32_t> rows = make_rows();
  const std::array<uint32_t, 1> dirty = {0x01000001u};
  const std::array<uint32_t, 1> detached = {0x01000002u};
  const TestTableView view{kVisual.lo(), kVisual.hi(), 4u,      6u,         2u,       1u,         1u,      0u,
                           0u,           0u,           rows.data(), nullptr, dirty.data(), detached.data(), nullptr,
                           nullptr};
  const std::optional<TableReader> t = TableReader::from_view(view);
  CHECK(t.has_value());
  CHECK(t->key() == kVisual && t->slot() == 4u && t->words() == 6u && t->row_count() == 2u && !t->is_sparse());
  CHECK(t->u32(0, kOpacity) == 200u);
  CHECK(t->i32(0, kZ) == -3);
  CHECK(t->i32(1, kZ) == 2047);
  CHECK(t->boolean(0, kVisible) == true);
  CHECK(t->boolean(1, kVisible) == false);
  CHECK(t->length(0, kWidth) == (LengthValue{NV_LENGTH_PERCENT, 50.0f}));
  CHECK(t->length(1, kWidth)->unit == NV_LENGTH_AUTO);
  CHECK(t->color(0, kColor)->a() == 0x80 && t->color(0, kColor)->r() == 0x10);
  CHECK(t->str(0, kLabel) == (nv::host::StrSpan{0u, 3u}));
  CHECK(t->f32(0, kScale) == 1.5f);
  CHECK(t->dirty_owners().size() == 1u && t->dirty_owners()[0] == 0x01000001u);
  CHECK(t->detached_owners().size() == 1u && t->detached_owners()[0] == 0x01000002u);
  CHECK(t->owner(1) == 1u);
  CHECK(t->row_of(1) == 1u);
  CHECK(!t->row_of(2).has_value());
  // Out of range rows / words never read.
  CHECK(!t->u32(2, kOpacity).has_value());
  CHECK(!t->word(0, 6).has_value());
  CHECK(!t->str(0, field(5, 0, 32, NV_FIELD_STR)).has_value());  // second word past the row
  CHECK(t->row(9).empty() && t->row(1).size() == 6u);
}

void test_table_reader_sparse_and_invalid() {
  const std::vector<uint32_t> rows = make_rows();
  const std::array<uint32_t, 2> owners = {0x01000007u, 0x02000003u};
  // Paged row index (`row + 1`): node 7 -> row 0, node 3 -> row 1 in page 0; node 260 sits in
  // page 1 (directory slot 1) with a stale `row + 1` past `row_count`; directory slot 2 is
  // `NO_PAGE`, slot 3 names a page that does not exist.
  std::vector<uint32_t> pages(2u * NV_ROW_INDEX_PAGE_LEN, 0u);
  pages[7] = 1u;
  pages[3] = 2u;
  pages[NV_ROW_INDEX_PAGE_LEN + 4u] = 3u;
  const std::array<uint32_t, 4> dir = {0u, 1u, NV_ROW_INDEX_NO_PAGE, 9u};
  const TestTableView sparse{1u, 2u, 0u, 6u, 2u, 0u, 0u, 4u, 2u, 0u, rows.data(), owners.data(), nullptr, nullptr,
                             dir.data(), pages.data()};
  const std::optional<TableReader> t = TableReader::from_view(sparse);
  CHECK(t.has_value() && t->is_sparse());
  CHECK(t->row_of_node(7u) == 0u);
  CHECK(t->row_of_node(3u) == 1u);
  CHECK(!t->row_of_node(4u).has_value());                            // no row
  CHECK(!t->row_of_node(NV_ROW_INDEX_PAGE_LEN + 4u).has_value());   // row + 1 past row_count
  CHECK(!t->row_of_node(2u * NV_ROW_INDEX_PAGE_LEN).has_value());   // NO_PAGE
  CHECK(!t->row_of_node(3u * NV_ROW_INDEX_PAGE_LEN).has_value());   // page out of range
  CHECK(!t->row_of_node(4u * NV_ROW_INDEX_PAGE_LEN).has_value());   // past the directory
  CHECK(!t->row_of_node(0xFFFFFFFFu).has_value());
  CHECK(t->row_of(0x02000003u) == 1u);
  CHECK(!t->row_of(0x03000003u).has_value());  // same slot, other generation
  CHECK(!t->row_of(1u).has_value());
  CHECK(t->owner(0) == 0x01000007u);
  // Null index spans with non-zero counts are rejected before a span is formed.
  const TestTableView null_dir{1u, 2u, 0u, 6u, 2u, 0u, 0u, 4u, 2u, 0u, rows.data(), owners.data(), nullptr, nullptr,
                               nullptr, pages.data()};
  CHECK(!TableReader::from_view(null_dir).has_value());
  const TestTableView null_pages{1u, 2u, 0u, 6u, 2u, 0u, 0u, 4u, 2u, 0u, rows.data(), owners.data(), nullptr, nullptr,
                                 dir.data(), nullptr};
  CHECK(!TableReader::from_view(null_pages).has_value());
  // A sparse table with rows but no row index (or less than one page) is rejected, never read as
  // "no rows"; one without rows needs none.
  const TestTableView no_index{1u, 2u, 0u, 6u, 2u, 0u, 0u, 0u, 0u, 0u, rows.data(), owners.data(), nullptr, nullptr,
                               nullptr, nullptr};
  CHECK(!TableReader::from_view(no_index).has_value());
  CHECK(!TableReader::make(kVisual, 0u, 6u, 2u, rows, owners, {}, {}, dir, std::span(pages).first(10u)).has_value());
  const TestTableView no_dir{1u, 2u, 0u, 6u, 2u, 0u, 0u, 0u, 2u, 0u, rows.data(), owners.data(), nullptr, nullptr,
                             nullptr, pages.data()};
  CHECK(!TableReader::from_view(no_dir).has_value());
  const TestTableView empty_sparse{1u, 2u, 0u, 6u, 0u, 0u, 0u, 0u, 0u, 0u, rows.data(), owners.data(), nullptr, nullptr,
                                   nullptr, nullptr};
  CHECK(TableReader::from_view(empty_sparse).has_value());

  const TestTableView null_rows{1u, 2u, 0u, 6u, 2u, 0u, 0u, 0u, 0u, 0u, nullptr, nullptr, nullptr, nullptr, nullptr,
                                nullptr};
  CHECK(!TableReader::from_view(null_rows).has_value());
  const TestTableView null_dirty{1u, 2u, 0u, 6u, 2u, 3u, 0u, 0u, 0u, 0u, rows.data(), nullptr, nullptr, nullptr,
                                 nullptr, nullptr};
  CHECK(!TableReader::from_view(null_dirty).has_value());
  const TestTableView null_detached{1u, 2u, 0u, 6u, 2u, 0u, 2u, 0u, 0u, 0u, rows.data(), nullptr, nullptr, nullptr,
                                    nullptr, nullptr};
  CHECK(!TableReader::from_view(null_detached).has_value());
  const TestTableView too_wide{1u, 2u, 0u, 33u, 0u, 0u, 0u, 0u, 0u, 0u, nullptr, nullptr, nullptr, nullptr, nullptr,
                               nullptr};
  CHECK(!TableReader::from_view(too_wide).has_value());
  const TestTableView zero_words{1u, 2u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, nullptr, nullptr, nullptr, nullptr, nullptr,
                                 nullptr};
  CHECK(!TableReader::from_view(zero_words).has_value());
  CHECK(!TableReader::make(kVisual, 0u, 6u, 3u, rows, {}, {}).has_value());  // 2 rows supplied
}

void test_hostile_specs_and_views() {
  const std::vector<uint32_t> rows = make_rows();
  const auto t = TableReader::make(kVisual, 0u, 6u, 2u, rows, {}, {});
  CHECK(t.has_value());
  // Raw C specs bypass `field()`: every malformed one reads as nullopt, never a UB shift (UBSan).
  const NvFieldSpec bad[] = {
      {0, 0, 0, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {0, 0, 33, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {0, 31, 2, NV_FIELD_I32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {0, 255, 255, NV_FIELD_I32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {40, 0, 32, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {6, 0, 32, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {5, 0, 32, NV_FIELD_STR, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {5, 0, 32, NV_FIELD_U64, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {0, 0, 32, 99, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0},
      {0, 0, 1, NV_FIELD_F32, NV_OPT_WIDE_BIT, 6, NV_NO_EXPLICIT_BIT, 0},
  };
  for (const NvFieldSpec& f : bad) {
    CHECK(!t->bits(0, f).has_value());
    CHECK(!t->i32(0, f).has_value());
    CHECK(!t->f32(0, f).has_value());
    CHECK(!t->u64(0, f).has_value());
    CHECK(!t->str(0, f).has_value());
  }
  // `str()` only reads `Str` specs that fit the row (a U32 spec at word 3 is not a string).
  CHECK(!t->str(0, NvFieldSpec{3, 0, 32, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0})
             .has_value());
  CHECK(t->str(0, kLabel).has_value());
  // Optional, 64-bit, GridLine, explicit-bit, and EventSet reads.
  constexpr auto kOptBool = field(0, 0, 2, NV_FIELD_ENUM, NV_OPT_PLUS_ONE);
  constexpr auto kOptI16 = field(0, 2, 17, NV_FIELD_I32, NV_OPT_BIT0_PRESENT);
  constexpr auto kOptWideF = field(0, 19, 1, NV_FIELD_F32, NV_OPT_WIDE_BIT, 1);
  constexpr auto kWideF64 = field(2, 0, 32, NV_FIELD_F64);
  constexpr auto kGrid = field(4, 0, 16, NV_FIELD_GRID_LINE);
  constexpr auto kOptGrid = field(4, 16, 16, NV_FIELD_GRID_LINE, NV_OPT_TAG_XOR);
  const uint64_t f64_bits = std::bit_cast<uint64_t>(3.25);
  const uint32_t gl_bits = nv_grid_line_encode(NvGridLine{NV_GRID_LINE_SPAN, 0, 4u});
  const uint32_t w0 = 2u | (((static_cast<uint32_t>(-12) & 0xFFFFu) << 1u | 1u) << 2u) | (1u << 19u);
  const std::array<uint32_t, 5> ext_row = {w0, f32_bits(9.5f), static_cast<uint32_t>(f64_bits),
                                           static_cast<uint32_t>(f64_bits >> 32u),
                                           gl_bits | ((gl_bits ^ NV_GRID_LINE_TAG_NICHE) << 16u)};
  const auto ext = TableReader::make(kVisual, 1u, 5u, 1u, ext_row, {}, {});
  CHECK(ext.has_value());
  CHECK(ext->boolean(0, kOptBool) == true && ext->i32(0, kOptI16) == -12 && ext->f32(0, kOptWideF) == 9.5f);
  CHECK(ext->f64(0, kWideF64) == 3.25 && ext->u64(0, kWideF64) == f64_bits);
  CHECK(ext->grid_line(0, kGrid) == (nv::host::GridLineValue{NV_GRID_LINE_SPAN, 0, 4u}));
  CHECK(ext->grid_line(0, kOptGrid) == (nv::host::GridLineValue{NV_GRID_LINE_SPAN, 0, 4u}));
  const std::array<uint32_t, 5> empty_row{};
  const auto ext0 = TableReader::make(kVisual, 1u, 5u, 1u, empty_row, {}, {});
  CHECK(!ext0->boolean(0, kOptBool).has_value() && !ext0->i32(0, kOptI16).has_value() &&
        !ext0->f32(0, kOptWideF).has_value() && !ext0->grid_line(0, kOptGrid).has_value());
  // Hostile word counts are rejected before any span is formed (64-bit overflow / 32-bit hosts).
  const TestTableView huge{1u, 2u, 0u, 0x80000001u, 0xFFFFFFFFu, 0u, 0u, 0u, 0u, 0u, rows.data(), nullptr, nullptr,
                           nullptr, nullptr, nullptr};
  CHECK(!TableReader::from_view(huge).has_value());
  const TestTableView max_rows{1u, 2u, 0u, 32u, 0xFFFFFFFFu, 0xFFFFFFFFu, 0u, 0u, 0u, 0u, rows.data(), nullptr,
                               rows.data(), nullptr, nullptr, nullptr};
  if constexpr (sizeof(void*) == 4) CHECK(!TableReader::from_view(max_rows).has_value());
}


void test_scene_reader() {
  const SceneFixture fx;
  const NvSceneView view = fx.view();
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
  scene->for_each_dirty([&](uint32_t index, const NvNodeRow& n, const NvLayoutRect& r) {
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
  const NvSceneView bom_view = bom.view();
  const auto bom_scene = SceneReader::open(&bom_view, kSchema);
  CHECK(bom_scene.has_value() && bom_scene->text(0, 7) == "\xEF\xBB\xBF\xEF\xBB\xBFx");
  CHECK(bom_scene->text(0, 3) == "\xEF\xBB\xBF");
}

void test_scene_reader_rejects() {
  SceneFixture fx;
  SceneError err = SceneError::None;
  CHECK(!SceneReader::open(nullptr, kSchema, &err) && err == SceneError::NullView);

  NvSceneView v = fx.view();
  CHECK(!SceneReader::open(&v, Key64{kSchema.value ^ 1u}, &err) && err == SceneError::SchemaMismatch);

  v = fx.view();
  v.children_slab = nullptr;
  CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::NullSlab);

  v = fx.view();
  v.node_capacity = 0;
  v.rows = nullptr;  // null with zero count is fine
  v.rects = nullptr;
  v.dirty_count = 0;
  nv::host::SceneFactsTable no_nodes{};  // per-node facts follow the capacity
  no_nodes.bind(v);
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
    std::vector<NvTableView> bad = fx.tables;
    bad[0].slot = slot;
    v = fx.view();
    v.tables = bad.data();
    CHECK(!SceneReader::open(&v, kSchema, &err) && err == SceneError::InvalidTable);
  }
  std::vector<NvTableView> twice{fx.tables[0], fx.tables[0]};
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
  fx.node_rows[2].flags = static_cast<uint8_t>(NV_NODE_ROW_FLAG_LIVE | NV_NODE_ROW_FLAG_INLINE);
  const std::string_view para_text = "h\xC3\xA9 world";  // "hé world" (9 bytes: "hé"=3, " world"=6)
  const std::string_view font_slab = "Inter,h\xC3\xA9";   // "Inter" @0..5, "hé" @6..9
  fx.text = font_slab;
  const std::array<uint32_t, 3> n2p = {NV_PARAGRAPH_NONE, 0u, NV_PARAGRAPH_NONE};
  NvTextRun r0 = nv::host::make_text_run(0u, 3u, 16.0f, 400u);
  r0.node_id = (2u << 24u) | 1u;
  r0.font_family = 77u;
  NvTextRun r1 = nv::host::make_text_run(3u, 6u, 20.0f, 700u);
  r1.node_id = (1u << 24u) | 2u;
  r1.color = 0xFF0000FFu;
  const std::array<NvTextRun, 2> runs = {r0, r1};
  NvParagraphSpan span{};
  span.owner_node_id = (2u << 24u) | 1u;
  span.text_off = 0u;
  span.text_len = static_cast<uint32_t>(para_text.size());
  span.run_off = 0u;
  span.run_len = 2u;
  span.flags = 0u;  // uses `paragraph_text`

  NvSceneView v = fx.view();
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
  const NvParagraphSpan* got = scene->paragraph_of(1u);
  CHECK(got != nullptr && scene->paragraph_text_of(*got) == para_text);
  const auto pv = scene->paragraph_view(1u);
  CHECK(pv.has_value() && pv->run_count == 2u);
  CHECK(nv::host::run_text_view(*pv, pv->runs[0]) == "h\xC3\xA9");
  CHECK(nv::host::run_text_view(*pv, pv->runs[1]) == " world");
  CHECK(pv->runs[0].font_family == 77u);
  CHECK(pv->runs[1].font_family == 0u);

  // Dead or wrong-owner node slot returns nullptr from paragraph_of().
  {
    NvParagraphSpan wrong_owner = span;
    wrong_owner.owner_node_id = (9u << 24u) | 1u;
    NvSceneView bv = v;
    bv.paragraphs = &wrong_owner;
    const auto bs = SceneReader::open(&bv, kSchema, &err);
    CHECK(bs.has_value() && bs->paragraph_of(1u) == nullptr);
  }

  // Malformed paragraph slabs MUST be rejected at ingress.
  const std::array<uint32_t, 3> bad_n2p = {NV_PARAGRAPH_NONE, 1u, NV_PARAGRAPH_NONE};
  {
    NvSceneView bv = v;
    bv.node_to_paragraph = bad_n2p.data();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    NvParagraphSpan bad_span = span;
    bad_span.text_len = 99u;
    NvSceneView bv = v;
    bv.paragraphs = &bad_span;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    NvParagraphSpan mid_utf8 = span;
    mid_utf8.text_off = 2u;  // splits "é"
    mid_utf8.text_len = 1u;
    NvTextRun r = nv::host::make_text_run(0u, 1u, 16.0f);
    NvSceneView bv = v;
    bv.paragraphs = &mid_utf8;
    bv.paragraph_runs = &r;
    bv.paragraph_run_count = 1u;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    std::array<NvTextRun, 2> gapped = runs;
    gapped[1].text_off = 4u;  // gap at byte 3
    gapped[1].text_len = 5u;
    NvSceneView bv = v;
    bv.paragraph_runs = gapped.data();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    std::array<NvTextRun, 2> split_run = runs;
    split_run[0].text_len = 2u;  // splits "é"
    split_run[1].text_off = 2u;
    split_run[1].text_len = 7u;
    NvSceneView bv = v;
    bv.paragraph_runs = split_run.data();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
  {
    NvParagraphSpan empty_with_runs = span;
    empty_with_runs.text_len = 0u;
    NvSceneView bv = v;
    bv.paragraphs = &empty_with_runs;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidParagraph);
  }
}

void test_count_fits_with_32_bit_limits() {
  // The address-space guard is parameterized, so this 64-bit run exercises 32-bit limits directly.
  constexpr uint64_t kPtrdiff32 = 0x7FFFFFFFu;  // PTRDIFF_MAX on a 32-bit host
  static_assert(nv::host::count_fits(0x1FFFFFFFu, 4u, kPtrdiff32));
  static_assert(!nv::host::count_fits(0x20000000u, 4u, kPtrdiff32));
  static_assert(!nv::host::count_fits(0xFFFFFFFFu, 4u, kPtrdiff32));  // u32::MAX dirty rows
  static_assert(!nv::host::count_fits(0xFFFFFFFFu, 64u, kPtrdiff32));  // u32::MAX 64-byte nodes
  static_assert(nv::host::count_fits(0x1FFFFFFu, 64u, kPtrdiff32));
  static_assert(!nv::host::count_fits(1u, 0u, kPtrdiff32));  // zero-size elements are refused
  static_assert(nv::host::count_fits(0u, 64u, 0u));
  static_assert(!nv::host::count_fits(32ull * 0xFFFFFFFFu, 4u, kPtrdiff32));  // max table rows x 32 words
  static_assert(nv::host::count_fits(32ull * 0xFFFFFFFFu, 4u, static_cast<uint64_t>(INT64_MAX)));
  CHECK(nv::host::count_fits_host(0xFFFFFFFFu, 4u) == (sizeof(void*) == 8));
}

void test_scene_slab_counts_fit_the_address_space() {
  // A slab of u32::MAX records exceeds PTRDIFF_MAX on 32-bit hosts and must be rejected before a
  // span is formed; on 64-bit hosts the same count is representable (the children slab is never
  // read at open).
  SceneFixture fx;
  NvSceneView v = fx.view();
  v.children_slab_len = 0xFFFFFFFFu;
  SceneError err = SceneError::None;
  const bool opened = SceneReader::open(&v, kSchema, &err).has_value();
  if constexpr (sizeof(void*) == 4) {
    CHECK(!opened && err == SceneError::NullSlab);
  } else {
    CHECK(opened);  // representable; no read happens at open
  }
}

void test_table_count_transitions_and_compact_jni_frame_bounds() {
  namespace jf = nv::jni_frame;
  CHECK(jf::header_len(0u) == jf::H_TABLES);
  CHECK(jf::slabs_len(0u) == jf::S_TABLES);
  CHECK(jf::header_len(jf::MAX_TABLES) == jf::HEADER_LEN);
  CHECK(jf::slabs_len(jf::MAX_TABLES) == jf::SLABS_LEN);

  // Exercise `table_count` transitions `0 -> 2 -> 1 -> 2` through `SceneReader::open`.
  SceneFixture fx;
  const std::vector<uint32_t> rows2 = make_rows();
  const std::array<uint32_t, 1> dirty1 = {1u};
  const std::array<uint32_t, 1> detached1 = {2u};
  const std::array<NvTableView, 2> two_tables = {
      fx.tables[0],
      NvTableView{Key64::of("nv.test.second").lo(), Key64::of("nv.test.second").hi(), 7u, 6u, 2u, 1u, 1u, 0u, 0u,
                   0u, rows2.data(), nullptr, dirty1.data(), detached1.data(), nullptr, nullptr},
  };
  for (const uint32_t count : {0u, 2u, 1u, 2u}) {
    NvSceneView v = fx.view();
    v.table_count = count;
    v.tables = count == 0u ? nullptr : two_tables.data();
    SceneError err = SceneError::None;
    const auto r = SceneReader::open(&v, kSchema, &err);
    CHECK(r.has_value() && err == SceneError::None);
    if (!r) continue;
    CHECK(r->table_count() == count);
    CHECK(jf::header_len(count) == jf::H_TABLES + count * jf::TABLE_HEADER_STRIDE);
    CHECK(jf::slabs_len(count) == jf::S_TABLES + count * jf::TABLE_SLAB_STRIDE);
    if (count == 2u) {
      const auto second = r->find_table(Key64::of("nv.test.second"));
      CHECK(second.has_value());
      if (second) {
        CHECK(second->dirty_owners().size() == 1u && second->dirty_owners()[0] == 1u);
        CHECK(second->detached_owners().size() == 1u && second->detached_owners()[0] == 2u);
      }
    } else {
      CHECK(!r->find_table(Key64::of("nv.test.second")).has_value());
    }
  }
}

}  // namespace

int main() {
  test_table_reader_dense();
  test_table_reader_sparse_and_invalid();
  test_hostile_specs_and_views();
  test_scene_slab_counts_fit_the_address_space();
  test_count_fits_with_32_bit_limits();
  test_table_count_transitions_and_compact_jni_frame_bounds();
  test_scene_reader();
  test_scene_reader_rejects();
  test_scene_reader_paragraphs();
  // `NvParamOverride` validation, O(log N) lookup, and `ParamOverrideTracker` diffing.
  {
    SceneFixture fx;
    const uint64_t k1 = Key64::of("alpha").value;
    const uint64_t k2 = Key64::of("beta").value;
    const uint64_t klo = std::min(k1, k2), khi = std::max(k1, k2);
    const uint32_t n1 = 0x01000001u, n2 = 0x01000002u;
    int32_t iv = -17;
    float iv_f = 0.0f;
    std::memcpy(&iv_f, &iv, sizeof(iv));
    const std::array<NvParamOverride, 3> ovs = {{
        NvParamOverride{n1, NV_PARAM_OVERRIDE_F32, klo, {0.5f, 0.0f, 0.0f, 0.0f}},
        NvParamOverride{n1, NV_PARAM_OVERRIDE_I32, khi, {iv_f, 0.0f, 0.0f, 0.0f}},
        NvParamOverride{n2, NV_PARAM_OVERRIDE_VEC2, klo, {1.0f, 2.0f, 0.0f, 0.0f}},
    }};
    NvSceneView v = fx.view();
    v.param_override_count = static_cast<uint32_t>(ovs.size());
    v.param_overrides = ovs.data();
    SceneError err = SceneError::None;
    const auto r = SceneReader::open(&v, kSchema, &err);
    CHECK(r.has_value() && err == SceneError::None);
    if (r) {
      CHECK(r->param_overrides().size() == 3u);
      const auto r1 = r->param_overrides_of(n1);
      CHECK(r1.size() == 2u && r1[0].key == klo && r1[0].values[0] == 0.5f && r1[1].key == khi);
      int32_t got_i = 0;
      std::memcpy(&got_i, &r1[1].values[0], sizeof(got_i));
      CHECK(got_i == -17);
      CHECK(r->param_overrides_of(n2).size() == 1u);
      CHECK(r->param_overrides_of(0x01000009u).empty());
    }
    // Reject invalid kind, duplicate (node, key), unsorted order, and null slab.
    std::array<NvParamOverride, 2> bad_kind = {ovs[0], ovs[1]};
    bad_kind[1].kind = NV_PARAM_OVERRIDE_KIND_MAX + 1u;
    v.param_override_count = 2u; v.param_overrides = bad_kind.data();
    CHECK(!SceneReader::open(&v, kSchema, &err).has_value() && err == SceneError::InvalidParamOverride);
    std::array<NvParamOverride, 2> bad_dup = {ovs[0], ovs[0]};
    v.param_overrides = bad_dup.data();
    CHECK(!SceneReader::open(&v, kSchema, &err).has_value() && err == SceneError::InvalidParamOverride);
    std::array<NvParamOverride, 2> bad_order = {ovs[2], ovs[0]};
    v.param_overrides = bad_order.data();
    CHECK(!SceneReader::open(&v, kSchema, &err).has_value() && err == SceneError::InvalidParamOverride);
    v.param_overrides = nullptr;
    CHECK(!SceneReader::open(&v, kSchema, &err).has_value() && err == SceneError::NullSlab);

    // ParamOverrideTracker: appear -> unchanged -> mutate -> clear -> epoch reset.
    nv::host::ParamOverrideTracker tr;
    std::vector<uint32_t> changed;
    tr.diff_changed_nodes(1u, {}, true, [&](uint32_t id) { changed.push_back(id); });
    CHECK(changed.empty());
    tr.diff_changed_nodes(1u, ovs, false, [&](uint32_t id) { changed.push_back(id); });
    CHECK((changed == std::vector<uint32_t>{n1, n2}));
    changed.clear();
    tr.diff_changed_nodes(1u, ovs, false, [&](uint32_t id) { changed.push_back(id); });
    CHECK(changed.empty());
    auto ovs2 = ovs;
    ovs2[2].values[1] = 3.0f;
    tr.diff_changed_nodes(1u, ovs2, false, [&](uint32_t id) { changed.push_back(id); });
    CHECK((changed == std::vector<uint32_t>{n2}));
    changed.clear();
    tr.diff_changed_nodes(1u, {}, false, [&](uint32_t id) { changed.push_back(id); });
    CHECK((changed == std::vector<uint32_t>{n1, n2}));

    // RetainedTree param-dirty dispatch: prepare_batch fires on appear, change, and clear even with 0 table dirty_owners!
    struct ParamPrepAdapter {
      using Handle = int;
      uint8_t watched_slot = 0u;
      std::vector<std::vector<uint32_t>> prep_calls;
      uint32_t tag(const nv::host::NodeData&) const noexcept { return 0u; }
      Handle create(const nv::host::NodeData&) { return 1; }
      void update(Handle&, const nv::host::NodeData&) {}
      void update_root(const nv::host::NodeData&) {}
      void destroy(uint32_t, Handle&) {}
      void set_children(const nv::host::NodeGeometry&, Handle*, std::span<Handle* const>) {}
      bool wants_table_prepare(uint8_t slot) const noexcept { return slot == watched_slot; }
      void prepare_batch(const SceneReader&, const nv::host::SceneTables&, const TableReader&,
                         std::span<const uint32_t> dirty, std::span<const uint32_t>,
                         std::span<const uint32_t>, nv::host::ResourceBinder&) {
        prep_calls.emplace_back(dirty.begin(), dirty.end());
      }
    };
    nv::host::RetainedTree<ParamPrepAdapter> tree;
    nv::host::SceneTables st;
    ParamPrepAdapter ad;
    ad.watched_slot = static_cast<uint8_t>(fx.tables[0].slot);
    fx.node_rows[2].table_set[0] = uint32_t{1} << ad.watched_slot;
    fx.tables[0].dirty_count = 0u;
    fx.tables[0].dirty_owners = nullptr;
    const uint32_t node2_id = 2u;
    const auto sync_frame = [&](uint64_t fid, std::span<const NvParamOverride> p) {
      NvSceneView fv = fx.view();
      fv.frame_id = fid;
      fv.dirty_count = fid == 1u ? fv.dirty_count : 0u;
      fv.dirty_indices = fid == 1u ? fv.dirty_indices : nullptr;
      fv.moved_count = 0u; fv.moved_indices = nullptr;
      fv.removed_count = 0u; fv.removed_ids = nullptr;
      fv.param_override_count = static_cast<uint32_t>(p.size());
      fv.param_overrides = p.empty() ? nullptr : p.data();
      const auto sr = SceneReader::open(&fv, kSchema);
      CHECK(sr.has_value());
      if (sr) (void)tree.sync(*sr, st, ad);
    };
    sync_frame(1u, {});  // Frame 1: full sync
    ad.prep_calls.clear();
    const std::array<NvParamOverride, 1> p_a = {NvParamOverride{node2_id, NV_PARAM_OVERRIDE_F32, klo, {0.25f, 0, 0, 0}}};
    sync_frame(2u, p_a);  // Frame 2: param appears -> prepare_batch fires for node2_id
    CHECK(ad.prep_calls.size() == 1u && ad.prep_calls[0] == std::vector<uint32_t>{node2_id});
    ad.prep_calls.clear();
    sync_frame(3u, p_a);  // Frame 3: unchanged -> prepare_batch skipped
    CHECK(ad.prep_calls.empty());
    const std::array<NvParamOverride, 1> p_b = {NvParamOverride{node2_id, NV_PARAM_OVERRIDE_F32, klo, {0.75f, 0, 0, 0}}};
    sync_frame(4u, p_b);  // Frame 4: mutated -> prepare_batch fires
    CHECK(ad.prep_calls.size() == 1u && ad.prep_calls[0] == std::vector<uint32_t>{node2_id});
    ad.prep_calls.clear();
    sync_frame(5u, {});  // Frame 5: cleared -> prepare_batch fires
    CHECK(ad.prep_calls.size() == 1u && ad.prep_calls[0] == std::vector<uint32_t>{node2_id});
  }
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_table_scene_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_table_scene_test: ok\n");
  return 0;
}
