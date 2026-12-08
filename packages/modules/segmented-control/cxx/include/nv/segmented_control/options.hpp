// Zero-copy `nv.res.segmented_options` flat-word validator, encoder, decoder, and RTL-aware
// radiogroup navigation & hit-testing helpers for `nv.segmented_control`.
#pragma once

#include <nv/segmented_control/nv_segmented_control_tables.generated.h>

#include <nv/host/scene_reader.hpp>
#include <nv/host/utf8.h>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::segmented_control {

/// Canonical `FlatResource::KIND` for `SegmentedOptions` (`nv.res.segmented_options`).
inline constexpr host::Key64 kSegmentedOptionsKind{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND};
static_assert(kSegmentedOptionsKind.value == host::Key64::of("nv.res.segmented_options").value);

/// Maximum number of segments permitted in one `nv.res.segmented_options` resource.
inline constexpr size_t kMaxSegments = 32u;
/// Maximum UTF-8 byte length permitted for any segment `value` or `label`.
inline constexpr size_t kMaxSegmentStrBytes = 1024u;
/// Segment option flags bit 0: segment is disabled and cannot be selected.
inline constexpr uint32_t kSegmentOptionFlagDisabled = 1u << 0u;
/// Sentinel `u32` payload indicating no segment is selected (`None`).
inline constexpr uint32_t kSegmentNone = UINT32_MAX;

/// Encodes an optional zero-based segment index into `payload[0]` (`kSegmentNone` for `nullopt`).
[[nodiscard]] constexpr uint32_t encode_segment_index(std::optional<size_t> index) noexcept {
  if (!index.has_value() || *index >= static_cast<size_t>(kSegmentNone)) return kSegmentNone;
  return static_cast<uint32_t>(*index);
}

/// Decodes `payload[0]` back into an optional zero-based segment index (`nullopt` for `kSegmentNone`).
[[nodiscard]] constexpr std::optional<size_t> decode_segment_index(uint32_t word) noexcept {
  if (word == kSegmentNone) return std::nullopt;
  return static_cast<size_t>(word);
}

/// Zero-copy borrowed view of one segment inside a validated `nv.res.segmented_options` buffer.
struct SegmentOptionView {
  std::string_view value;
  std::string_view label;
  bool disabled = false;

  friend constexpr bool operator==(const SegmentOptionView&, const SegmentOptionView&) noexcept = default;
};

/// Owned copy of one decoded segment for retained native widgets and paint snapshots.
struct SegmentOption {
  std::string value;
  std::string label;
  bool disabled = false;

  friend bool operator==(const SegmentOption&, const SegmentOption&) = default;
};

namespace detail {

[[nodiscard]] inline uint32_t read_le_u32(const uint8_t* ptr) noexcept {
  uint32_t v = 0u;
  std::memcpy(&v, ptr, sizeof(v));
  if constexpr (std::endian::native == std::endian::big) {
    v = ((v & 0x000000FFu) << 24u) | ((v & 0x0000FF00u) << 8u) | ((v & 0x00FF0000u) >> 8u) |
        ((v & 0xFF000000u) >> 24u);
  }
  return v;
}

inline void append_le_u32(std::vector<uint8_t>& out, uint32_t v) {
  out.push_back(static_cast<uint8_t>(v & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 8u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 16u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 24u) & 0xFFu));
}

[[nodiscard]] constexpr size_t padded_word_len(size_t byte_len) noexcept { return (byte_len + 3u) / 4u; }

[[nodiscard]] inline bool validate_str_block(std::span<const uint8_t> bytes, size_t& word_pos,
                                             size_t total_words) noexcept {
  if (word_pos >= total_words) return false;
  const uint32_t len = read_le_u32(bytes.data() + word_pos * 4u);
  ++word_pos;
  if (len > kMaxSegmentStrBytes) return false;
  const size_t pwords = padded_word_len(len);
  if (pwords > total_words - word_pos) return false;
  const uint8_t* str_ptr = bytes.data() + word_pos * 4u;
  const size_t padded_bytes = pwords * 4u;
  for (size_t i = len; i < padded_bytes; ++i) {
    if (str_ptr[i] != 0u) return false;
  }
  if (len > 0u && nv_utf8_valid(str_ptr, len) == 0) return false;
  word_pos += pwords;
  return true;
}

[[nodiscard]] inline std::string_view read_validated_str_block(std::span<const uint8_t> bytes,
                                                               size_t& word_pos) noexcept {
  const uint32_t len = read_le_u32(bytes.data() + word_pos * 4u);
  ++word_pos;
  const char* ptr = reinterpret_cast<const char*>(bytes.data() + word_pos * 4u);
  word_pos += padded_word_len(len);
  return len > 0u ? std::string_view(ptr, len) : std::string_view{};
}

}  // namespace detail

/// Zero-copy, zero-allocation validated reader over `nv.res.segmented_options` little-endian words.
class SegmentedOptions {
 public:
  SegmentedOptions() noexcept = default;

  /// Strictly validates `bytes` (alignment-agnostic, 4-byte multiple, count <= 32, flags/padding/UTF-8,
  /// exact length) and returns a borrowed zero-copy view on success.
  [[nodiscard]] static std::optional<SegmentedOptions> from_bytes(std::span<const uint8_t> bytes) noexcept {
    if (bytes.size() < 4u || (bytes.size() % 4u) != 0u) return std::nullopt;
    const size_t total_words = bytes.size() / 4u;
    const uint32_t count = detail::read_le_u32(bytes.data());
    if (count > kMaxSegments) return std::nullopt;
    size_t pos = 1u;
    for (uint32_t i = 0u; i < count; ++i) {
      if (pos >= total_words) return std::nullopt;
      const uint32_t flags = detail::read_le_u32(bytes.data() + pos * 4u);
      if ((flags & ~kSegmentOptionFlagDisabled) != 0u) return std::nullopt;
      ++pos;
      if (!detail::validate_str_block(bytes, pos, total_words) ||
          !detail::validate_str_block(bytes, pos, total_words)) {
        return std::nullopt;
      }
    }
    if (pos != total_words) return std::nullopt;
    return SegmentedOptions(bytes, count);
  }

  /// Validates a slice of little-endian `u32` words.
  [[nodiscard]] static std::optional<SegmentedOptions> from_words(std::span<const uint32_t> words) noexcept {
    if (words.size() > std::numeric_limits<size_t>::max() / 4u) return std::nullopt;
    return from_bytes(std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(words.data()), words.size() * 4u));
  }

  [[nodiscard]] size_t size() const noexcept { return count_; }
  [[nodiscard]] bool empty() const noexcept { return count_ == 0u; }

  /// Zero-copy random access by index (`nullopt` when `index >= size()`).
  [[nodiscard]] std::optional<SegmentOptionView> get(size_t index) const noexcept {
    if (index >= count_) return std::nullopt;
    size_t pos = 1u;
    for (size_t i = 0u; i < index; ++i) {
      ++pos;
      const uint32_t vlen = detail::read_le_u32(bytes_.data() + pos * 4u);
      pos += 1u + detail::padded_word_len(vlen);
      const uint32_t llen = detail::read_le_u32(bytes_.data() + pos * 4u);
      pos += 1u + detail::padded_word_len(llen);
    }
    const uint32_t flags = detail::read_le_u32(bytes_.data() + pos * 4u);
    ++pos;
    const std::string_view value = detail::read_validated_str_block(bytes_, pos);
    const std::string_view label = detail::read_validated_str_block(bytes_, pos);
    return SegmentOptionView{value, label, (flags & kSegmentOptionFlagDisabled) != 0u};
  }

  /// Returns a 32-bit bitmask where bit `i` is set iff segment `i` is disabled.
  [[nodiscard]] uint32_t disabled_mask() const noexcept {
    uint32_t mask = 0u;
    size_t pos = 1u;
    for (size_t i = 0u; i < count_ && i < 32u; ++i) {
      const uint32_t flags = detail::read_le_u32(bytes_.data() + pos * 4u);
      ++pos;
      (void)detail::read_validated_str_block(bytes_, pos);
      (void)detail::read_validated_str_block(bytes_, pos);
      if ((flags & kSegmentOptionFlagDisabled) != 0u) mask |= (1u << i);
    }
    return mask;
  }

  /// Zero-allocation forward traversal visiting every `SegmentOptionView` in order.
  template <class Fn>
  void for_each(Fn&& fn) const {
    size_t pos = 1u;
    for (size_t i = 0u; i < count_; ++i) {
      const uint32_t flags = detail::read_le_u32(bytes_.data() + pos * 4u);
      ++pos;
      const std::string_view value = detail::read_validated_str_block(bytes_, pos);
      const std::string_view label = detail::read_validated_str_block(bytes_, pos);
      fn(SegmentOptionView{value, label, (flags & kSegmentOptionFlagDisabled) != 0u});
    }
  }

 private:
  SegmentedOptions(std::span<const uint8_t> bytes, size_t count) noexcept : bytes_(bytes), count_(count) {}

  std::span<const uint8_t> bytes_;
  size_t count_ = 0u;
};

/// Encodes `options` into canonical `nv.res.segmented_options` little-endian wire bytes (empty on error).
[[nodiscard]] inline std::vector<uint8_t> encode_segmented_options_bytes(std::span<const SegmentOptionView> options) {
  std::vector<uint8_t> out;
  if (options.size() > kMaxSegments) return out;
  detail::append_le_u32(out, static_cast<uint32_t>(options.size()));
  const auto push_str = [&](std::string_view s) -> bool {
    if (s.size() > kMaxSegmentStrBytes) return false;
    if (!s.empty() && nv_utf8_valid(reinterpret_cast<const uint8_t*>(s.data()), static_cast<uint32_t>(s.size())) == 0) {
      return false;
    }
    detail::append_le_u32(out, static_cast<uint32_t>(s.size()));
    out.insert(out.end(), reinterpret_cast<const uint8_t*>(s.data()),
               reinterpret_cast<const uint8_t*>(s.data()) + s.size());
    const size_t pad = (4u - (s.size() % 4u)) % 4u;
    out.insert(out.end(), pad, 0u);
    return true;
  };
  for (const auto& opt : options) {
    detail::append_le_u32(out, opt.disabled ? kSegmentOptionFlagDisabled : 0u);
    if (!push_str(opt.value) || !push_str(opt.label)) {
      out.clear();
      return out;
    }
  }
  return out;
}

/// Decodes a `nv.res.segmented_options` byte buffer into owned `SegmentOption` entries.
[[nodiscard]] inline bool decode_segmented_options(std::span<const uint8_t> bytes, std::vector<SegmentOption>& out) {
  out.clear();
  const auto view = SegmentedOptions::from_bytes(bytes);
  if (!view) return false;
  out.reserve(view->size());
  view->for_each([&](SegmentOptionView opt) {
    out.push_back(SegmentOption{std::string(opt.value), std::string(opt.label), opt.disabled});
  });
  return true;
}

/// Computes a 32-bit disabled bitmask from an owned segment vector.
[[nodiscard]] inline uint32_t disabled_mask_of(std::span<const SegmentOption> options) noexcept {
  uint32_t mask = 0u;
  const size_t n = std::min(options.size(), kMaxSegments);
  for (size_t i = 0u; i < n; ++i) {
    if (options[i].disabled) mask |= (1u << i);
  }
  return mask;
}

/// Keyboard navigation intent for `resolve_segment_nav`.
enum class SegmentNavKey : uint8_t {
  ArrowLeft = 0,
  ArrowRight = 1,
  Home = 2,
  End = 3,
};

[[nodiscard]] constexpr std::optional<size_t> first_enabled_segment(uint32_t disabled_mask, size_t count) noexcept {
  const size_t n = std::min(count, kMaxSegments);
  for (size_t i = 0u; i < n; ++i) {
    if ((disabled_mask & (1u << i)) == 0u) return i;
  }
  return std::nullopt;
}

[[nodiscard]] constexpr std::optional<size_t> last_enabled_segment(uint32_t disabled_mask, size_t count) noexcept {
  const size_t n = std::min(count, kMaxSegments);
  for (size_t i = n; i > 0u; --i) {
    const size_t idx = i - 1u;
    if ((disabled_mask & (1u << idx)) == 0u) return idx;
  }
  return std::nullopt;
}

[[nodiscard]] constexpr std::optional<size_t> step_enabled_segment(std::optional<size_t> current,
                                                                   uint32_t disabled_mask, size_t count,
                                                                   bool forward) noexcept {
  const size_t n = std::min(count, kMaxSegments);
  if (n == 0u) return std::nullopt;
  if (!current.has_value() || *current >= n) {
    return forward ? first_enabled_segment(disabled_mask, n) : last_enabled_segment(disabled_mask, n);
  }
  const size_t start = *current;
  for (size_t step = 1u; step <= n; ++step) {
    const size_t cand = forward ? ((start + step) % n) : ((start + n - (step % n)) % n);
    if ((disabled_mask & (1u << cand)) == 0u) return cand;
  }
  return std::nullopt;
}

/// RTL-aware WAI-ARIA APG radiogroup navigation skipping disabled segments (matches Rust `resolve_segment_nav_key`).
[[nodiscard]] constexpr std::optional<size_t> resolve_segment_nav(SegmentNavKey key, std::optional<size_t> current,
                                                                  uint32_t disabled_mask, size_t count,
                                                                  bool rtl) noexcept {
  switch (key) {
    case SegmentNavKey::Home: return first_enabled_segment(disabled_mask, count);
    case SegmentNavKey::End: return last_enabled_segment(disabled_mask, count);
    case SegmentNavKey::ArrowRight: return step_enabled_segment(current, disabled_mask, count, !rtl);
    case SegmentNavKey::ArrowLeft: return step_enabled_segment(current, disabled_mask, count, rtl);
  }
  return std::nullopt;
}

/// Maps normalized `norm_x` in `[0, 1]` to a zero-based segment index (mirrored when `rtl` is true).
[[nodiscard]] inline std::optional<size_t> segment_index_from_norm(float norm_x, size_t count, bool rtl) noexcept {
  if (count == 0u || !std::isfinite(norm_x)) return std::nullopt;
  const float clamped = std::clamp(norm_x, 0.0f, 1.0f);
  const float logical = rtl ? (1.0f - clamped) : clamped;
  const auto idx = static_cast<size_t>(std::floor(logical * static_cast<float>(count)));
  return std::min(idx, count - 1u);
}

/// Hit-tests `local_x` in `[0, width]` against `count` equal-width segments, returning the enabled segment index.
[[nodiscard]] inline std::optional<size_t> hit_test_segment(float local_x, float width, size_t count,
                                                            uint32_t disabled_mask, bool rtl,
                                                            bool control_disabled = false) noexcept {
  if (control_disabled || count == 0u || !std::isfinite(local_x) || !std::isfinite(width) || width <= 0.0f ||
      local_x < 0.0f || local_x > width) {
    return std::nullopt;
  }
  const size_t n = std::min(count, kMaxSegments);
  const auto idx = segment_index_from_norm(local_x / width, n, rtl);
  if (!idx.has_value() || (disabled_mask & (1u << *idx)) != 0u) return std::nullopt;
  return idx;
}

}  // namespace nv::segmented_control
