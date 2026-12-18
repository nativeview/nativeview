// `{value, label, disabled}` option-list resource shared by `nv.select` (`nv.res.select_options`)
// and `nv.segmented_control` (`nv.res.segmented_options`): a zero-copy validated reader, the
// canonical encoder / owned decoder, and the per-node `ResourceBinder` decode cache.
//
// Wire format (little-endian words): `count`, then per option `flags` (bit 0: disabled), a `value`
// and a `label` string block (`nv/word_codec.hpp`).
#pragma once

#include <nv/paint_helpers.hpp>
#include <nv/word_codec.hpp>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace nv::host {

/// Option flags bit 0: the option is disabled and cannot be selected.
inline constexpr uint32_t kOptionFlagDisabled = 1u << 0u;

/// Zero-copy borrowed view of one option inside a validated option-list buffer.
struct OptionView {
  std::string_view value;
  std::string_view label;
  bool disabled = false;

  friend constexpr bool operator==(const OptionView&, const OptionView&) noexcept = default;
};

/// Owned copy of one decoded option for retained native widgets and paint snapshots.
struct Option {
  std::string value;
  std::string label;
  bool disabled = false;

  friend bool operator==(const Option&, const Option&) = default;
};

/// Zero-copy, zero-allocation validated reader over an option-list resource of at most `MaxCount`
/// options whose strings are at most `MaxStrBytes` bytes.
template <size_t MaxCount, size_t MaxStrBytes>
class OptionList {
 public:
  static constexpr size_t kMaxCount = MaxCount;
  static constexpr size_t kMaxStrBytes = MaxStrBytes;

  OptionList() noexcept = default;

  /// Strictly validates `bytes` (alignment-agnostic, 4-byte multiple, count / flags / padding /
  /// UTF-8, exact length) and returns a borrowed view on success.
  [[nodiscard]] static std::optional<OptionList> from_bytes(std::span<const uint8_t> bytes) noexcept {
    if (bytes.size() < 4u || (bytes.size() % 4u) != 0u) return std::nullopt;
    const size_t total_words = bytes.size() / 4u;
    const uint32_t count = words::load(bytes, 0u);
    if (count > MaxCount) return std::nullopt;
    size_t pos = 1u;
    for (uint32_t i = 0u; i < count; ++i) {
      if (pos >= total_words) return std::nullopt;
      if ((words::load(bytes, pos) & ~kOptionFlagDisabled) != 0u) return std::nullopt;
      ++pos;
      if (!words::read_str_block(bytes, pos, total_words, MaxStrBytes) ||
          !words::read_str_block(bytes, pos, total_words, MaxStrBytes)) {
        return std::nullopt;
      }
    }
    if (pos != total_words) return std::nullopt;
    return OptionList(bytes, count);
  }

  /// Validates a slice of little-endian `u32` words.
  [[nodiscard]] static std::optional<OptionList> from_words(std::span<const uint32_t> w) noexcept {
    const auto bytes = words::as_bytes(w);
    return bytes ? from_bytes(*bytes) : std::nullopt;
  }

  [[nodiscard]] size_t size() const noexcept { return count_; }
  [[nodiscard]] bool empty() const noexcept { return count_ == 0u; }

  /// Random access by index (`nullopt` when `index >= size()`).
  [[nodiscard]] std::optional<OptionView> get(size_t index) const noexcept {
    if (index >= count_) return std::nullopt;
    std::optional<OptionView> found;
    size_t i = 0u;
    visit_until([&](const OptionView& opt) {
      if (i++ != index) return false;
      found = opt;
      return true;
    });
    return found;
  }

  /// Bit `i` set iff option `i` (of the first 32) is disabled.
  [[nodiscard]] uint32_t disabled_mask() const noexcept {
    uint32_t mask = 0u;
    uint32_t i = 0u;
    visit_until([&](const OptionView& opt) {
      if (opt.disabled) mask |= 1u << i;
      return ++i >= 32u;
    });
    return mask;
  }

  /// Visits every option in order.
  template <class Fn>
  void for_each(Fn&& fn) const {
    visit_until([&](const OptionView& opt) {
      fn(opt);
      return false;
    });
  }

 private:
  OptionList(std::span<const uint8_t> bytes, size_t count) noexcept : bytes_(bytes), count_(count) {}

  /// Visits options in order until `fn` returns `true`.
  template <class Fn>
  void visit_until(Fn&& fn) const {
    size_t pos = 1u;
    for (size_t i = 0u; i < count_; ++i) {
      const uint32_t flags = words::load(bytes_, pos);
      ++pos;
      const std::string_view value = words::read_validated_str_block(bytes_, pos);
      const std::string_view label = words::read_validated_str_block(bytes_, pos);
      if (fn(OptionView{value, label, (flags & kOptionFlagDisabled) != 0u})) return;
    }
  }

  std::span<const uint8_t> bytes_;
  size_t count_ = 0u;
};

/// Encodes `options` into canonical `List` wire bytes (empty on error).
template <class List>
[[nodiscard]] std::vector<uint8_t> encode_option_list(std::span<const OptionView> options) {
  std::vector<uint8_t> out;
  if (options.size() > List::kMaxCount) return out;
  words::append(out, static_cast<uint32_t>(options.size()));
  for (const auto& opt : options) {
    words::append(out, opt.disabled ? kOptionFlagDisabled : 0u);
    if (!words::append_str_block(out, opt.value, List::kMaxStrBytes) ||
        !words::append_str_block(out, opt.label, List::kMaxStrBytes)) {
      out.clear();
      return out;
    }
  }
  return out;
}

/// Decodes `List` wire bytes into owned options (`false`, with `out` empty, when invalid).
template <class List>
[[nodiscard]] bool decode_option_list(std::span<const uint8_t> bytes, std::vector<Option>& out) {
  out.clear();
  const auto view = List::from_bytes(bytes);
  if (!view) return false;
  out.reserve(view->size());
  view->for_each([&](const OptionView& opt) {
    out.push_back(Option{std::string(opt.value), std::string(opt.label), opt.disabled});
  });
  return true;
}

/// Bit `i` set iff `options[i]` (of the first 32) is disabled.
[[nodiscard]] inline uint32_t option_disabled_mask(std::span<const Option> options) noexcept {
  uint32_t mask = 0u;
  const size_t n = std::min<size_t>(options.size(), 32u);
  for (size_t i = 0u; i < n; ++i) {
    if (options[i].disabled) mask |= 1u << i;
  }
  return mask;
}

/// `selected` as an index into `count` options, `nullopt` when negative or out of range.
[[nodiscard]] constexpr std::optional<size_t> valid_option_index(int32_t selected, size_t count) noexcept {
  if (selected < 0 || static_cast<size_t>(selected) >= count) return std::nullopt;
  return static_cast<size_t>(selected);
}

/// Per-node option-list decoder and `ResourceBinder` subscription cache over one table's options
/// resource field.
template <class List>
class OptionListCache {
 public:
  OptionListCache(FieldSpec options_field, Key64 kind) noexcept : field_(options_field), kind_(kind) {}

  void prepare_batch(const SceneReader& scene, const TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners, std::span<const uint32_t> resource_dirty_owners,
                     ResourceBinder& binder, ResourceLookup resources, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      entries_.erase(nid);
    };
    prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t res_id = table.resource(*row, field_).value_or(0u);
      binder.set_one(nid, res_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Cached& c = it->second;
      if (inserted || c.resource_id != res_id || force_reread) {
        c.resource_id = res_id;
        const std::span<const uint8_t> bytes = resources.get(res_id, kind_);
        if (inserted || !std::ranges::equal(bytes, c.raw_bytes)) {
          c.raw_bytes.assign(bytes.begin(), bytes.end());
          (void)decode_option_list<List>(c.raw_bytes, c.options);
        }
      }
    };
    for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const std::vector<Option>* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second.options;
  }

  void erase(uint32_t node_id) { entries_.erase(node_id); }
  /// Drops the cached options of every unmounted item (`UnmountItem` spans).
  template <class Items>
  void erase_unmounted(const Items& items) {
    for (const auto& it : items) entries_.erase(it.id);
  }
  void clear() noexcept { entries_.clear(); }

 private:
  struct Cached {
    uint32_t resource_id = 0u;
    std::vector<uint8_t> raw_bytes;
    std::vector<Option> options;
  };
  FieldSpec field_;
  Key64 kind_;
  std::unordered_map<uint32_t, Cached> entries_;
};

}  // namespace nv::host
