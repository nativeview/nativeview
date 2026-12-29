// NV host runtime: locale-independent ASCII character classes and string helpers for protocol
// text (URL schemes, CSS keywords, accelerators, ARIA IDREFS). `<cctype>` follows the C locale,
// which a host process may change (`setlocale`, toolkit initialization), so security and parsing
// decisions never use it.
#pragma once

#include "api.h"

#include <cstddef>
#include <string>
#include <string_view>
#include <vector>

namespace nv::host {

[[nodiscard]] constexpr bool ascii_alpha(char c) noexcept { return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'); }
[[nodiscard]] constexpr bool ascii_digit(char c) noexcept { return c >= '0' && c <= '9'; }
[[nodiscard]] constexpr bool ascii_alnum(char c) noexcept { return ascii_alpha(c) || ascii_digit(c); }
[[nodiscard]] constexpr char ascii_lower(char c) noexcept { return c >= 'A' && c <= 'Z' ? static_cast<char>(c - 'A' + 'a') : c; }
[[nodiscard]] constexpr char ascii_upper(char c) noexcept { return c >= 'a' && c <= 'z' ? static_cast<char>(c - 'a' + 'A') : c; }

/// WHATWG "ASCII whitespace": TAB, LF, FF, CR, SPACE (HTML attribute lists, CSS, ARIA IDREFS).
/// Unlike `std::isspace` it never matches `\v` and never depends on the C locale.
[[nodiscard]] constexpr bool ascii_is_ws(char c) noexcept {
  return c == ' ' || c == '\t' || c == '\n' || c == '\f' || c == '\r';
}

/// C0 control or DEL (`0x00..0x1F`, `0x7F`).
[[nodiscard]] constexpr bool ascii_control(char c) noexcept {
  const auto u = static_cast<unsigned char>(c);
  return u < 0x20u || u == 0x7Fu;
}

[[nodiscard]] constexpr bool ascii_has_control(std::string_view s) noexcept {
  for (const char c : s) {
    if (ascii_control(c)) return true;
  }
  return false;
}

/// Returns true iff `s` contains an embedded NUL byte (`'\0'`).
[[nodiscard]] constexpr bool ascii_has_nul(std::string_view s) noexcept {
  return s.find('\0') != std::string_view::npos;
}

/// `s` without leading and trailing ASCII whitespace (`ascii_is_ws`).
[[nodiscard]] constexpr std::string_view ascii_trim_ws(std::string_view s) noexcept {
  while (!s.empty() && ascii_is_ws(s.front())) s.remove_prefix(1u);
  while (!s.empty() && ascii_is_ws(s.back())) s.remove_suffix(1u);
  return s;
}

/// `s` without leading and trailing space, tab, CR, or LF (excluding `\f`).
[[nodiscard]] constexpr std::string_view ascii_trim_line_ws(std::string_view s) noexcept {
  auto is_line_ws = [](char c) constexpr noexcept {
    return c == ' ' || c == '\t' || c == '\r' || c == '\n';
  };
  while (!s.empty() && is_line_ws(s.front())) s.remove_prefix(1u);
  while (!s.empty() && is_line_ws(s.back())) s.remove_suffix(1u);
  return s;
}

/// `s` without leading U+0020 SPACE only (URL values, where other whitespace is a control
/// character the caller rejects).
[[nodiscard]] constexpr std::string_view ascii_trim_leading_spaces(std::string_view s) noexcept {
  while (!s.empty() && s.front() == ' ') s.remove_prefix(1u);
  return s;
}

/// `s` without leading and trailing U+0020 SPACE only (command-line / URL values).
[[nodiscard]] constexpr std::string_view ascii_trim_spaces(std::string_view s) noexcept {
  s = ascii_trim_leading_spaces(s);
  while (!s.empty() && s.back() == ' ') s.remove_suffix(1u);
  return s;
}

/// ASCII case-insensitive equality (bytes >= 0x80 compare exactly).
[[nodiscard]] constexpr bool ascii_iequals(std::string_view a, std::string_view b) noexcept {
  if (a.size() != b.size()) return false;
  for (size_t i = 0; i < a.size(); ++i) {
    if (ascii_lower(a[i]) != ascii_lower(b[i])) return false;
  }
  return true;
}

/// ASCII case-insensitive prefix test (bytes >= 0x80 compare exactly).
[[nodiscard]] constexpr bool ascii_starts_with_ci(std::string_view s, std::string_view prefix) noexcept {
  return s.size() >= prefix.size() && ascii_iequals(s.substr(0u, prefix.size()), prefix);
}

/// ASCII case-insensitive substring test (bytes >= 0x80 compare exactly); false for an empty needle.
[[nodiscard]] constexpr bool ascii_contains_ci(std::string_view s, std::string_view needle) noexcept {
  if (needle.empty()) return false;
  for (; s.size() >= needle.size(); s.remove_prefix(1u)) {
    if (ascii_starts_with_ci(s, needle)) return true;
  }
  return false;
}

/// Value of hex digit `c`, or -1.
[[nodiscard]] constexpr int ascii_hex(char c) noexcept { return nv_ascii_hex(static_cast<uint8_t>(c)); }

/// `s` with `A-Z` folded to `a-z` (bytes >= 0x80 unchanged).
[[nodiscard]] inline std::string ascii_to_lower(std::string_view s) {
  std::string out(s);
  for (char& c : out) c = ascii_lower(c);
  return out;
}

/// `s` with `a-z` folded to `A-Z` (bytes >= 0x80 unchanged).
[[nodiscard]] inline std::string ascii_to_upper(std::string_view s) {
  std::string out(s);
  for (char& c : out) c = ascii_upper(c);
  return out;
}

/// Non-empty tokens of `s` separated by ASCII whitespace (an ARIA / HTML IDREFS list).
[[nodiscard]] inline std::vector<std::string_view> split_ascii_ws(std::string_view s) {
  std::vector<std::string_view> out;
  size_t i = 0u;
  while (i < s.size()) {
    while (i < s.size() && ascii_is_ws(s[i])) ++i;
    const size_t start = i;
    while (i < s.size() && !ascii_is_ws(s[i])) ++i;
    if (i > start) out.push_back(s.substr(start, i - start));
  }
  return out;
}

/// Joins `base` and `suffix` with `sep`, stripping redundant trailing separators from `base` and
/// leading separators from `suffix` while preserving POSIX `/` and Windows UNC (`\\`) / drive
/// (`C:\`, `C:/`) roots. For POSIX (`sep == '/'`), literal `\` characters are preserved.
[[nodiscard]] inline std::string join_path_with_sep(
    std::string_view base, std::string_view suffix, char sep) {
  if (suffix.empty()) return std::string(base);
  if (base.empty()) return std::string(suffix);
  const auto is_sep = [sep](char c) noexcept { return c == sep || (sep == '\\' && c == '/'); };
  const auto is_unc_root = [sep, is_sep](std::string_view s) noexcept {
    return sep == '\\' && s.size() == 2u && is_sep(s[0]) && is_sep(s[1]);
  };
  const auto is_drive_root = [sep, is_sep](std::string_view s) noexcept {
    return sep == '\\' && s.size() == 3u && s[1] == ':' && is_sep(s[2]);
  };
  while (base.size() > 1u && is_sep(base.back()) && !is_unc_root(base) && !is_drive_root(base)) {
    base.remove_suffix(1u);
  }
  while (!suffix.empty() && is_sep(suffix.front())) suffix.remove_prefix(1u);
  if (suffix.empty()) return std::string(base);
  std::string out;
  out.reserve(base.size() + 1u + suffix.size());
  out.append(base);
  if (!is_sep(out.back())) out.push_back(sep);
  out.append(suffix);
  return out;
}

}  // namespace nv::host
