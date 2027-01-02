// NV host runtime: UTF-8 <-> UTF-16 conversion (strict both ways, plus a lossy U+FFFD UTF-8
// decoder), for hosts whose strings are UTF-16 (JNI's `GetStringRegion` / `NewString`, which,
// unlike the `*UTF` calls, are not Modified UTF-8; Win32 `wchar_t` APIs).
#pragma once

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

#include "utf8.h"

namespace nv::host {

/// `true` for a UTF-16 unit that makes a paragraph right-to-left (Hebrew, Arabic and their
/// presentation forms, RLM).
[[nodiscard]] constexpr bool is_strong_rtl_unit(char16_t ch) noexcept {
  return (ch >= 0x0590u && ch <= 0x08FFu) || ch == 0x200Fu || (ch >= 0xFB1Du && ch <= 0xFDFFu) ||
         (ch >= 0xFE70u && ch <= 0xFEFFu);
}

/// `true` for a UTF-16 unit that makes a paragraph left-to-right (Latin, Greek, Cyrillic, CJK, Hangul,
/// LRM).
[[nodiscard]] constexpr bool is_strong_ltr_unit(char16_t ch) noexcept {
  return (ch >= u'A' && ch <= u'Z') || (ch >= u'a' && ch <= u'z') || (ch >= 0x00C0u && ch <= 0x02AFu) ||
         (ch >= 0x0370u && ch <= 0x052Fu) || ch == 0x200Eu || (ch >= 0x3040u && ch <= 0x9FFFu) ||
         (ch >= 0xAC00u && ch <= 0xD7AFu);
}

namespace utf16_detail {

/// Generic over the 16-bit code unit (`char16_t`, Win32 `wchar_t`) so neither needs a copy or an
/// aliasing cast into the other.
template <typename Unit>
[[nodiscard]] std::optional<std::string> to_utf8(std::basic_string_view<Unit> s) {
  static_assert(sizeof(Unit) == 2u, "UTF-16 code units are 16 bits");
  const auto unit = [&](size_t i) noexcept { return static_cast<uint32_t>(static_cast<uint16_t>(s[i])); };
  std::string out;
  out.reserve(s.size());
  for (size_t i = 0; i < s.size(); ++i) {
    uint32_t c = unit(i);
    if (c >= 0xD800u && c <= 0xDBFFu) {
      if (i + 1 >= s.size() || unit(i + 1) < 0xDC00u || unit(i + 1) > 0xDFFFu) return std::nullopt;
      c = 0x10000u + ((c - 0xD800u) << 10) + (unit(++i) - 0xDC00u);
    } else if (c >= 0xDC00u && c <= 0xDFFFu) {
      return std::nullopt;
    }
    if (c < 0x80u) {
      out.push_back(static_cast<char>(c));
    } else if (c < 0x800u) {
      out.push_back(static_cast<char>(0xC0u | (c >> 6)));
      out.push_back(static_cast<char>(0x80u | (c & 0x3Fu)));
    } else if (c < 0x10000u) {
      out.push_back(static_cast<char>(0xE0u | (c >> 12)));
      out.push_back(static_cast<char>(0x80u | ((c >> 6) & 0x3Fu)));
      out.push_back(static_cast<char>(0x80u | (c & 0x3Fu)));
    } else {
      out.push_back(static_cast<char>(0xF0u | (c >> 18)));
      out.push_back(static_cast<char>(0x80u | ((c >> 12) & 0x3Fu)));
      out.push_back(static_cast<char>(0x80u | ((c >> 6) & 0x3Fu)));
      out.push_back(static_cast<char>(0x80u | (c & 0x3Fu)));
    }
  }
  return out;
}

template <typename Unit>
[[nodiscard]] std::basic_string<Unit> from_utf8_lossy(std::string_view s) {
  static_assert(sizeof(Unit) == 2u, "UTF-16 code units are 16 bits");
  const auto* p = reinterpret_cast<const uint8_t*>(s.data());
  const size_t n = s.size();
  std::basic_string<Unit> out;
  out.reserve(n);
  for (size_t i = 0; i < n;) {
    const uint8_t b = p[i++];
    if (b < 0x80u) {
      out.push_back(static_cast<Unit>(b));
      continue;
    }
    // The lead byte fixes the sequence length and the valid range of the first continuation
    // byte (which rules out overlongs, surrogates, and code points above U+10FFFF).
    size_t need = 0;
    uint32_t c = 0;
    uint8_t lo = 0x80u, hi = 0xBFu;
    if (b >= 0xC2u && b <= 0xDFu) {
      need = 1, c = b & 0x1Fu;
    } else if (b >= 0xE0u && b <= 0xEFu) {
      need = 2, c = b & 0x0Fu;
      if (b == 0xE0u) lo = 0xA0u;
      if (b == 0xEDu) hi = 0x9Fu;
    } else if (b >= 0xF0u && b <= 0xF4u) {
      need = 3, c = b & 0x07u;
      if (b == 0xF0u) lo = 0x90u;
      if (b == 0xF4u) hi = 0x8Fu;
    }
    size_t got = 0;
    while (got < need && i < n && p[i] >= lo && p[i] <= hi) {
      c = (c << 6) | (p[i++] & 0x3Fu);
      lo = 0x80u, hi = 0xBFu;
      ++got;
    }
    if (need == 0 || got < need) {
      out.push_back(static_cast<Unit>(0xFFFDu));
    } else if (c >= 0x10000u) {
      c -= 0x10000u;
      out.push_back(static_cast<Unit>(0xD800u + (c >> 10)));
      out.push_back(static_cast<Unit>(0xDC00u + (c & 0x3FFu)));
    } else {
      out.push_back(static_cast<Unit>(c));
    }
  }
  return out;
}

[[nodiscard]] inline bool utf8_valid(std::string_view s) noexcept {
  return nv_utf8_valid(reinterpret_cast<const uint8_t*>(s.data()), s.size()) != 0;
}

}  // namespace utf16_detail

/// `s` as UTF-8, or `std::nullopt` when it holds a lone surrogate (not a Unicode string).
[[nodiscard]] inline std::optional<std::string> utf16_to_utf8(std::u16string_view s) {
  return utf16_detail::to_utf8(s);
}

/// `s` as UTF-16, each ill-formed subsequence replaced by one U+FFFD. Replacement follows the
/// Unicode "maximal subpart" practice (W3C/WHATWG `TextDecoder`, Rust `from_utf8_lossy`): a
/// truncated but otherwise valid prefix is one U+FFFD; any other invalid byte is one each.
[[nodiscard]] inline std::u16string utf8_to_utf16_lossy(std::string_view s) {
  return utf16_detail::from_utf8_lossy<char16_t>(s);
}

/// `s` as UTF-16, or `std::nullopt` when it is not well-formed UTF-8.
[[nodiscard]] inline std::optional<std::u16string> utf8_to_utf16(std::string_view s) {
  if (!utf16_detail::utf8_valid(s)) return std::nullopt;
  return utf8_to_utf16_lossy(s);  // identical to a strict decode on well-formed input
}

#if defined(_WIN32)
static_assert(sizeof(wchar_t) == sizeof(char16_t), "Win32 wchar_t is a UTF-16 code unit");

/// Win32 `wchar_t` counterparts of the `char16_t` conversions above (same semantics).
[[nodiscard]] inline std::wstring utf8_to_wstring_lossy(std::string_view s) {
  return utf16_detail::from_utf8_lossy<wchar_t>(s);
}

[[nodiscard]] inline std::optional<std::wstring> utf8_to_wstring(std::string_view s) {
  if (!utf16_detail::utf8_valid(s)) return std::nullopt;
  return utf8_to_wstring_lossy(s);
}

[[nodiscard]] inline std::optional<std::string> wstring_to_utf8(std::wstring_view s) {
  return utf16_detail::to_utf8(s);
}

/// `wstring_to_utf8`, or empty when `s` holds a lone surrogate.
[[nodiscard]] inline std::string wstring_to_utf8_or_empty(std::wstring_view s) {
  return wstring_to_utf8(s).value_or(std::string{});
}

/// Widens already-validated UTF-16 (`char16_t`) to `wchar_t` for `*W` Win32 APIs.
[[nodiscard]] inline std::wstring wstring_from_utf16(std::u16string_view s) {
  return std::wstring(s.begin(), s.end());
}
#endif

}  // namespace nv::host
