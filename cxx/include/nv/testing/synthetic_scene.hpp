// Shared header-only synthetic `NvSceneView` sparse-table builder for standalone C++20 module tests.
#pragma once

#include <nv/host/scene_reader.hpp>

#include <array>
#include <bit>
#include <cstdint>
#include <cstring>
#include <vector>

namespace nv::testing {

inline void write_field_bits(uint32_t* row, nv::host::FieldSpec f, uint32_t v) noexcept {
  uint32_t* w = row + f.word;
  if (f.opt == NV_OPT_WIDE_BIT) {
    *w |= (uint32_t{1} << f.shift);
    row[f.val_word] = v;
    return;
  }
  const uint32_t mask = (f.bits == 32u ? 0xFFFFFFFFu : ((uint32_t{1} << f.bits) - 1u)) << f.shift;
  uint32_t enc = v;
  if (f.opt == NV_OPT_PLUS_ONE) {
    enc = v + 1u;
  } else if (f.opt == NV_OPT_BIT0_PRESENT) {
    enc = (v << 1u) | 1u;
  }
  *w = (*w & ~mask) | ((enc << f.shift) & mask);
  if (f.explicit_bit != 0xFFu) {
    row[0] |= (uint32_t{1} << f.explicit_bit);
  }
}

inline void write_field_f32(uint32_t* row, nv::host::FieldSpec f, float v) noexcept {
  write_field_bits(row, f, std::bit_cast<uint32_t>(v));
}

inline void write_field_str(uint32_t* row, nv::host::FieldSpec f, uint32_t off, uint32_t len) noexcept {
  row[f.word] = off;
  row[f.word + 1u] = len;
}

struct SyntheticTable {
  uint64_t key = 0u;
  uint32_t slot = 0u;
  uint32_t words = 0u;
  std::vector<uint32_t> data;
  std::vector<uint32_t> owners;
  uint32_t dir[1] = {0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};

  void init(const NvTableDesc& desc, uint32_t table_slot) {
    key = desc.key;
    slot = table_slot;
    words = desc.words;
    data.clear();
    owners.clear();
    page.fill(0u);
  }

  uint32_t* add_row(const NvTableDesc& desc, uint32_t node_idx, NvNodeRow* rows) {
    const uint32_t r = static_cast<uint32_t>(owners.size());
    owners.push_back(node_idx);
    const size_t off = data.size();
    data.resize(off + words);
    std::memcpy(data.data() + off, desc.defaults, words * sizeof(uint32_t));
    page[node_idx] = r + 1u;
    rows[node_idx].table_set[slot >> 5u] |= (uint32_t{1} << (slot & 31u));
    return data.data() + off;
  }

  [[nodiscard]] NvTableView view() const noexcept {
    NvTableView tv{};
    tv.key_lo = static_cast<uint32_t>(key & 0xFFFFFFFFu);
    tv.key_hi = static_cast<uint32_t>(key >> 32u);
    tv.slot = slot;
    tv.words = words;
    tv.row_count = static_cast<uint32_t>(owners.size());
    tv.rows = data.data();
    tv.owners = owners.data();
    tv.row_index_dir = dir;
    tv.row_index_dir_len = 1u;
    tv.row_index_pages = page.data();
    tv.row_index_page_count = 1u;
    return tv;
  }
};

}  // namespace nv::testing
