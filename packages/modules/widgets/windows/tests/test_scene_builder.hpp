// Shared C++20 test scene builder & strict RFC 8259 JSON validator for `nve_widgets_windows`.
#pragma once

#include <array>
#include <bit>
#include <cstdint>
#include <cstring>
#include <map>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include <nve/date_text/nve_date_text_tables.generated.h>
#include <nve/gauge/nve_gauge_tables.generated.h>
#include <nve/generated/nve_svg_picture.generated.hpp>
#include <nve/generated/nve_tables.generated.h>
#include <nve/host/core_resources.hpp>
#include <nve/host/scene_reader.hpp>
#include <nve/host/table_word.h>
#include <nve/progress/nve_progress_tables.generated.h>
#include <nve/svg/nve_svg_tables.generated.h>
#include <nve/toggle/nve_toggle_tables.generated.h>
#include <nve/widgets/nve_widgets_tables.generated.h>
#include <nve/widgets/windows/detail/table_adapters.hpp>

namespace nve::widgets_windows::test_support {

/// Strict RFC 8259 JSON validator: escapes (`\uXXXX` 4 hex), no leading zeros, no duplicate keys.
struct JsonValidator {
  std::string_view s;
  size_t i = 0u;

  static bool is_hex(char c) noexcept {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
  }
  void ws() noexcept {
    while (i < s.size() && (s[i] == ' ' || s[i] == '\t' || s[i] == '\n' || s[i] == '\r')) ++i;
  }
  bool consume(char c) noexcept {
    ws();
    if (i < s.size() && s[i] == c) {
      ++i;
      return true;
    }
    return false;
  }
  bool parse_string(std::string* out = nullptr) {
    if (!consume('"')) return false;
    if (out != nullptr) out->clear();
    while (i < s.size()) {
      const auto c = static_cast<unsigned char>(s[i++]);
      if (c == '"') return true;
      if (c < 0x20u) return false;
      if (c == '\\') {
        if (i >= s.size()) return false;
        const char e = s[i++];
        if (e == 'u') {
          if (i + 4u > s.size()) return false;
          for (size_t k = 0u; k < 4u; ++k) {
            if (!is_hex(s[i + k])) return false;
          }
          if (out != nullptr) {
            out->append("\\u");
            out->append(s.substr(i, 4u));
          }
          i += 4u;
        } else if (e == '"' || e == '\\' || e == '/' || e == 'b' || e == 'f' || e == 'n' || e == 'r' || e == 't') {
          if (out != nullptr) {
            out->push_back('\\');
            out->push_back(e);
          }
        } else {
          return false;
        }
      } else if (out != nullptr) {
        out->push_back(static_cast<char>(c));
      }
    }
    return false;
  }
  bool parse_number() noexcept {
    ws();
    if (i < s.size() && s[i] == '-') ++i;
    if (i >= s.size() || s[i] < '0' || s[i] > '9') return false;
    if (s[i] == '0') {
      ++i;
      if (i < s.size() && s[i] >= '0' && s[i] <= '9') return false;
    } else {
      while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    }
    if (i < s.size() && s[i] == '.') {
      ++i;
      if (i >= s.size() || s[i] < '0' || s[i] > '9') return false;
      while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    }
    if (i < s.size() && (s[i] == 'e' || s[i] == 'E')) {
      ++i;
      if (i < s.size() && (s[i] == '+' || s[i] == '-')) ++i;
      if (i >= s.size() || s[i] < '0' || s[i] > '9') return false;
      while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    }
    return true;
  }
  bool parse_value() {
    ws();
    if (i >= s.size()) return false;
    if (s[i] == '{') {
      ++i;
      if (consume('}')) return true;
      std::vector<std::string> seen;
      for (;;) {
        std::string key;
        if (!parse_string(&key)) return false;
        for (const std::string& prev : seen) {
          if (prev == key) return false;
        }
        seen.push_back(std::move(key));
        if (!consume(':') || !parse_value()) return false;
        if (consume('}')) return true;
        if (!consume(',')) return false;
      }
    }
    if (s[i] == '[') {
      ++i;
      if (consume(']')) return true;
      for (;;) {
        if (!parse_value()) return false;
        if (consume(']')) return true;
        if (!consume(',')) return false;
      }
    }
    if (s[i] == '"') return parse_string();
    if (s.substr(i).starts_with("true")) {
      i += 4u;
      return true;
    }
    if (s.substr(i).starts_with("false")) {
      i += 5u;
      return true;
    }
    if (s.substr(i).starts_with("null")) {
      i += 4u;
      return true;
    }
    return parse_number();
  }
  static bool valid(std::string_view json) {
    JsonValidator v{json, 0u};
    if (!v.parse_value()) return false;
    v.ws();
    return v.i == v.s.size();
  }
};

/// Encodes a canonical length-prefixed `WidgetActionPayload` resource (`[len: u32, bytes padded to 4]`).
inline std::vector<uint8_t> encode_action_payload_resource(std::span<const uint8_t> payload) {
  std::vector<uint8_t> out;
  const uint32_t len = static_cast<uint32_t>(payload.size());
  out.push_back(static_cast<uint8_t>(len & 0xFFu));
  out.push_back(static_cast<uint8_t>((len >> 8u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((len >> 16u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((len >> 24u) & 0xFFu));
  out.insert(out.end(), payload.begin(), payload.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  return out;
}

/// Encodes a tiny valid `nve.res.svg_picture` triangle (24x24 viewBox).
inline std::vector<uint8_t> encode_sample_svg_picture() {
  std::vector<uint8_t> out;
  const auto push_u32 = [&](uint32_t v) {
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8u) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 16u) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 24u) & 0xFFu));
  };
  const auto push_f32 = [&](float f) { push_u32(std::bit_cast<uint32_t>(f)); };
  // Header: op_count=5, hash_lo, hash_hi, vb_x=0, vb_y=0, vb_w=24, vb_h=24
  push_u32(5u);
  push_u32(0x12345678u);
  push_u32(0x9ABCDEF0u);
  push_f32(0.0f);
  push_f32(0.0f);
  push_f32(24.0f);
  push_f32(24.0f);
  // MoveTo(12, 2)
  push_u32(static_cast<uint32_t>(generated::svg_picture::Opcode::MoveTo));
  push_f32(12.0f);
  push_f32(2.0f);
  // LineTo(22, 22)
  push_u32(static_cast<uint32_t>(generated::svg_picture::Opcode::LineTo));
  push_f32(22.0f);
  push_f32(22.0f);
  // LineTo(2, 22)
  push_u32(static_cast<uint32_t>(generated::svg_picture::Opcode::LineTo));
  push_f32(2.0f);
  push_f32(22.0f);
  // Close
  push_u32(static_cast<uint32_t>(generated::svg_picture::Opcode::Close));
  // PaintPath: fill currentColor
  push_u32(static_cast<uint32_t>(generated::svg_picture::Opcode::PaintPath));
  push_u32(svg::kPaintFill | svg::kPaintFillCurrentColor);
  push_u32(0xFF000000u);
  push_u32(0u);
  push_f32(0.0f);
  return out;
}

inline uint32_t encode_length_points(float pts) noexcept {
  return (std::bit_cast<uint32_t>(pts) & ~uint32_t{3u}) | static_cast<uint32_t>(NVE_LENGTH_POINTS);
}

inline void set_field(uint32_t* row, NveFieldSpec f, uint32_t val, bool present = true) noexcept {
  if (f.explicit_bit != NVE_NO_EXPLICIT_BIT && present) {
    row[0] |= (uint32_t{1} << f.explicit_bit);
  }
  uint32_t wb = 0u;
  uint32_t vw = 0u;
  (void)nve_field_opt_encode(f, present ? 1 : 0, val, &wb, &vw);
  const uint32_t mask = f.bits == 32u ? 0xFFFFFFFFu : ((uint32_t{1} << f.bits) - 1u);
  row[f.word] = (row[f.word] & ~(mask << f.shift)) | ((wb & mask) << f.shift);
  if (f.opt == static_cast<uint8_t>(NVE_OPT_WIDE_BIT)) {
    row[f.val_word] = vw;
  }
}

inline void set_u64_field(uint32_t* row, NveFieldSpec f, uint64_t val) noexcept {
  row[f.word] = static_cast<uint32_t>(val & 0xFFFFFFFFu);
  row[f.word + 1u] = static_cast<uint32_t>(val >> 32u);
}

/// Self-contained in-memory scene builder producing real `NveSceneView`s for `SceneReader::open()`.
class TestSceneBuilder {
 public:
  TestSceneBuilder() {
    // Node 0 = null sentinel, Node 1 = root.
    rows_.resize(2u);
    rows_[1].flags = NVE_NODE_ROW_FLAG_LIVE;
    box_kinds_ = {NVE_BOX_KIND_BOX, NVE_BOX_KIND_BOX};
  }

  uint32_t add_node(uint32_t parent_idx, uint8_t box_kind = NVE_BOX_KIND_BOX) {
    const uint32_t idx = static_cast<uint32_t>(rows_.size());
    NveNodeRow r{};
    r.parent = host::make_node_id(parent_idx, 0u);
    r.flags = NVE_NODE_ROW_FLAG_LIVE;
    rows_.push_back(r);
    box_kinds_.push_back(box_kind);
    children_map_[parent_idx].push_back(host::make_node_id(idx, 0u));
    return idx;
  }

  uint32_t add_resource(uint64_t kind, std::vector<uint8_t> bytes) {
    const uint32_t id = next_res_id_++;
    resources_.emplace(id, StoredResource{kind, std::move(bytes)});
    return id;
  }

  std::pair<uint32_t, uint32_t> add_text_str(std::string_view sv) {
    const uint32_t off = static_cast<uint32_t>(text_slab_.size());
    text_slab_.append(sv);
    return {off, static_cast<uint32_t>(sv.size())};
  }

  void set_str_field(uint32_t* row, NveFieldSpec f, std::string_view sv) {
    const auto [off, len] = add_text_str(sv);
    if (f.explicit_bit != NVE_NO_EXPLICIT_BIT) row[0] |= (uint32_t{1} << f.explicit_bit);
    row[f.word] = off;
    row[f.word + 1u] = len;
  }

  uint32_t* edit_sparse(const NveTableDesc& desc, uint32_t node_idx) {
    SparseTableData& tbl = sparse_tables_[desc.key];
    if (tbl.desc == nullptr) {
      tbl.desc = &desc;
      tbl.slot = next_slot_++;
    }
    auto it = tbl.node_to_row.find(node_idx);
    if (it != tbl.node_to_row.end()) {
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

  /// Finalizes internal slabs and returns a valid `NveSceneView` borrowing `*this`.
  const NveSceneView* build_view(uint64_t frame_id = 1u) {
    const uint32_t cap = static_cast<uint32_t>(rows_.size());
    children_slab_.clear();
    for (uint32_t idx = 0u; idx < cap; ++idx) {
      const auto it = children_map_.find(idx);
      if (it == children_map_.end() || it->second.empty()) {
        rows_[idx].child_off = 0u;
        rows_[idx].child_len = 0u;
      } else {
        rows_[idx].child_off = static_cast<uint32_t>(children_slab_.size());
        rows_[idx].child_len = static_cast<uint32_t>(it->second.size());
        children_slab_.insert(children_slab_.end(), it->second.begin(), it->second.end());
      }
    }

    rects_.assign(cap, NveLayoutRect{});
    top_layer_states_.assign(cap, NVE_TOP_LAYER_STATE_NONE);
    focusable_.assign(cap, 0u);
    image_dest_.assign(static_cast<size_t>(cap) * 16u, 0u);
    value_gen_.assign(static_cast<size_t>(cap) * 4u, 0u);

    facts_ = {{
        {host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, cap, top_layer_states_.data()},
        {host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar_.data()},
        {host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar_.data()},
        {host::SCENE_FACT_BOX_KINDS_ID, 1u, cap, box_kinds_.data()},
        {host::SCENE_FACT_FOCUSABLE_ID, 1u, cap, focusable_.data()},
        {host::SCENE_FACT_IMAGE_DEST_RECT_ID, 16u, cap, image_dest_.data()},
        {host::SCENE_FACT_VALUE_GENERATION_ID, 4u, cap, value_gen_.data()},
    }};

    table_views_.clear();
    const uint32_t pages_needed = (cap + NVE_ROW_INDEX_PAGE_LEN - 1u) / NVE_ROW_INDEX_PAGE_LEN;
    for (auto& [key, tbl] : sparse_tables_) {
      tbl.dir.assign(pages_needed, 0u);
      tbl.pages.assign(static_cast<size_t>(pages_needed) * NVE_ROW_INDEX_PAGE_LEN, 0u);
      for (uint32_t p = 0u; p < pages_needed; ++p) tbl.dir[p] = p;
      for (const auto& [node_idx, row_idx] : tbl.node_to_row) {
        tbl.pages[node_idx] = row_idx + 1u;
      }
      NveTableView v{};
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

    view_ = NveSceneView{};
    view_.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
    view_.frame_id = frame_id;
    view_.scene_epoch = 1u;
    view_.node_capacity = cap;
    view_.rows = rows_.data();
    view_.rects = rects_.data();
    view_.text_slab = text_slab_.empty() ? nullptr : reinterpret_cast<const uint8_t*>(text_slab_.data());
    view_.text_slab_len = static_cast<uint32_t>(text_slab_.size());
    view_.children_slab = children_slab_.empty() ? nullptr : children_slab_.data();
    view_.children_slab_len = static_cast<uint32_t>(children_slab_.size());
    view_.tables = table_views_.empty() ? nullptr : table_views_.data();
    view_.table_count = static_cast<uint32_t>(table_views_.size());
    view_.facts = facts_.data();
    view_.fact_count = static_cast<uint32_t>(facts_.size());
    return &view_;
  }

  ResourceLookupFn resource_lookup() const {
    return [this](uint32_t id) -> std::optional<BorrowedResource> {
      const auto it = resources_.find(id);
      if (it == resources_.end()) return std::nullopt;
      return BorrowedResource{it->second.kind, it->second.bytes};
    };
  }

  std::optional<BorrowedResource> find_resource(uint32_t id) const noexcept {
    const auto it = resources_.find(id);
    if (it == resources_.end()) return std::nullopt;
    return BorrowedResource{it->second.kind, it->second.bytes};
  }

 private:
  struct StoredResource {
    uint64_t kind = 0u;
    std::vector<uint8_t> bytes{};
  };
  struct SparseTableData {
    const NveTableDesc* desc = nullptr;
    uint32_t slot = 0u;
    std::vector<uint32_t> words{};
    std::vector<uint32_t> owners{};
    std::map<uint32_t, uint32_t> node_to_row{};
    std::vector<uint32_t> dir{};
    std::vector<uint32_t> pages{};
  };

  std::vector<NveNodeRow> rows_;
  std::vector<NveLayoutRect> rects_;
  std::vector<uint8_t> box_kinds_;
  std::vector<uint8_t> top_layer_states_;
  std::vector<uint8_t> focusable_;
  std::vector<uint8_t> image_dest_;
  std::vector<uint8_t> value_gen_;
  std::array<uint8_t, 4> zero_scalar_{};
  std::array<NveSceneFact, 7> facts_{};
  std::string text_slab_;
  std::vector<uint32_t> children_slab_;
  std::map<uint32_t, std::vector<uint32_t>> children_map_;
  std::map<uint64_t, SparseTableData> sparse_tables_;
  std::vector<NveTableView> table_views_;
  std::map<uint32_t, StoredResource> resources_;
  uint32_t next_slot_ = 0u;
  uint32_t next_res_id_ = 1u;
  NveSceneView view_{};
};

}  // namespace nve::widgets_windows::test_support
