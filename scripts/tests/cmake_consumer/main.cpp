// Clean-room zero-Rust C++20 consumer verifying `nativeview::host_cxx` ABI headers and
// `NvSceneView` / `SceneReader` symbols from an unpacked or installed NativeView SDK.
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <optional>
#include <string_view>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/scene_reader.hpp>
#include <nv/host/table_reader.hpp>

static_assert(NV_ABI_VERSION >= 1u, "NV_ABI_VERSION must be defined and >= 1");
static_assert(NV_ABI_MAGIC == 0x3230564Eu, "NV_ABI_MAGIC must match NV02");
static_assert(NV_RUNTIME_ABI_VERSION >= 1u, "NV_RUNTIME_ABI_VERSION must be defined and >= 1");
static_assert(NV_RUNTIME_SCHEMA_HASH != 0ULL, "NV_RUNTIME_SCHEMA_HASH must be non-zero");
static_assert(sizeof(NvSceneView) > 0, "NvSceneView must be a complete type");
static_assert(nv::host::Key64::of("nv.visual").value == NV_TABLE_VISUAL_KEY,
              "constexpr Key64 must agree with generated NV_TABLE_VISUAL_KEY");

int main() {
  std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_LAYOUT_DEFAULTS, sizeof(row));

  const NvTableView layout_table{
      static_cast<uint32_t>(NV_TABLE_LAYOUT_KEY & 0xFFFFFFFFu),
      static_cast<uint32_t>(NV_TABLE_LAYOUT_KEY >> 32),
      0u,
      NV_TABLE_LAYOUT_WORDS,
      1u,
      0u,
      0u,
      0u,
      0u,
      0u,
      row.data(),
      nullptr,
      nullptr,
      nullptr,
      nullptr,
      nullptr,
  };

  const std::array<NvNodeRow, 1> rows = {NvNodeRow{}};
  const std::array<NvLayoutRect, 1> rects = {NvLayoutRect{}};
  nv::host::SceneFactsTable facts{
      .top_layer_states = {NV_TOP_LAYER_STATE_NONE},
      .box_kinds = {NV_BOX_KIND_BOX},
  };

  const char text[] = "nativeview-sdk";
  NvSceneView scene_view{};
  scene_view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  scene_view.frame_id = 42u;
  scene_view.node_capacity = 1u;
  scene_view.rows = rows.data();
  scene_view.rects = rects.data();
  facts.bind(scene_view);
  scene_view.text_slab = reinterpret_cast<const uint8_t*>(text);
  scene_view.text_slab_len = sizeof(text) - 1u;
  scene_view.tables = &layout_table;
  scene_view.table_count = 1u;

  nv::host::SceneError err{};
  const auto scene = nv::host::SceneReader::open(
      &scene_view, nv::host::Key64{NV_RUNTIME_SCHEMA_HASH}, &err);
  if (!scene.has_value()) {
    std::fprintf(stderr, "SceneReader::open failed (err=%u)\n", static_cast<unsigned>(err));
    return 1;
  }

  if (scene->frame_id() != 42u || scene->node_capacity() != 1u || scene->table_count() != 1u) {
    std::fprintf(stderr, "unexpected scene metadata\n");
    return 1;
  }

  const auto text_view = scene->text(0u, sizeof(text) - 1u);
  if (!text_view.has_value() || *text_view != std::string_view("nativeview-sdk")) {
    std::fprintf(stderr, "unexpected text slab contents\n");
    return 1;
  }

  const auto layout = scene->find_table(nv::host::Key64{NV_TABLE_LAYOUT_KEY});
  if (!layout.has_value()) {
    std::fprintf(stderr, "missing layout table in NvSceneView\n");
    return 1;
  }

  if (layout->f32(0u, NV_TABLE_LAYOUT_FLEX_SHRINK) != std::optional<float>(1.0f)) {
    std::fprintf(stderr, "unexpected layout flex_shrink default\n");
    return 1;
  }

  std::printf("nv_cmake_consumer: ok (abi=%u runtime_abi=%u tables=%u)\n",
              static_cast<unsigned>(NV_ABI_VERSION),
              static_cast<unsigned>(NV_RUNTIME_ABI_VERSION),
              static_cast<unsigned>(NV_TABLE_COUNT));
  return 0;
}
