// Compact in-memory `NvSceneView` builder shared by `nv_blur_{cxx,gtk,qt,windows}` unit tests.
#pragma once

#include <nv/blur/nv_blur_tables.generated.h>
#include <nv/blur/spec.hpp>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/component_registry.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/host/table_word.h>

#include <array>
#include <bit>
#include <cstdint>
#include <map>
#include <optional>
#include <span>
#include <vector>

namespace nv::blur_test {

inline void set_field(uint32_t* row, NvFieldSpec f, uint32_t val, bool present = true) noexcept {
  if (f.explicit_bit != NV_NO_EXPLICIT_BIT && present) {
    row[0] |= (uint32_t{1} << f.explicit_bit);
  }
  uint32_t wb = 0u;
  uint32_t vw = 0u;
  (void)nv_field_opt_encode(f, present ? 1 : 0, val, &wb, &vw);
  const uint32_t mask = f.bits == 32u ? 0xFFFFFFFFu : ((uint32_t{1} << f.bits) - 1u);
  row[f.word] = (row[f.word] & ~(mask << f.shift)) | ((wb & mask) << f.shift);
  if (f.opt == static_cast<uint8_t>(NV_OPT_WIDE_BIT)) {
    row[f.val_word] = vw;
  }
}

struct BlurNodeSpec {
  uint32_t material_raw = NV_BLUR_MATERIAL_REGULAR;
  float intensity = 1.0f;
  std::optional<uint32_t> tint_rgba;
  float border_radius = 0.0f;
  uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
  float opacity = 1.0f;
  bool visible = true;
};

class BlurSceneFixture {
 public:
  BlurSceneFixture() {
    rows_.resize(2u);
    rows_[1].flags = NV_NODE_ROW_FLAG_LIVE;
  }

  uint32_t add_blur_node(const BlurNodeSpec& spec) {
    const uint32_t idx = static_cast<uint32_t>(rows_.size());
    NvNodeRow r{};
    r.parent = host::make_node_id(1u, 0u);
    r.flags = NV_NODE_ROW_FLAG_LIVE;
    rows_.push_back(r);
    set_blur_node(idx, spec);
    return host::make_node_id(idx, 0u);
  }

  void set_blur_node(uint32_t node_id_or_idx, const BlurNodeSpec& spec) {
    const uint32_t idx = host::node_index(node_id_or_idx);
    uint32_t* brow = edit_sparse(NV_TABLE_BLUR_SURFACE_DESC, idx);
    set_field(brow, NV_TABLE_BLUR_SURFACE_MATERIAL, spec.material_raw);
    set_field(brow, NV_TABLE_BLUR_SURFACE_INTENSITY, std::bit_cast<uint32_t>(spec.intensity));
    set_field(brow, NV_TABLE_BLUR_SURFACE_TINT, spec.tint_rgba.value_or(0u), spec.tint_rgba.has_value());

    uint32_t* vrow = edit_sparse(NV_TABLE_VISUAL_DESC, idx);
    set_field(vrow, NV_TABLE_VISUAL_BORDER_RADIUS, std::bit_cast<uint32_t>(spec.border_radius));
    set_field(vrow, NV_TABLE_VISUAL_CORNER_CURVE, spec.corner_curve);
    set_field(vrow, NV_TABLE_VISUAL_OPACITY, std::bit_cast<uint32_t>(spec.opacity));
    set_field(vrow, NV_TABLE_VISUAL_VISIBILITY, spec.visible ? NV_VISIBILITY_VISIBLE : NV_VISIBILITY_HIDDEN);
  }

  void detach_blur_node(uint32_t node_id_or_idx) {
    const uint32_t idx = host::node_index(node_id_or_idx);
    if (idx < rows_.size()) {
      rows_[idx].flags = 0u;
    }
    if (const auto it = sparse_tables_.find(NV_TABLE_BLUR_SURFACE_DESC.key); it != sparse_tables_.end()) {
      it->second.node_to_row.erase(idx);
    }
  }

  host::SceneReader open_scene(uint64_t frame_id = 1u) {
    const uint32_t cap = static_cast<uint32_t>(rows_.size());
    rects_.assign(cap, NvLayoutRect{});
    box_kinds_.assign(cap, NV_BOX_KIND_BOX);
    top_layer_states_.assign(cap, NV_TOP_LAYER_STATE_NONE);
    focusable_.assign(cap, 0u);
    layout_direction_.assign(cap, NV_LAYOUT_DIR_LTR);
    facts_ = {{
        {host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, cap, top_layer_states_.data()},
        {host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar_.data()},
        {host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar_.data()},
        {host::SCENE_FACT_BOX_KINDS_ID, 1u, cap, box_kinds_.data()},
        {host::SCENE_FACT_FOCUSABLE_ID, 1u, cap, focusable_.data()},
        {host::SCENE_FACT_LAYOUT_DIRECTION_ID, 1u, cap, layout_direction_.data()},
        {host::SCENE_FACT_BACK_HANDLER_ID, 4u, 1u, zero_scalar_.data()},
    }};
    table_views_.clear();
    const uint32_t pages_needed = (cap + NV_ROW_INDEX_PAGE_LEN - 1u) / NV_ROW_INDEX_PAGE_LEN;
    for (auto& [key, tbl] : sparse_tables_) {
      tbl.dir.assign(pages_needed, 0u);
      tbl.pages.assign(static_cast<size_t>(pages_needed) * NV_ROW_INDEX_PAGE_LEN, 0u);
      for (uint32_t p = 0u; p < pages_needed; ++p) tbl.dir[p] = p;
      for (const auto& [node_idx, row_idx] : tbl.node_to_row) {
        tbl.pages[node_idx] = row_idx + 1u;
      }
      NvTableView v{};
      v.key_lo = static_cast<uint32_t>(tbl.desc->key & 0xFFFFFFFFULL);
      v.key_hi = static_cast<uint32_t>(tbl.desc->key >> 32u);
      v.slot = tbl.slot;
      v.words = tbl.desc->words;
      v.row_count = static_cast<uint32_t>(tbl.owners.size());
      v.rows = tbl.words.data();
      v.owners = tbl.owners.data();
      v.row_index_dir = tbl.dir.data();
      v.row_index_dir_len = static_cast<uint32_t>(tbl.dir.size());
      v.row_index_pages = tbl.pages.data();
      v.row_index_page_count = pages_needed;
      table_views_.push_back(v);
    }

    view_ = NvSceneView{};
    view_.schema_hash = NV_RUNTIME_SCHEMA_HASH;
    view_.frame_id = frame_id;
    view_.scene_epoch = 1u;
    view_.node_capacity = cap;
    view_.rows = rows_.data();
    view_.rects = rects_.data();
    view_.tables = table_views_.empty() ? nullptr : table_views_.data();
    view_.table_count = static_cast<uint32_t>(table_views_.size());
    view_.facts = facts_.data();
    view_.fact_count = static_cast<uint32_t>(facts_.size());
    host::SceneError err = host::SceneError::None;
    auto opened = host::SceneReader::open(&view_, host::Key64{NV_RUNTIME_SCHEMA_HASH}, &err);
    if (!opened) return {};
    return *opened;
  }

 private:
  struct SparseTableData {
    const NvTableDesc* desc = nullptr;
    uint32_t slot = 0u;
    std::vector<uint32_t> words{};
    std::vector<uint32_t> owners{};
    std::map<uint32_t, uint32_t> node_to_row{};
    std::vector<uint32_t> dir{};
    std::vector<uint32_t> pages{};
  };

  uint32_t* edit_sparse(const NvTableDesc& desc, uint32_t node_idx) {
    SparseTableData& tbl = sparse_tables_[desc.key];
    if (tbl.desc == nullptr) {
      tbl.desc = &desc;
      tbl.slot = next_slot_++;
    }
    if (const auto it = tbl.node_to_row.find(node_idx); it != tbl.node_to_row.end()) {
      return tbl.words.data() + static_cast<size_t>(it->second) * desc.words;
    }
    const uint32_t row_idx = static_cast<uint32_t>(tbl.owners.size());
    tbl.node_to_row[node_idx] = row_idx;
    tbl.owners.push_back(host::make_node_id(node_idx, 0u));
    const size_t base = tbl.words.size();
    tbl.words.resize(base + desc.words, 0u);
    if (desc.defaults != nullptr) {
      for (uint32_t w = 0u; w < desc.words; ++w) tbl.words[base + w] = desc.defaults[w];
    }
    rows_[node_idx].table_set[tbl.slot >> 5u] |= (uint32_t{1} << (tbl.slot & 31u));
    return tbl.words.data() + base;
  }

  std::vector<NvNodeRow> rows_;
  std::vector<NvLayoutRect> rects_;
  std::vector<uint8_t> box_kinds_;
  std::vector<uint8_t> top_layer_states_;
  std::vector<uint8_t> focusable_;
  std::vector<uint8_t> layout_direction_;
  std::array<uint8_t, 4> zero_scalar_{};
  std::array<NvSceneFact, 7> facts_{};
  std::map<uint64_t, SparseTableData> sparse_tables_;
  std::vector<NvTableView> table_views_;
  uint32_t next_slot_ = 0u;
  NvSceneView view_{};
};

}  // namespace nv::blur_test
