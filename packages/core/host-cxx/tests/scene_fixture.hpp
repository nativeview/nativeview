// Shared by the C++20 reader suites: a hand-built `NvSceneView` (3 live nodes, one dense
// `nv.visual` table, a UTF-8 text slab) and its table rows.
#pragma once

#include <bit>
#include <cstdint>
#include <string_view>
#include <vector>

#include "nv/host/scene_reader.hpp"

namespace nv::host::test_fixture {

constexpr Key64 kVisual = Key64::of("nv.visual");
constexpr Key64 kSchema = Key64{NV_RUNTIME_SCHEMA_HASH};

inline uint32_t f32_bits(float f) { return std::bit_cast<uint32_t>(f); }

inline std::vector<uint32_t> make_rows() {
  // Row 0: opacity 200, z -3, visible, width 50 %, color, label "hé" @0, scale 1.5
  // Row 1: opacity 0, z 2047, hidden, width auto, label "" @3, scale -0.0
  const uint32_t w0r0 = 200u | ((static_cast<uint32_t>(-3) & 0xFFFu) << 8) | (1u << 20);
  const uint32_t w0r1 = (2047u << 8);
  return {w0r0, f32_bits(50.0f) | 1u, 0x80402010u, 0u, 3u, f32_bits(1.5f),
          w0r1, 2u,                   0u,          3u, 0u, f32_bits(-0.0f)};
}

struct SceneFixture {
  std::vector<NvNodeRow> node_rows = make_node_rows();
  std::vector<NvLayoutRect> rects{{0.f, 0.f, 1.f, 1.f}, {1.f, 1.f, 2.f, 2.f}, {2.f, 2.f, 3.f, 3.f}};
  /// Scene facts; `view()` binds them (mutable: binding fills the entry table).
  mutable nv::host::SceneFactsTable facts{.top_layer_states = std::vector<uint8_t>(3, NV_TOP_LAYER_STATE_NONE),
                                           .box_kinds = std::vector<uint8_t>(3, NV_BOX_KIND_BOX),
                                           .focusable = {},
                                           .layout_direction = {}};
  std::string_view text = "h\xC3\xA9" "\xF0\x9F\x9A\x80";  // "hé" + rocket
  std::vector<uint32_t> children{2u, 3u};
  std::vector<uint32_t> dirty{0u, 2u};
  std::vector<uint32_t> removed{42u};
  std::vector<uint32_t> rows = make_rows();
  std::vector<NvTableView> tables{
      {kVisual.lo(), kVisual.hi(), 0u, 6u, 2u, 0u, 0u, 0u, 0u, 0u, rows.data(), nullptr, nullptr, nullptr, nullptr,
       nullptr}};

  static std::vector<NvNodeRow> make_node_rows() {
    std::vector<NvNodeRow> out(3);
    for (NvNodeRow& r : out) r = NvNodeRow{};
    for (NvNodeRow& r : out) r.flags = static_cast<uint8_t>(NV_NODE_ROW_FLAG_LIVE);
    out[0].child_off = 0u;
    out[0].child_len = 2u;
    out[1].child_off = 2u;
    out[2].child_off = 2u;
    return out;
  }

  NvSceneView view() const {
    NvSceneView v{};
    v.schema_hash = kSchema.value;
    v.frame_id = 7u;
    v.node_capacity = static_cast<uint32_t>(node_rows.size());
    v.rows = node_rows.data();
    v.rects = rects.data();
    facts.bind(v);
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

}  // namespace nv::host::test_fixture
