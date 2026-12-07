// Zero-allocation C++20 wire decoder for `nv.res.text_input_spans` shared by desktop C++ leaves
// (GTK4, Qt Widgets/Quick, Windows Win32/D2D, Apple ObjC++).
#pragma once

#include "nv/text_input/nv_text_input_spans_policy.generated.h"

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <vector>

namespace nv::text_input {

/// Number of little-endian `uint32_t` header words (`[count, hash_lo, hash_hi]`).
inline constexpr size_t kSpansHeaderWords = 3u;
/// Number of little-endian `uint32_t` words per span entry.
inline constexpr size_t kSpanEntryWords = 5u;
/// Maximum explicit CSS font weight (`0` = inherit, `1..=1000` = explicit weight).
inline constexpr uint16_t kMaxSpanFontWeight = 1000u;

/// Bitmask of all known `NV_TEXT_INPUT_SPAN_FLAG_*` bits.
inline constexpr uint16_t kKnownSpanFlagsMask =
    static_cast<uint16_t>(NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE |
                          NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH | NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE);

/// One decoded styled UTF-8 byte span from `nv.res.text_input_spans`.
struct TextInputSpan {
  uint32_t start_byte = 0u;
  uint32_t end_byte = 0u;
  uint32_t color_rgba = 0u;
  uint32_t background_rgba = 0u;
  uint16_t font_weight = 0u;
  uint16_t flags = 0u;

  [[nodiscard]] constexpr bool italic() const noexcept {
    return (flags & static_cast<uint16_t>(NV_TEXT_INPUT_SPAN_FLAG_ITALIC)) != 0u;
  }
  [[nodiscard]] constexpr bool underline() const noexcept {
    return (flags & static_cast<uint16_t>(NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE)) != 0u;
  }
  [[nodiscard]] constexpr bool strikethrough() const noexcept {
    return (flags & static_cast<uint16_t>(NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH)) != 0u;
  }
  [[nodiscard]] constexpr bool monospace() const noexcept {
    return (flags & static_cast<uint16_t>(NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE)) != 0u;
  }

  friend bool operator==(const TextInputSpan&, const TextInputSpan&) = default;
};

/// Decoded `nv.res.text_input_spans` resource payload plus its 64-bit `xxh64` content hash.
struct DecodedTextInputSpans {
  uint64_t content_hash = 0u;
  std::vector<TextInputSpan> spans;

  friend bool operator==(const DecodedTextInputSpans&, const DecodedTextInputSpans&) = default;
};

/// Decodes raw little-endian bytes of an `nv.res.text_input_spans` flat resource.
/// Returns `std::nullopt` if truncated, misaligned, out-of-order, overlapping, or exceeding limits.
[[nodiscard]] inline std::optional<DecodedTextInputSpans> decode_text_input_spans(
    std::span<const uint8_t> bytes) {
  if ((bytes.size() % sizeof(uint32_t)) != 0u) return std::nullopt;
  const size_t total_words = bytes.size() / sizeof(uint32_t);
  if (total_words < kSpansHeaderWords) return std::nullopt;

  auto read_u32 = [&](size_t word_idx) noexcept -> uint32_t {
    uint32_t v = 0u;
    std::memcpy(&v, bytes.data() + word_idx * sizeof(uint32_t), sizeof(uint32_t));
    return v;
  };

  const uint32_t count = read_u32(0u);
  if (count > NV_MAX_TEXT_INPUT_SPANS) return std::nullopt;
  if (total_words != kSpansHeaderWords + static_cast<size_t>(count) * kSpanEntryWords) {
    return std::nullopt;
  }

  DecodedTextInputSpans out;
  out.content_hash = static_cast<uint64_t>(read_u32(1u)) | (static_cast<uint64_t>(read_u32(2u)) << 32u);
  out.spans.reserve(count);

  uint32_t prev_end = 0u;
  for (uint32_t i = 0u; i < count; ++i) {
    const size_t base = kSpansHeaderWords + static_cast<size_t>(i) * kSpanEntryWords;
    const uint32_t start_byte = read_u32(base + 0u);
    const uint32_t end_byte = read_u32(base + 1u);
    const uint32_t color_rgba = read_u32(base + 2u);
    const uint32_t background_rgba = read_u32(base + 3u);
    const uint32_t style_word = read_u32(base + 4u);
    const uint16_t font_weight = static_cast<uint16_t>(style_word & 0xFFFFu);
    const uint16_t flags = static_cast<uint16_t>((style_word >> 16u) & 0xFFFFu);
    if (start_byte >= end_byte || (i > 0u && start_byte < prev_end) ||
        font_weight > kMaxSpanFontWeight || (flags & ~kKnownSpanFlagsMask) != 0u) {
      return std::nullopt;
    }
    prev_end = end_byte;
    out.spans.push_back(TextInputSpan{
        .start_byte = start_byte,
        .end_byte = end_byte,
        .color_rgba = color_rgba,
        .background_rgba = background_rgba,
        .font_weight = font_weight,
        .flags = flags,
    });
  }
  return out;
}

}  // namespace nv::text_input
