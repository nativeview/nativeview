// Single-source C++20 WebView URL and bridge-message validation helpers matching
// `packages/modules/webview/src/policy.rs`.
#pragma once

#include <nv/host/xxh64.h>
#include <nv/webview/nv_webview_policy.generated.h>

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

namespace nv::webview_cxx {

inline constexpr size_t kMaxUrlBytes = static_cast<size_t>(NV_WEBVIEW_MAX_URL_BYTES);
inline constexpr size_t kMaxMessageBytes = static_cast<size_t>(NV_WEBVIEW_MAX_MESSAGE_BYTES);
inline constexpr size_t kMaxDataPartitionBytes =
    static_cast<size_t>(NV_WEBVIEW_MAX_DATA_PARTITION_BYTES);

[[nodiscard]] constexpr unsigned char ascii_lower(unsigned char c) noexcept {
  return (c >= 'A' && c <= 'Z') ? static_cast<unsigned char>(c + ('a' - 'A')) : c;
}

[[nodiscard]] inline bool starts_with_ignore_ascii_case(std::string_view s,
                                                        std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return false;
  for (size_t i = 0u; i < prefix.size(); ++i) {
    if (ascii_lower(static_cast<unsigned char>(s[i])) !=
        ascii_lower(static_cast<unsigned char>(prefix[i]))) {
      return false;
    }
  }
  return true;
}

[[nodiscard]] inline bool eq_ignore_ascii_case(std::string_view a, std::string_view b) noexcept {
  if (a.size() != b.size()) return false;
  return starts_with_ignore_ascii_case(a, b);
}

[[nodiscard]] inline bool has_valid_authority(std::string_view rest) noexcept {
  size_t end = 0u;
  while (end < rest.size() && rest[end] != '/' && rest[end] != '?' && rest[end] != '#') {
    if (rest[end] == ' ') return false;
    ++end;
  }
  return end > 0u;
}

/// Validates `url` against the NV WebView navigation allowlist and returns the trimmed slice.
///
/// Mirrors `nativeview_webview::policy::validate_webview_url` byte-for-byte:
/// - Rejects raw inputs exceeding `NV_WEBVIEW_MAX_URL_BYTES` before trimming leading spaces.
/// - Trims optional leading ASCII `' '` (`0x20`) only (never tabs, newlines, or trailing spaces).
/// - Rejects empty strings, ASCII control bytes (`< 0x20` or `0x7F`), and protocol-relative `//`.
/// - Allows only case-insensitive `https://<authority>`, `http://<authority>`, or `about:blank`.
[[nodiscard]] inline std::optional<std::string_view> validate_url(std::string_view url) noexcept {
  if (url.size() > kMaxUrlBytes) return std::nullopt;
  size_t off = 0u;
  while (off < url.size() && url[off] == ' ') ++off;
  const std::string_view trimmed = url.substr(off);
  if (trimmed.empty()) return std::nullopt;
  for (const char ch : trimmed) {
    const auto b = static_cast<unsigned char>(ch);
    if (b < 0x20u || b == 0x7Fu) return std::nullopt;
  }
  if (trimmed.size() >= 2u && trimmed[0] == '/' && trimmed[1] == '/') return std::nullopt;
  if (starts_with_ignore_ascii_case(trimmed, "https://")) {
    return has_valid_authority(trimmed.substr(8u)) ? std::optional<std::string_view>(trimmed)
                                                   : std::nullopt;
  }
  if (starts_with_ignore_ascii_case(trimmed, "http://")) {
    return has_valid_authority(trimmed.substr(7u)) ? std::optional<std::string_view>(trimmed)
                                                   : std::nullopt;
  }
  if (eq_ignore_ascii_case(trimmed, "about:blank")) {
    return trimmed;
  }
  return std::nullopt;
}

/// Convenience boolean predicate over `validate_url`.
[[nodiscard]] inline bool is_safe_url(std::string_view url) noexcept {
  return validate_url(url).has_value();
}

/// Validates `partition` against `nativeview_webview::policy::validate_data_partition`:
/// `1..=NV_WEBVIEW_MAX_DATA_PARTITION_BYTES` ASCII `[A-Za-z0-9._-]`, never `"."` or containing
/// `".."`.
[[nodiscard]] inline bool is_valid_data_partition(std::string_view partition) noexcept {
  if (partition.empty() || partition.size() > kMaxDataPartitionBytes) return false;
  if (partition == ".") return false;
  bool prev_dot = false;
  for (const char ch : partition) {
    const auto b = static_cast<unsigned char>(ch);
    const bool is_alnum =
        (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z') || (b >= '0' && b <= '9');
    if (!(is_alnum || b == '.' || b == '_' || b == '-')) return false;
    if (b == '.') {
      if (prev_dot) return false;
      prev_dot = true;
    } else {
      prev_dot = false;
    }
  }
  return true;
}

/// Returns `true` when `partition` is valid, then derives a case-distinct, <= 64-byte,
/// filesystem/WebView2-safe key `nv_part_<lower_prefix>_<xxh64>` (never ending in `.`,
/// never matching Windows reserved device names).
[[nodiscard]] inline std::string format_partition_key(std::string_view partition) {
  static constexpr char kHex[] = "0123456789abcdef";
  const uint64_t hash =
      nv_xxh64(reinterpret_cast<const uint8_t*>(partition.data()), partition.size(), 0u);
  const size_t prefix_len = partition.size() < 39u ? partition.size() : 39u;
  std::string out;
  out.reserve(8u + prefix_len + 1u + 16u);
  out += "nv_part_";
  for (size_t i = 0u; i < prefix_len; ++i) {
    out.push_back(static_cast<char>(ascii_lower(static_cast<unsigned char>(partition[i]))));
  }
  out.push_back('_');
  for (int shift = 60; shift >= 0; shift -= 4) {
    out.push_back(kHex[(hash >> static_cast<unsigned>(shift)) & 0xFu]);
  }
  return out;
}

/// Returns `true` when `body` fits within `NV_WEBVIEW_MAX_MESSAGE_BYTES`.
[[nodiscard]] inline bool is_valid_message_body(std::string_view body) noexcept {
  return body.size() <= kMaxMessageBytes;
}

/// Bounds an inbound page script message to at most `NV_WEBVIEW_MAX_MESSAGE_BYTES` on a UTF-8
/// character boundary.
[[nodiscard]] inline std::string_view clamp_message_body(std::string_view body) noexcept {
  if (body.size() <= kMaxMessageBytes) return body;
  size_t end = kMaxMessageBytes;
  while (end > 0u && (static_cast<unsigned char>(body[end]) & 0xC0u) == 0x80u) {
    --end;
  }
  return body.substr(0u, end);
}

/// JSON-encodes a UTF-8 string literal (including surrounding quotes) for safe JS injection
/// without depending on any third-party JSON library.
[[nodiscard]] inline std::string json_quote_utf8(std::string_view s) {
  static constexpr char kHex[] = "0123456789abcdef";
  std::string out;
  out.reserve(s.size() + 2u);
  out.push_back('"');
  for (const char ch : s) {
    const auto c = static_cast<unsigned char>(ch);
    switch (c) {
      case '"': out += "\\\""; break;
      case '\\': out += "\\\\"; break;
      case '\b': out += "\\b"; break;
      case '\f': out += "\\f"; break;
      case '\n': out += "\\n"; break;
      case '\r': out += "\\r"; break;
      case '\t': out += "\\t"; break;
      default:
        if (c < 0x20u) {
          out += "\\u00";
          out.push_back(kHex[(c >> 4u) & 0x0Fu]);
          out.push_back(kHex[c & 0x0Fu]);
        } else {
          out.push_back(ch);
        }
        break;
    }
  }
  out.push_back('"');
  return out;
}

/// Builds a safe JS snippet dispatching `new MessageEvent('message', { data: <json> })` on `window`.
[[nodiscard]] inline std::string build_post_message_js(std::string_view body) {
  std::string js = "window.dispatchEvent(new MessageEvent('message',{data:";
  js += json_quote_utf8(body);
  js += "}));";
  return js;
}

}  // namespace nv::webview_cxx
