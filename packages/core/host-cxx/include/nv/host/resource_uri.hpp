// Which URI and asset strings a host may load (Rust `nativeview_codec::resource_uri_allowed`; the
// shared flat record vectors prove both equal).
#pragma once

#include <cstdint>
#include <string_view>

#include "ascii.hpp"

namespace nv::host {

namespace detail {
/// Whether valid UTF-8 `s` starts with U+FEFF or non-ASCII white space, which other parsers strip
/// before they look at the scheme.
[[nodiscard]] constexpr bool starts_with_unicode_space(std::string_view s) noexcept {
  const auto at = [&](size_t i) noexcept { return i < s.size() ? static_cast<uint8_t>(s[i]) : uint8_t{0}; };
  const uint8_t b1 = at(1u), b2 = at(2u);
  switch (at(0u)) {
    case 0xC2u: return b1 == 0x85u || b1 == 0xA0u;
    case 0xE1u: return b1 == 0x9Au && b2 == 0x80u;
    case 0xE2u:
      return (b1 == 0x80u && ((b2 >= 0x80u && b2 <= 0x8Au) || b2 == 0xA8u || b2 == 0xA9u || b2 == 0xAFu)) ||
             (b1 == 0x81u && b2 == 0x9Fu);
    case 0xE3u: return b1 == 0x80u && b2 == 0x80u;
    case 0xEFu: return b1 == 0xBBu && b2 == 0xBFu;
    default: return false;
  }
}
}  // namespace detail

/// Whether `uri` (valid UTF-8) is a URI or asset path that cannot run script or escape a CSS
/// string: not blank, no control characters, `)`, quotes, `\` or `</`, no Unicode white space in
/// front of the scheme, and not `javascript:`, `vbscript:`, `data:text/html` or
/// `data:application/xhtml`.
[[nodiscard]] constexpr bool resource_uri_allowed(std::string_view uri) noexcept {
  for (size_t i = 0u; i < uri.size(); ++i) {
    const char c = uri[i];
    if (ascii_control(c) || c == ')' || c == '"' || c == '\'' || c == '\\') return false;
    if (c == '<' && i + 1u < uri.size() && uri[i + 1u] == '/') return false;
  }
  uri = ascii_trim_leading_spaces(uri);
  if (uri.empty() || detail::starts_with_unicode_space(uri)) return false;
  if (ascii_starts_with_ci(uri, "javascript:") || ascii_starts_with_ci(uri, "vbscript:")) return false;
  if (!ascii_starts_with_ci(uri, "data:")) return true;
  const std::string_view mime = ascii_trim_leading_spaces(uri.substr(5u));
  return !ascii_starts_with_ci(mime, "text/html") && !ascii_starts_with_ci(mime, "application/xhtml");
}

}  // namespace nv::host
