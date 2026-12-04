// NV host runtime: a C `NvValue` view of a `DynamicValue`, for C signatures that take
// `NvValue` (hybrid `Value` parameters).
#pragma once

#include <cstdint>
#include <deque>
#include <vector>

#include "../generated/nv_abi.generated.h"
#include "bin_codec.hpp"
#include "hybrid_runtime.hpp"

namespace nv::host {

/// `NvValue` tree of a `DynamicValue`. Strings, bytes, and map keys borrow the value's bytes and
/// container slices borrow this tree, so both must outlive every use of `root()`. The value is
/// valid by construction (at most `kBinValueMaxDepth` deep), so building it cannot fail.
class NvValueTree {
 public:
  NvValueTree() = default;

  explicit NvValueTree(const DynamicValue& value) {
    BinReader r = value.reader();
    root_ = build(r);
  }

  NvValueTree(const NvValueTree&) = delete;
  NvValueTree& operator=(const NvValueTree&) = delete;

  /// Resets the tree for reuse while keeping warm container vector capacities (trims past 64 slots
  /// after oversized spikes). Invalidates any previously returned `NvValue` slices.
  void clear() noexcept {
    constexpr size_t kMaxRetainedContainers = 64u;
    array_used_ = 0u;
    map_used_ = 0u;
    if (arrays_.size() > kMaxRetainedContainers) arrays_.resize(kMaxRetainedContainers);
    if (maps_.size() > kMaxRetainedContainers) maps_.resize(kMaxRetainedContainers);
    root_ = NvValue{};
  }

  /// Validates and materializes the next value from `r` into this tree, returning its `NvValue`
  /// root. Strings, bytes, and map keys borrow `r`'s buffer; container slices borrow this tree.
  /// On malformed input, `r` records the error (sticky) and this returns `Null`.
  NvValue read_value(BinReader& r) {
    const std::span<const uint8_t> raw = r.read_checked_value();
    if (!r.ok()) return NvValue{};
    BinReader sub(raw);
    return build(sub);
  }

  [[nodiscard]] const NvValue& root() const noexcept { return root_; }

 private:
  std::vector<NvValue>& next_array() {
    if (array_used_ == arrays_.size()) {
      arrays_.emplace_back();
    }
    std::vector<NvValue>& items = arrays_[array_used_++];
    items.clear();
    return items;
  }

  std::vector<NvMapEntry>& next_map() {
    if (map_used_ == maps_.size()) {
      maps_.emplace_back();
    }
    std::vector<NvMapEntry>& entries = maps_[map_used_++];
    entries.clear();
    return entries;
  }

  NvValue build(BinReader& r) {
    NvValue out{};
    switch (r.peek_tag()) {
      case BinTag::Null:
        (void)r.read_null();
        out.tag = NV_VAL_NULL;
        break;
      case BinTag::Bool:
        out.tag = NV_VAL_BOOL;
        out.data.bool_val = r.read_bool() ? 1u : 0u;
        break;
      case BinTag::I64:
        out.tag = NV_VAL_I64;
        out.data.i64_val = r.read_i64();
        break;
      case BinTag::F64:
        out.tag = NV_VAL_F64;
        out.data.f64_val = r.read_f64();
        break;
      case BinTag::Str: {
        const std::string_view s = r.read_str();
        out.tag = NV_VAL_STR;
        out.data.str_val = NvStrSlice{reinterpret_cast<const uint8_t*>(s.data()), s.size()};
        break;
      }
      case BinTag::Bytes: {
        const std::span<const uint8_t> b = r.read_bytes();
        out.tag = NV_VAL_BYTES;
        out.data.bytes_val = NvBufferSlice{b.data(), b.size()};
        break;
      }
      case BinTag::Array: {
        const BinReader::ReadMark mark = r.begin_array();
        // `std::deque` keeps earlier containers in place while children append more.
        std::vector<NvValue>& items = next_array();
        items.reserve(mark.count);
        for (uint32_t i = 0; i < mark.count && r.ok(); ++i) items.push_back(build(r));
        r.end(mark);
        out.tag = NV_VAL_ARRAY;
        out.data.array_val = NvValueArray{items.data(), items.size()};
        break;
      }
      case BinTag::Map: {
        const BinReader::ReadMark mark = r.begin_map();
        std::vector<NvMapEntry>& entries = next_map();
        entries.reserve(mark.count);
        for (uint32_t i = 0; i < mark.count && r.ok(); ++i) {
          const std::string_view key = r.read_map_key();
          NvMapEntry entry{};
          entry.key = NvStrSlice{reinterpret_cast<const uint8_t*>(key.data()), key.size()};
          entry.value = build(r);
          entries.push_back(entry);
        }
        r.end(mark);
        out.tag = NV_VAL_MAP;
        out.data.map_val = NvValueMap{entries.data(), entries.size()};
        break;
      }
    }
    return out;
  }

  std::deque<std::vector<NvValue>> arrays_;
  std::deque<std::vector<NvMapEntry>> maps_;
  size_t array_used_ = 0u;
  size_t map_used_ = 0u;
  NvValue root_{};
};

}  // namespace nv::host
