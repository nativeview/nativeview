// Zero-allocation C++20 wire decoder and UTF-8/UTF-16 range clamping for `nv.res.text_input_spans`,
// shared by desktop C++ leaves (GTK4, Qt Widgets/Quick, Windows Win32/D2D, Apple ObjC++).
#pragma once

#include "nv/text_input/nv_text_input_spans_policy.generated.h"
#include "nv/text_input/nv_text_input_tables.generated.h"

#include <nv/host/xxh64.hpp>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::text_input {

/// Number of little-endian `uint32_t` header words (`[count, hash_lo, hash_hi]`).
inline constexpr size_t kSpansHeaderWords = NV_TEXT_INPUT_SPANS_HEADER_WORDS;
/// Number of little-endian `uint32_t` words per span entry.
inline constexpr size_t kSpanEntryWords = NV_TEXT_INPUT_SPAN_ENTRY_WORDS;
/// Maximum explicit CSS font weight (`0` = inherit, `1..=1000` = explicit weight).
inline constexpr uint16_t kMaxSpanFontWeight = static_cast<uint16_t>(NV_MAX_TEXT_INPUT_SPAN_FONT_WEIGHT);

/// Bitmask of all known `NV_TEXT_INPUT_SPAN_FLAG_*` bits.
inline constexpr uint16_t kKnownSpanFlagsMask =
    static_cast<uint16_t>(NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE |
                          NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH | NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE);

/// Packed little-endian RGBA8888 channel extractors (`r | g<<8 | b<<16 | a<<24`).
[[nodiscard]] constexpr uint8_t span_rgba_r(uint32_t rgba) noexcept { return static_cast<uint8_t>(rgba & 0xFFu); }
[[nodiscard]] constexpr uint8_t span_rgba_g(uint32_t rgba) noexcept {
  return static_cast<uint8_t>((rgba >> 8u) & 0xFFu);
}
[[nodiscard]] constexpr uint8_t span_rgba_b(uint32_t rgba) noexcept {
  return static_cast<uint8_t>((rgba >> 16u) & 0xFFu);
}
[[nodiscard]] constexpr uint8_t span_rgba_a(uint32_t rgba) noexcept {
  return static_cast<uint8_t>((rgba >> 24u) & 0xFFu);
}

/// One decoded styled UTF-8 byte span from `nv.res.text_input_spans`.
struct TextInputSpan {
  uint32_t start_byte = 0u;
  uint32_t end_byte = 0u;
  uint32_t color_rgba = 0u;
  uint32_t background_rgba = 0u;
  uint16_t font_weight = 0u;
  uint16_t flags = 0u;

  [[nodiscard]] constexpr bool has_color() const noexcept {
    return color_rgba != 0u && span_rgba_a(color_rgba) != 0u;
  }
  [[nodiscard]] constexpr bool has_background() const noexcept {
    return background_rgba != 0u && span_rgba_a(background_rgba) != 0u;
  }
  [[nodiscard]] constexpr bool has_style() const noexcept {
    return has_color() || has_background() || font_weight != 0u || flags != 0u;
  }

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

  const uint64_t stored_hash =
      static_cast<uint64_t>(read_u32(1u)) | (static_cast<uint64_t>(read_u32(2u)) << 32u);
  const uint64_t expected_hash =
      host::xxh64(bytes.subspan(kSpansHeaderWords * sizeof(uint32_t)), NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND);
  if (stored_hash != expected_hash) return std::nullopt;

  DecodedTextInputSpans out;
  out.content_hash = stored_hash;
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

/// Returns `true` when `idx` lies on a UTF-8 code-point boundary in `text` (matching Rust `str::is_char_boundary`).
[[nodiscard]] constexpr bool is_utf8_char_boundary(std::string_view text, size_t idx) noexcept {
  return idx == text.size() || (idx < text.size() && (static_cast<unsigned char>(text[idx]) & 0xC0u) != 0x80u);
}

/// Clamps UTF-8 byte range `[start_byte, end_byte)` to valid UTF-8 char boundaries inside `text`.
/// Rounds `start` up and `end` down (matching Rust `clamp_span_to_text`), preserving non-overlapping
/// monotonic order across adjacent spans. Returns `std::nullopt` when the clamped range is empty.
[[nodiscard]] inline std::optional<std::pair<uint32_t, uint32_t>> clamp_span_to_utf8(
    std::string_view text, uint32_t start_byte, uint32_t end_byte) noexcept {
  const size_t len = text.size();
  if (len == 0u || start_byte >= end_byte) return std::nullopt;
  size_t start = std::min<size_t>(start_byte, len);
  size_t end = std::min<size_t>(end_byte, len);
  if (start >= end) return std::nullopt;
  while (start < end && !is_utf8_char_boundary(text, start)) ++start;
  while (end > start && !is_utf8_char_boundary(text, end)) --end;
  if (start >= end) return std::nullopt;
  return std::pair<uint32_t, uint32_t>{static_cast<uint32_t>(start), static_cast<uint32_t>(end)};
}

/// Returns `true` when `raw` normalized for `\r\n` and lone `\r` -> `\n` equals `lf_normalized`
/// (zero allocations; used by CRLF-normalizing controls such as `QPlainTextEdit` and `RICHEDIT50W`).
[[nodiscard]] constexpr bool equals_crlf_normalized(std::string_view raw,
                                                    std::string_view lf_normalized) noexcept {
  size_t i = 0u;
  size_t j = 0u;
  const size_t n = raw.size();
  const size_t m = lf_normalized.size();
  while (i < n && j < m) {
    char c = raw[i++];
    if (c == '\r') {
      if (i < n && raw[i] == '\n') ++i;
      c = '\n';
    }
    if (c != lf_normalized[j++]) return false;
  }
  return i == n && j == m;
}

/// Monotonic O(N) cursor mapping sorted UTF-8 byte offsets into both Unicode scalar indices
/// (`char_pos`, for GTK `GtkTextBuffer`) and UTF-16 code-unit offsets (`utf16_pos`, for Qt/Win32).
/// Matches WHATWG / `nv::host::utf8_to_utf16_lossy` maximal-subpart decoding on ill-formed UTF-8.
/// When `crlf_normalized` is `true`, each `\r\n` sequence advances 2 UTF-8 bytes while emitting
/// 1 character / 1 UTF-16 code unit (matching `QPlainTextEdit` and `RICHEDIT50W`).
struct Utf8OffsetCursor {
  std::string_view text;
  bool crlf_normalized = false;
  size_t byte_pos = 0u;
  size_t char_pos = 0u;
  size_t utf16_pos = 0u;

  explicit constexpr Utf8OffsetCursor(std::string_view s, bool crlf = false) noexcept
      : text(s), crlf_normalized(crlf) {}

  constexpr void advance_to_byte(size_t target_byte) noexcept {
    const size_t limit = std::min(target_byte, text.size());
    while (byte_pos < limit) {
      const auto lead = static_cast<unsigned char>(text[byte_pos]);
      if (lead < 0x80u) {
        if (crlf_normalized && lead == '\r' && byte_pos + 1u < text.size() && text[byte_pos + 1u] == '\n') {
          ++byte_pos;
          continue;
        }
        ++byte_pos;
        ++char_pos;
        ++utf16_pos;
        continue;
      }
      size_t need = 0u;
      unsigned char lo = 0x80u, hi = 0xBFu;
      if (lead >= 0xC2u && lead <= 0xDFu) {
        need = 1u;
      } else if (lead >= 0xE0u && lead <= 0xEFu) {
        need = 2u;
        if (lead == 0xE0u) lo = 0xA0u;
        if (lead == 0xEDu) hi = 0x9Fu;
      } else if (lead >= 0xF0u && lead <= 0xF4u) {
        need = 3u;
        if (lead == 0xF0u) lo = 0x90u;
        if (lead == 0xF4u) hi = 0x8Fu;
      }
      ++byte_pos;
      size_t got = 0u;
      while (got < need && byte_pos < limit) {
        const auto c = static_cast<unsigned char>(text[byte_pos]);
        if (c < lo || c > hi) break;
        ++byte_pos;
        lo = 0x80u;
        hi = 0xBFu;
        ++got;
      }
      ++char_pos;
      utf16_pos += (need == 3u && got == 3u) ? 2u : 1u;
    }
  }
};

/// Clamps UTF-8 byte range `[start_byte, end_byte)` in `text` and converts it to a UTF-16 code-unit
/// range `[start_u16, end_u16)` (`start_u16 < end_u16`), or `std::nullopt` when empty.
[[nodiscard]] inline std::optional<std::pair<uint32_t, uint32_t>> clamp_span_to_utf16(
    std::string_view text, uint32_t start_byte, uint32_t end_byte) noexcept {
  const auto utf8 = clamp_span_to_utf8(text, start_byte, end_byte);
  if (!utf8) return std::nullopt;
  Utf8OffsetCursor cur(text);
  cur.advance_to_byte(utf8->first);
  const size_t s16 = cur.utf16_pos;
  cur.advance_to_byte(utf8->second);
  const size_t e16 = cur.utf16_pos;
  if (s16 >= e16 || e16 > std::numeric_limits<uint32_t>::max()) return std::nullopt;
  return std::pair<uint32_t, uint32_t>{static_cast<uint32_t>(s16), static_cast<uint32_t>(e16)};
}

/// One clamped UTF-16 code-unit span paired with its decoded style attributes.
struct Utf16SpanRange {
  uint32_t start_u16 = 0u;
  uint32_t end_u16 = 0u;
  TextInputSpan style{};

  friend bool operator==(const Utf16SpanRange&, const Utf16SpanRange&) = default;
};

/// Maps canonical `spans` onto clamped UTF-16 code-unit ranges of `text` in a single O(N + S) pass,
/// skipping unstyled or empty-after-clamping spans. Set `crlf_normalized = true` when mapping
/// raw CRLF-bearing app text onto `\n`/`\r`-normalized native controls (`QPlainTextEdit`, `RICHEDIT50W`).
[[nodiscard]] inline std::vector<Utf16SpanRange> map_spans_to_utf16(
    std::string_view text, std::span<const TextInputSpan> spans, bool crlf_normalized = false) {
  std::vector<Utf16SpanRange> out;
  if (text.empty() || spans.empty()) return out;
  out.reserve(spans.size());
  Utf8OffsetCursor cur(text, crlf_normalized);
  for (const TextInputSpan& span : spans) {
    if (!span.has_style()) continue;
    const auto clamped = clamp_span_to_utf8(text, span.start_byte, span.end_byte);
    if (!clamped) continue;
    if (clamped->first < cur.byte_pos) cur = Utf8OffsetCursor(text, crlf_normalized);
    cur.advance_to_byte(clamped->first);
    const size_t s16 = cur.utf16_pos;
    cur.advance_to_byte(clamped->second);
    const size_t e16 = cur.utf16_pos;
    if (s16 < e16 && e16 <= std::numeric_limits<uint32_t>::max()) {
      out.push_back(Utf16SpanRange{static_cast<uint32_t>(s16), static_cast<uint32_t>(e16), span});
    }
  }
  return out;
}

}  // namespace nv::text_input
