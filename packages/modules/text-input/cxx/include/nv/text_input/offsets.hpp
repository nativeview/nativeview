// Portable text, selection, and UTF-8/UTF-16/UTF-32/CRLF offset helpers shared by text-input leaves and tests.
#pragma once

#include <algorithm>
#include <array>
#if defined(__APPLE__)
#include <cstdio>
#include <xlocale.h>
#else
#include <charconv>
#endif
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

#include "nv/text_input/nv_text_input_selection_policy.generated.h"

namespace nv::text_input {

/// Locale-independent decimal formatting for assistive `SetNumericValue`; returns empty for NaN/Inf.
[[nodiscard]] inline std::string format_numeric_value(double v) {
  if (!std::isfinite(v)) return {};
  char buf[64]{};
#if defined(__APPLE__)
  // `std::to_chars(..., double)` requires iOS/tvOS 16.3+; `snprintf_l(..., nullptr, ...)` uses the C locale on Darwin.
  const int n = snprintf_l(buf, sizeof(buf), nullptr, "%.17g", v);
  return (n > 0 && static_cast<size_t>(n) < sizeof(buf)) ? std::string(buf, static_cast<size_t>(n)) : std::string{};
#else
  const auto [ptr, ec] = std::to_chars(buf, buf + sizeof(buf), v);
  return ec == std::errc{} ? std::string(buf, static_cast<size_t>(ptr - buf)) : std::string{};
#endif
}

/// Strips `\r` and `\n` for single-line paste / assistive `SetValue` / `ReplaceSelectedText`.
[[nodiscard]] inline std::string sanitize_single_line(std::string_view raw) {
  std::string out;
  out.reserve(raw.size());
  for (const char c : raw) {
    if (c != '\r' && c != '\n') out.push_back(c);
  }
  return out;
}

/// Returns the byte length of the UTF-8 code point starting at `pos`, clamped to `utf8.size()`.
[[nodiscard]] constexpr size_t utf8_codepoint_len(std::string_view utf8, size_t pos) noexcept {
  if (pos >= utf8.size()) return 0u;
  const auto lead = static_cast<unsigned char>(utf8[pos]);
  size_t step = 1u;
  if ((lead & 0x80u) == 0u) {
    step = 1u;
  } else if ((lead & 0xE0u) == 0xC0u) {
    step = 2u;
  } else if ((lead & 0xF0u) == 0xE0u) {
    step = 3u;
  } else if ((lead & 0xF8u) == 0xF0u) {
    step = 4u;
  }
  return std::min(step, utf8.size() - pos);
}

/// Floors `byte_offset` down to a valid UTF-8 code-point boundary in `utf8` (matching Rust
/// `str::floor_char_boundary(byte_offset.min(utf8.len()))`).
[[nodiscard]] constexpr size_t floor_utf8_char_boundary(std::string_view utf8, size_t byte_offset) noexcept {
  size_t idx = std::min(byte_offset, utf8.size());
  while (idx > 0u && idx < utf8.size() && (static_cast<unsigned char>(utf8[idx]) & 0xC0u) == 0x80u) {
    --idx;
  }
  return idx;
}

/// Converts a UTF-8 byte offset in `utf8` to a UTF-16 code-unit offset with zero allocations.
/// Out-of-bounds or mid-codepoint offsets clamp down via `floor_utf8_char_boundary`.
[[nodiscard]] constexpr size_t utf8_byte_to_utf16_offset(std::string_view utf8, size_t byte_offset) noexcept {
  const size_t clamped = floor_utf8_char_boundary(utf8, byte_offset);
  size_t i = 0u, u16 = 0u;
  while (i < clamped) {
    const size_t step = utf8_codepoint_len(utf8, i);
    if (step == 0u || i + step > clamped) break;
    u16 += (step == 4u ? 2u : 1u);
    i += step;
  }
  return u16;
}

/// Converts a UTF-16 code-unit offset in `utf8` to a canonical UTF-8 byte offset with zero
/// allocations. Mid-surrogate offsets clamp down to the scalar's start byte; out-of-bounds clamp
/// to `utf8.size()`.
[[nodiscard]] constexpr size_t utf16_offset_to_utf8_byte(std::string_view utf8, size_t utf16_offset) noexcept {
  size_t i = 0u, u16 = 0u;
  while (i < utf8.size()) {
    if (u16 >= utf16_offset) return i;
    const size_t step = utf8_codepoint_len(utf8, i);
    const size_t units = (step == 4u ? 2u : 1u);
    if (u16 + units > utf16_offset) return i;
    u16 += units;
    i += step;
  }
  return utf8.size();
}

/// Converts a UTF-8 byte offset in `utf8` into a Unicode scalar-value (`char` / UTF-32) index.
/// Out-of-bounds and mid-codepoint offsets clamp down via `floor_utf8_char_boundary`.
[[nodiscard]] constexpr size_t utf8_byte_to_char_index(std::string_view utf8, size_t byte_offset) noexcept {
  const size_t clamped = floor_utf8_char_boundary(utf8, byte_offset);
  size_t i = 0u, chars = 0u;
  while (i < clamped) {
    const size_t step = utf8_codepoint_len(utf8, i);
    if (step == 0u || i + step > clamped) break;
    ++chars;
    i += step;
  }
  return chars;
}

/// Converts a Unicode scalar-value (`char` / UTF-32) index in `utf8` into a UTF-8 byte offset.
/// Out-of-bounds indices clamp to `utf8.size()`.
[[nodiscard]] constexpr size_t char_index_to_utf8_byte(std::string_view utf8, size_t char_index) noexcept {
  size_t i = 0u, chars = 0u;
  while (i < utf8.size() && chars < char_index) {
    i += utf8_codepoint_len(utf8, i);
    ++chars;
  }
  return i;
}

/// Converts a Unicode scalar-value index in UTF-8 `utf8` into a UTF-16 code-unit offset.
[[nodiscard]] constexpr size_t utf16_offset_for_char_index(std::string_view utf8, size_t target_chars) noexcept {
  size_t i = 0u, chars = 0u, u16 = 0u;
  while (i < utf8.size() && chars < target_chars) {
    const size_t step = utf8_codepoint_len(utf8, i);
    u16 += step == 4u ? 2u : 1u;
    i += step;
    ++chars;
  }
  return u16;
}

/// Maps a UTF-16 offset in `\n`-normalized `lf_utf8` to the UTF-16 offset in a Win32 multiline
/// `EDIT` control whose bare `\n` line breaks are expanded to `\r\n`.
[[nodiscard]] constexpr size_t crlf_utf16_offset_from_lf(std::string_view lf_utf8, size_t lf_u16) noexcept {
  size_t i = 0u, cur_lf = 0u, cur_crlf = 0u;
  while (i < lf_utf8.size() && cur_lf < lf_u16) {
    const auto lead = static_cast<unsigned char>(lf_utf8[i]);
    if (lead == '\n' && (i == 0u || lf_utf8[i - 1u] != '\r')) {
      cur_lf += 1u;
      cur_crlf += 2u;
      ++i;
      continue;
    }
    const size_t step = utf8_codepoint_len(lf_utf8, i);
    const size_t units = step == 4u ? 2u : 1u;
    const size_t take = std::min(units, lf_u16 - cur_lf);
    cur_lf += take;
    cur_crlf += take;
    i += step;
  }
  return cur_crlf;
}

/// Inverse of `crlf_utf16_offset_from_lf`: maps a Win32 multiline `EDIT` `EM_GETSEL` UTF-16 offset
/// back to the UTF-16 offset in `\n`-normalized `lf_utf8` (an index between `\r` and `\n` snaps
/// cleanly before `\n`).
[[nodiscard]] constexpr size_t lf_utf16_offset_from_crlf(std::string_view lf_utf8, size_t crlf_u16) noexcept {
  size_t i = 0u, cur_lf = 0u, cur_crlf = 0u;
  while (i < lf_utf8.size() && cur_crlf < crlf_u16) {
    const auto lead = static_cast<unsigned char>(lf_utf8[i]);
    if (lead == '\n' && (i == 0u || lf_utf8[i - 1u] != '\r')) {
      if (cur_crlf + 2u > crlf_u16) break;
      cur_crlf += 2u;
      cur_lf += 1u;
      ++i;
      continue;
    }
    const size_t step = utf8_codepoint_len(lf_utf8, i);
    const size_t units = step == 4u ? 2u : 1u;
    const size_t take = std::min(units, crlf_u16 - cur_crlf);
    cur_lf += take;
    cur_crlf += take;
    i += step;
  }
  return cur_lf;
}

/// Converts a UTF-8 byte offset in `\n`-normalized `lf_utf8` to a Win32 control UTF-16 offset
/// (`crlf = true` for plain multiline Win32 `EDIT`, `false` for single-line `EDIT` / `RICHEDIT50W`).
[[nodiscard]] constexpr size_t utf8_byte_to_win32_utf16(std::string_view lf_utf8, size_t byte_offset,
                                                        bool crlf) noexcept {
  const size_t lf_u16 = utf8_byte_to_utf16_offset(lf_utf8, byte_offset);
  return crlf ? crlf_utf16_offset_from_lf(lf_utf8, lf_u16) : lf_u16;
}

/// Converts a Win32 control UTF-16 offset back to a UTF-8 byte offset in `\n`-normalized `lf_utf8`.
[[nodiscard]] constexpr size_t win32_utf16_to_utf8_byte(std::string_view lf_utf8, size_t ctrl_u16,
                                                        bool crlf) noexcept {
  const size_t lf_u16 = crlf ? lf_utf16_offset_from_crlf(lf_utf8, ctrl_u16) : ctrl_u16;
  return utf16_offset_to_utf8_byte(lf_utf8, lf_u16);
}

/// Directional UTF-8 byte selection range inside a `nv.text_input` buffer.
struct TextSelection {
  uint32_t anchor = 0u;
  uint32_t focus = 0u;

  [[nodiscard]] constexpr bool is_collapsed() const noexcept { return anchor == focus; }
  [[nodiscard]] constexpr uint32_t min_offset() const noexcept { return anchor <= focus ? anchor : focus; }
  [[nodiscard]] constexpr uint32_t max_offset() const noexcept { return anchor <= focus ? focus : anchor; }

  [[nodiscard]] constexpr TextSelection ordered() const noexcept {
    return anchor <= focus ? *this : TextSelection{focus, anchor};
  }

  friend constexpr bool operator==(const TextSelection&, const TextSelection&) = default;
};

/// Encodes `sel` into the 6-word inline event payload `[anchor, focus, 1, 0, 0, 0]`.
[[nodiscard]] constexpr std::array<uint32_t, 6> encode_selection_payload(TextSelection sel) noexcept {
  return {sel.anchor, sel.focus, NV_TEXT_INPUT_EVENT_SELECTION_PRESENT, 0u, 0u, 0u};
}

/// Decodes an explicit `TextSelection` from a 6-word inline event payload, returning `std::nullopt`
/// when `payload[2] != NV_TEXT_INPUT_EVENT_SELECTION_PRESENT`.
[[nodiscard]] constexpr std::optional<TextSelection> decode_selection_payload(
    const std::array<uint32_t, 6>& payload) noexcept {
  if (payload[2u] != NV_TEXT_INPUT_EVENT_SELECTION_PRESENT) return std::nullopt;
  return TextSelection{payload[0u], payload[1u]};
}

/// Clamps both `anchor` and `focus` of `sel` down to valid UTF-8 scalar boundaries in `utf8`.
[[nodiscard]] constexpr TextSelection clamp_text_selection(std::string_view utf8, TextSelection sel) noexcept {
  return TextSelection{
      static_cast<uint32_t>(floor_utf8_char_boundary(utf8, sel.anchor)),
      static_cast<uint32_t>(floor_utf8_char_boundary(utf8, sel.focus)),
  };
}

/// Converts a directional UTF-8 `TextSelection` into ordered UTF-16 `[start_u16, end_u16]`.
[[nodiscard]] constexpr std::pair<size_t, size_t> text_selection_to_ordered_utf16(
    std::string_view utf8, TextSelection sel) noexcept {
  const size_t a = utf8_byte_to_utf16_offset(utf8, sel.anchor);
  const size_t f = utf8_byte_to_utf16_offset(utf8, sel.focus);
  return a <= f ? std::pair<size_t, size_t>{a, f} : std::pair<size_t, size_t>{f, a};
}

/// Converts a UTF-16 range `[start_u16, end_u16]` in `utf8` to canonical UTF-8 `TextSelection`.
[[nodiscard]] constexpr TextSelection utf16_range_to_text_selection(
    std::string_view utf8, size_t start_u16, size_t end_u16) noexcept {
  return TextSelection{
      static_cast<uint32_t>(utf16_offset_to_utf8_byte(utf8, start_u16)),
      static_cast<uint32_t>(utf16_offset_to_utf8_byte(utf8, end_u16)),
  };
}

}  // namespace nv::text_input
