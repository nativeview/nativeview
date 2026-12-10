// Portable text and UTF-16/CRLF selection offset helpers shared by text-input leaves and tests.
#pragma once

#include <algorithm>
#include <array>
#include <charconv>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>
#include <utility>

namespace nv::text_input {

/// Locale-independent decimal formatting for assistive `SetNumericValue`; returns empty for NaN/Inf.
[[nodiscard]] inline std::string format_numeric_value(double v) {
  if (!std::isfinite(v)) return {};
  char buf[64]{};
  const auto [ptr, ec] = std::to_chars(buf, buf + sizeof(buf), v);
  return ec == std::errc{} ? std::string(buf, static_cast<size_t>(ptr - buf)) : std::string{};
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

/// Converts a Unicode scalar-value index in UTF-8 `utf8` into a UTF-16 code-unit offset.
[[nodiscard]] inline size_t utf16_offset_for_char_index(std::string_view utf8, size_t target_chars) noexcept {
  size_t i = 0u, chars = 0u, u16 = 0u;
  while (i < utf8.size() && chars < target_chars) {
    const auto lead = static_cast<unsigned char>(utf8[i]);
    const size_t step = (lead & 0x80u) == 0u ? 1u : (lead & 0xE0u) == 0xC0u ? 2u : (lead & 0xF0u) == 0xE0u ? 3u : 4u;
    u16 += step == 4u ? 2u : 1u;
    i += std::min(step, utf8.size() - i);
    ++chars;
  }
  return u16;
}

/// Maps a UTF-16 offset in `\n`-normalized `lf_utf8` to the UTF-16 offset in a Win32 multiline
/// `EDIT` control whose bare `\n` line breaks are expanded to `\r\n`.
[[nodiscard]] inline size_t crlf_utf16_offset_from_lf(std::string_view lf_utf8, size_t lf_u16) noexcept {
  size_t i = 0u, cur_lf = 0u, cur_crlf = 0u;
  while (i < lf_utf8.size() && cur_lf < lf_u16) {
    const auto lead = static_cast<unsigned char>(lf_utf8[i]);
    if (lead == '\n' && (i == 0u || lf_utf8[i - 1u] != '\r')) {
      cur_lf += 1u;
      cur_crlf += 2u;
      ++i;
      continue;
    }
    const size_t step = (lead & 0x80u) == 0u ? 1u : (lead & 0xE0u) == 0xC0u ? 2u : (lead & 0xF0u) == 0xE0u ? 3u : 4u;
    const size_t units = step == 4u ? 2u : 1u;
    const size_t take = std::min(units, lf_u16 - cur_lf);
    cur_lf += take;
    cur_crlf += take;
    i += std::min(step, lf_utf8.size() - i);
  }
  return cur_crlf;
}

/// Inverse of `crlf_utf16_offset_from_lf`: maps a Win32 multiline `EDIT` `EM_GETSEL` UTF-16 offset
/// back to the UTF-16 offset in `\n`-normalized `lf_utf8` (an index between `\r` and `\n` snaps
/// cleanly before `\n`).
[[nodiscard]] inline size_t lf_utf16_offset_from_crlf(std::string_view lf_utf8, size_t crlf_u16) noexcept {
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
    const size_t step = (lead & 0x80u) == 0u ? 1u : (lead & 0xE0u) == 0xC0u ? 2u : (lead & 0xF0u) == 0xE0u ? 3u : 4u;
    const size_t units = step == 4u ? 2u : 1u;
    const size_t take = std::min(units, crlf_u16 - cur_crlf);
    cur_lf += take;
    cur_crlf += take;
    i += std::min(step, lf_utf8.size() - i);
  }
  return cur_lf;
}

/// Sentinel written into `NvEvent::payload[2]` when `payload[0..2]` carry an explicit
/// `TextSelection` (`[anchor_utf8, focus_utf8, 1, 0, 0, 0]`).
inline constexpr uint32_t kTextInputEventSelectionPresent = 1u;

/// Directional UTF-8 byte selection range inside a `nv.text_input` buffer.
struct TextSelection {
  uint32_t anchor = 0u;
  uint32_t focus = 0u;

  [[nodiscard]] constexpr bool is_collapsed() const noexcept { return anchor == focus; }

  [[nodiscard]] constexpr TextSelection ordered() const noexcept {
    return anchor <= focus ? *this : TextSelection{focus, anchor};
  }

  friend constexpr bool operator==(const TextSelection&, const TextSelection&) = default;
};

/// Encodes `sel` into the 6-word inline event payload `[anchor, focus, 1, 0, 0, 0]`.
[[nodiscard]] constexpr std::array<uint32_t, 6> encode_selection_payload(TextSelection sel) noexcept {
  return {sel.anchor, sel.focus, kTextInputEventSelectionPresent, 0u, 0u, 0u};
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

/// Clamps both `anchor` and `focus` of `sel` down to valid UTF-8 scalar boundaries in `utf8`.
[[nodiscard]] constexpr TextSelection clamp_text_selection(std::string_view utf8, TextSelection sel) noexcept {
  return TextSelection{
      static_cast<uint32_t>(floor_utf8_char_boundary(utf8, sel.anchor)),
      static_cast<uint32_t>(floor_utf8_char_boundary(utf8, sel.focus)),
  };
}

/// Converts a UTF-8 byte offset in `utf8` to a UTF-16 code-unit offset with zero allocations.
/// Out-of-bounds or mid-codepoint offsets clamp down via `floor_utf8_char_boundary`.
[[nodiscard]] constexpr size_t utf8_byte_to_utf16_offset(std::string_view utf8, size_t byte_offset) noexcept {
  const size_t clamped = floor_utf8_char_boundary(utf8, byte_offset);
  size_t i = 0u, u16 = 0u;
  while (i < clamped) {
    const auto lead = static_cast<unsigned char>(utf8[i]);
    const size_t step = (lead & 0x80u) == 0u ? 1u : (lead & 0xE0u) == 0xC0u ? 2u : (lead & 0xF0u) == 0xE0u ? 3u : 4u;
    const size_t take = std::min(step, clamped - i);
    u16 += (step == 4u && take == 4u) ? 2u : 1u;
    i += take;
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
    const auto lead = static_cast<unsigned char>(utf8[i]);
    const size_t step = (lead & 0x80u) == 0u ? 1u : (lead & 0xE0u) == 0xC0u ? 2u : (lead & 0xF0u) == 0xE0u ? 3u : 4u;
    const size_t take = std::min(step, utf8.size() - i);
    const size_t units = (step == 4u && take == 4u) ? 2u : 1u;
    if (u16 + units > utf16_offset) return i;
    u16 += units;
    i += take;
  }
  return utf8.size();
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
