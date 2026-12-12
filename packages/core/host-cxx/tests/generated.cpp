// C++20 suite over the *generated* `nv_abi.generated.h` / `nv_tables.generated.h`: the static
// readers must work on the real generated structs, and every generated table key and field spec
// must agree with this package's own XXH64 and field validation (checked at compile time).
#include <array>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <vector>
#include <string_view>

#include "check.h"
#include "nv/generated/nv_abi.generated.h"
#include "nv/generated/nv_tables.generated.h"
#include "nv/host/scene_reader.hpp"
#include "nv/host/table_reader.hpp"
#include "nv/host/value_tree.hpp"

namespace {

using nv::host::Key64;
using nv::host::SceneReader;
using nv::host::TableReader;

// Every key is `xxh64(name)`, recomputed here by the static constexpr XXH64.
#define NV_CHECK_KEY(IDENT, NAME)                                                   \
  static_assert(Key64::of(NAME).value == NV_TABLE_##IDENT##_KEY, NAME " key");     \
  static_assert(std::string_view(NV_TABLE_##IDENT##_NAME) == NAME, NAME " name");
NV_TABLE_LIST(NV_CHECK_KEY)
#undef NV_CHECK_KEY

// Every field spec is valid and fits its row (`Str` needs its second word).
#define NV_CHECK_FIELD(TABLE, FIELD) \
  static_assert(nv_field_fits(NV_TABLE_##TABLE##_##FIELD, NV_TABLE_##TABLE##_WORDS), #TABLE "." #FIELD);
#define NV_CHECK_TABLE_FIELDS(IDENT, NAME) NV_TABLE_##IDENT##_FIELD_LIST(NV_CHECK_FIELD)
NV_TABLE_LIST(NV_CHECK_TABLE_FIELDS)
#undef NV_CHECK_TABLE_FIELDS
#undef NV_CHECK_FIELD

#define NV_COUNT_TABLE(IDENT, NAME) +1
static_assert(0 NV_TABLE_LIST(NV_COUNT_TABLE) == NV_TABLE_COUNT);
#undef NV_COUNT_TABLE

static_assert(NV_TABLE_TYPOGRAPHY_INHERITED == 1);
static_assert(NV_TABLE_TYPOGRAPHY_COLOR.explicit_bit == 0u && NV_TABLE_TYPOGRAPHY_COLOR.inherits == 1u);
static_assert(NV_TABLE_INTERACTION_EVENTS_WORD == 0u);
static_assert(NV_TABLE_SCROLL_EVENTS_WORD == 0u && NV_TABLE_LAYOUT_EVENTS_WORD == 0u);
static_assert(NV_INTERACTION_EVENT_SET_PRESS == (1u << NV_INTERACTION_EVENT_PRESS));
static_assert(NV_INTERACTION_EVENT_SET_WHEEL == (1u << NV_INTERACTION_EVENT_WHEEL));
static_assert(NV_SCROLL_EVENT_SET_SCROLL == (1u << NV_SCROLL_EVENT_SCROLL));
static_assert(NV_SCROLL_EVENT_SET_SNAP == (1u << NV_SCROLL_EVENT_SNAP));
static_assert(NV_SCROLL_EVENT_SET_PREPARE == (1u << NV_SCROLL_EVENT_PREPARE));
static_assert(NV_LAYOUT_EVENT_SET_LAYOUT == (1u << NV_LAYOUT_EVENT_LAYOUT));
static_assert(NV_LAYOUT_EVENT_SET_RESIZE == (1u << NV_LAYOUT_EVENT_RESIZE));

void test_scene_over_generated_runtime_view() {
  std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_LAYOUT_DEFAULTS, sizeof row);
  const NvTableView table{static_cast<uint32_t>(NV_TABLE_LAYOUT_KEY & 0xFFFFFFFFu),
                           static_cast<uint32_t>(NV_TABLE_LAYOUT_KEY >> 32), 0u, NV_TABLE_LAYOUT_WORDS,
                           1u, 0u, 0u, 0u, 0u, 0u, row.data(), nullptr, nullptr, nullptr, nullptr, nullptr};
  const std::array<NvNodeRow, 1> rows = {NvNodeRow{}};
  const std::array<NvLayoutRect, 1> rects = {NvLayoutRect{}};
  nv::host::SceneFactsTable facts{.top_layer_states = {NV_TOP_LAYER_STATE_NONE}, .box_kinds = {NV_BOX_KIND_BOX}};
  const char text[] = "hi";
  NvSceneView view{};
  view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  view.frame_id = 7;
  view.node_capacity = 1;
  view.rows = rows.data();
  view.rects = rects.data();
  facts.bind(view);
  view.text_slab_len = 2;
  view.table_count = 1;
  view.text_slab = reinterpret_cast<const uint8_t*>(text);
  view.tables = &table;

  nv::host::SceneError err{};
  const auto scene = SceneReader::open(&view, Key64{NV_RUNTIME_SCHEMA_HASH}, &err);
  CHECK(scene.has_value());
  CHECK(scene->table_count() == 1u && scene->node_capacity() == 1u);
  CHECK(scene->row(0) != nullptr);
  CHECK(scene->text(0, 2) == std::optional<std::string_view>("hi"));
  CHECK(!SceneReader::open(&view, Key64{NV_CORE_ABI_SCHEMA_HASH}, &err).has_value());
  CHECK(err == nv::host::SceneError::SchemaMismatch);

  const std::optional<TableReader> layout = scene->find_table(Key64{NV_TABLE_LAYOUT_KEY});
  CHECK(layout.has_value());
  // `flex_shrink` (default 1.0) is the 13th word of the default row.
  CHECK(layout->f32(0, NV_TABLE_LAYOUT_FLEX_SHRINK) == std::optional<float>(1.0f));
  CHECK(!scene->find_table(Key64{NV_TABLE_VISUAL_KEY}).has_value());
}

// A generated two-word `Str` spec reads the `(offset, len)` span through the static reader.
void test_generated_str_field() {
  std::array<uint32_t, NV_TABLE_ACCESSIBILITY_WORDS> row{};
  row[NV_TABLE_ACCESSIBILITY_LABEL.word] = 5u;
  row[NV_TABLE_ACCESSIBILITY_LABEL.word + 1u] = 7u;
  const NvTableView view{static_cast<uint32_t>(NV_TABLE_ACCESSIBILITY_KEY & 0xFFFFFFFFu),
                          static_cast<uint32_t>(NV_TABLE_ACCESSIBILITY_KEY >> 32), 0u,
                          NV_TABLE_ACCESSIBILITY_WORDS, 1u, 0u, 0u, 0u, 0u, 0u, row.data(), nullptr, nullptr,
                          nullptr, nullptr, nullptr};
  const std::optional<TableReader> table = TableReader::from_view(view);
  CHECK(table.has_value());
  CHECK(table->str(0, NV_TABLE_ACCESSIBILITY_LABEL) == std::optional<nv::host::StrSpan>(nv::host::StrSpan{5u, 7u}));
}

}  // namespace

void test_value_tree_mirrors_the_dynamic_value() {
  // {"k": [1, "\xC3\xA9", null, true, 1.5, b"\xFF"]}
  nv::host::BinWriter w;
  const auto map = w.begin_map(1);
  w.write_map_key("k");
  const auto arr = w.begin_array(6);
  w.write_i64(1);
  w.write_str("\xC3\xA9");
  w.write_null();
  w.write_bool(true);
  w.write_f64(1.5);
  const uint8_t ff = 0xFF;
  w.write_bytes(std::span<const uint8_t>(&ff, 1));
  w.end(arr);
  w.end(map);
  const std::optional<nv::host::DynamicValue> v = nv::host::DynamicValue::from_bytes(w.bytes());
  CHECK(v.has_value());
  const nv::host::NvValueTree tree(*v);
  const NvValue& root = tree.root();
  CHECK(root.tag == NV_VAL_MAP && root.data.map_val.len == 1u);
  const NvMapEntry& e = root.data.map_val.ptr[0];
  CHECK(std::string_view(reinterpret_cast<const char*>(e.key.ptr), e.key.len) == "k");
  CHECK(e.value.tag == NV_VAL_ARRAY && e.value.data.array_val.len == 6u);
  const NvValue* items = e.value.data.array_val.ptr;
  CHECK(items[0].tag == NV_VAL_I64 && items[0].data.i64_val == 1);
  CHECK(items[1].tag == NV_VAL_STR && items[1].data.str_val.len == 2u);
  CHECK(items[2].tag == NV_VAL_NULL);
  CHECK(items[3].tag == NV_VAL_BOOL && items[3].data.bool_val == 1u);
  CHECK(items[4].tag == NV_VAL_F64 && items[4].data.f64_val == 1.5);
  CHECK(items[5].tag == NV_VAL_BYTES && items[5].data.bytes_val.len == 1u && items[5].data.bytes_val.ptr[0] == 0xFF);
  // Deep nesting keeps every container slice valid (children append while parents are open).
  nv::host::BinWriter deep;
  std::vector<nv::host::BinWriter::Mark> marks;
  for (int i = 0; i < 40; ++i) {
    marks.push_back(deep.begin_array(2));
    deep.write_i64(i);
  }
  deep.write_null();
  for (auto it = marks.rbegin(); it != marks.rend(); ++it) deep.end(*it);
  const std::optional<nv::host::DynamicValue> dv = nv::host::DynamicValue::from_bytes(deep.bytes());
  CHECK(dv.has_value());
  const nv::host::NvValueTree deep_tree(*dv);
  const NvValue* node = &deep_tree.root();
  for (int i = 0; i < 40; ++i) {
    CHECK(node->tag == NV_VAL_ARRAY && node->data.array_val.len == 2u);
    CHECK(node->data.array_val.ptr[0].data.i64_val == i);
    node = &node->data.array_val.ptr[1];
  }
  CHECK(node->tag == NV_VAL_NULL);
}

int main() {
  test_value_tree_mirrors_the_dynamic_value();
  test_scene_over_generated_runtime_view();
  test_generated_str_field();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_generated_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_generated_test: ok (%u tables)\n", NV_TABLE_COUNT);
  return 0;
}
