// Zero-dependency RFC 4648 base64 codec and shallow RFC 8259 JSON object parser used by
// `NveWidgetsWindows` to encode/decode `Action.Execute` data payloads (`nve.action`,
// `nve.config.save`) without any third-party JSON library (`[INV:zero-runtime-serde-json]`).
#pragma once

#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/host/utf8.h>
#include <nve/host/wire_codec.hpp>

namespace nve::widgets_windows::detail {

/// Encodes `bytes` to standard RFC 4648 base64 (`+`, `/`, `=` padding).
[[nodiscard]] inline std::string base64_encode(std::span<const uint8_t> bytes) {
  static constexpr char kTable[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  std::string out;
  out.reserve(((bytes.size() + 2u) / 3u) * 4u);
  size_t i = 0u;
  while (i + 3u <= bytes.size()) {
    const uint32_t tri = (static_cast<uint32_t>(bytes[i]) << 16u) |
                         (static_cast<uint32_t>(bytes[i + 1u]) << 8u) |
                         static_cast<uint32_t>(bytes[i + 2u]);
    out.push_back(kTable[(tri >> 18u) & 0x3Fu]);
    out.push_back(kTable[(tri >> 12u) & 0x3Fu]);
    out.push_back(kTable[(tri >> 6u) & 0x3Fu]);
    out.push_back(kTable[tri & 0x3Fu]);
    i += 3u;
  }
  const size_t rem = bytes.size() - i;
  if (rem == 1u) {
    const uint32_t tri = static_cast<uint32_t>(bytes[i]) << 16u;
    out.push_back(kTable[(tri >> 18u) & 0x3Fu]);
    out.push_back(kTable[(tri >> 12u) & 0x3Fu]);
    out.push_back('=');
    out.push_back('=');
  } else if (rem == 2u) {
    const uint32_t tri =
        (static_cast<uint32_t>(bytes[i]) << 16u) | (static_cast<uint32_t>(bytes[i + 1u]) << 8u);
    out.push_back(kTable[(tri >> 18u) & 0x3Fu]);
    out.push_back(kTable[(tri >> 12u) & 0x3Fu]);
    out.push_back(kTable[(tri >> 6u) & 0x3Fu]);
    out.push_back('=');
  }
  return out;
}

/// Strictly decodes RFC 4648 base64 (`+`, `/`, `=`), rejecting malformed lengths, bad characters,
/// non-zero trailing pad bits, or payloads exceeding `max_decoded_bytes`.
[[nodiscard]] inline std::optional<std::vector<uint8_t>> base64_decode(
    std::string_view input, size_t max_decoded_bytes = 64u * 1024u) {
  if (input.empty()) return std::vector<uint8_t>{};
  if ((input.size() & 3u) != 0u) return std::nullopt;
  const size_t groups = input.size() / 4u;
  const size_t pad = (input[input.size() - 1u] == '=' ? 1u : 0u) +
                     (input[input.size() - 2u] == '=' ? 1u : 0u);
  const size_t decoded_len = groups * 3u - pad;
  if (decoded_len > max_decoded_bytes) return std::nullopt;

  const auto sextet = [](unsigned char c) noexcept -> int {
    if (c >= 'A' && c <= 'Z') return static_cast<int>(c - 'A');
    if (c >= 'a' && c <= 'z') return static_cast<int>(c - 'a') + 26;
    if (c >= '0' && c <= '9') return static_cast<int>(c - '0') + 52;
    if (c == '+') return 62;
    if (c == '/') return 63;
    return -1;
  };

  std::vector<uint8_t> out;
  out.reserve(decoded_len);
  for (size_t i = 0u; i < input.size(); i += 4u) {
    const bool last = (i + 4u == input.size());
    const int v0 = sextet(static_cast<unsigned char>(input[i]));
    const int v1 = sextet(static_cast<unsigned char>(input[i + 1u]));
    if (v0 < 0 || v1 < 0) return std::nullopt;
    const char c2 = input[i + 2u];
    const char c3 = input[i + 3u];
    if (c2 == '=') {
      if (!last || c3 != '=' || (v1 & 0x0F) != 0) return std::nullopt;
      out.push_back(static_cast<uint8_t>((static_cast<uint32_t>(v0) << 2u) | (static_cast<uint32_t>(v1) >> 4u)));
      break;
    }
    const int v2 = sextet(static_cast<unsigned char>(c2));
    if (v2 < 0) return std::nullopt;
    if (c3 == '=') {
      if (!last || (v2 & 0x03) != 0) return std::nullopt;
      const uint32_t tri = (static_cast<uint32_t>(v0) << 18u) | (static_cast<uint32_t>(v1) << 12u) |
                           (static_cast<uint32_t>(v2) << 6u);
      out.push_back(static_cast<uint8_t>((tri >> 16u) & 0xFFu));
      out.push_back(static_cast<uint8_t>((tri >> 8u) & 0xFFu));
      break;
    }
    const int v3 = sextet(static_cast<unsigned char>(c3));
    if (v3 < 0) return std::nullopt;
    const uint32_t tri = (static_cast<uint32_t>(v0) << 18u) | (static_cast<uint32_t>(v1) << 12u) |
                         (static_cast<uint32_t>(v2) << 6u) | static_cast<uint32_t>(v3);
    out.push_back(static_cast<uint8_t>((tri >> 16u) & 0xFFu));
    out.push_back(static_cast<uint8_t>((tri >> 8u) & 0xFFu));
    out.push_back(static_cast<uint8_t>(tri & 0xFFu));
  }
  return out;
}

/// Formats `v` as a fixed 16-char lowercase hexadecimal string (lossless through IEEE-754 JSON).
[[nodiscard]] inline std::string format_u64_hex(uint64_t v) {
  static constexpr char kHex[] = "0123456789abcdef";
  std::string out(16u, '0');
  for (size_t i = 0u; i < 16u; ++i) {
    out[15u - i] = kHex[static_cast<size_t>((v >> (i * 4u)) & 0xFu)];
  }
  return out;
}

/// Parses a 64-bit unsigned integer from a lowercase/uppercase hex string (optional `0x` prefix).
[[nodiscard]] inline std::optional<uint64_t> parse_u64_hex(std::string_view s) noexcept {
  if (s.starts_with("0x") || s.starts_with("0X")) s.remove_prefix(2u);
  if (s.empty() || s.size() > 16u) return std::nullopt;
  uint64_t acc = 0u;
  for (const char c : s) {
    uint64_t d = 0u;
    if (c >= '0' && c <= '9') d = static_cast<uint64_t>(c - '0');
    else if (c >= 'a' && c <= 'f') d = static_cast<uint64_t>(c - 'a' + 10);
    else if (c >= 'A' && c <= 'F') d = static_cast<uint64_t>(c - 'A' + 10);
    else return std::nullopt;
    acc = (acc << 4u) | d;
  }
  return acc;
}

/// Decoded primitive field value from a flat JSON object.
struct JsonFlatField {
  enum class Kind : uint8_t { String, Bool, Integer, Other };
  std::string key{};
  Kind kind = Kind::Other;
  std::string str_val{};
  bool bool_val = false;
  uint64_t uint_val = 0u;
};

/// Minimal zero-dependency RFC 8259 flat object parser for Windows `OnActionInvoked` data JSON.
/// Extracts top-level string, boolean, and unsigned integer fields while cleanly skipping nested
/// objects/arrays.
class JsonFlatObjectParser {
 public:
  [[nodiscard]] static std::optional<std::vector<JsonFlatField>> parse(std::string_view json) {
    JsonFlatObjectParser p(json);
    std::vector<JsonFlatField> fields;
    if (!p.consume('{')) return std::nullopt;
    if (p.consume('}')) {
      p.skip_ws();
      return p.pos_ == p.src_.size() ? std::optional(std::move(fields)) : std::nullopt;
    }
    for (;;) {
      std::string k;
      if (!p.parse_string(k) || !p.consume(':')) return std::nullopt;
      JsonFlatField field;
      field.key = std::move(k);
      if (!p.parse_top_value(field)) return std::nullopt;
      fields.push_back(std::move(field));
      if (p.consume('}')) break;
      if (!p.consume(',')) return std::nullopt;
    }
    p.skip_ws();
    if (p.pos_ != p.src_.size()) return std::nullopt;
    return fields;
  }

  [[nodiscard]] static const JsonFlatField* find(const std::vector<JsonFlatField>& fields,
                                                 std::string_view key) noexcept {
    for (const JsonFlatField& f : fields) {
      if (f.key == key) return &f;
    }
    return nullptr;
  }

 private:
  explicit JsonFlatObjectParser(std::string_view src) noexcept : src_(src) {}
  static constexpr uint32_t kMaxSkipDepth = 32u;

  void skip_ws() noexcept {
    while (pos_ < src_.size() &&
           (src_[pos_] == ' ' || src_[pos_] == '\t' || src_[pos_] == '\n' || src_[pos_] == '\r')) {
      ++pos_;
    }
  }

  bool consume(char ch) noexcept {
    skip_ws();
    if (pos_ < src_.size() && src_[pos_] == ch) {
      ++pos_;
      return true;
    }
    return false;
  }

  static bool append_utf8(std::string& out, uint32_t cp) {
    if (cp <= 0x7Fu) {
      out.push_back(static_cast<char>(cp));
    } else if (cp <= 0x7FFu) {
      out.push_back(static_cast<char>(0xC0u | (cp >> 6u)));
      out.push_back(static_cast<char>(0x80u | (cp & 0x3Fu)));
    } else if (cp <= 0xFFFFu) {
      out.push_back(static_cast<char>(0xE0u | (cp >> 12u)));
      out.push_back(static_cast<char>(0x80u | ((cp >> 6u) & 0x3Fu)));
      out.push_back(static_cast<char>(0x80u | (cp & 0x3Fu)));
    } else if (cp <= 0x10FFFFu) {
      out.push_back(static_cast<char>(0xF0u | (cp >> 18u)));
      out.push_back(static_cast<char>(0x80u | ((cp >> 12u) & 0x3Fu)));
      out.push_back(static_cast<char>(0x80u | ((cp >> 6u) & 0x3Fu)));
      out.push_back(static_cast<char>(0x80u | (cp & 0x3Fu)));
    } else {
      return false;
    }
    return true;
  }

  bool parse_hex4(uint16_t& out) noexcept {
    if (pos_ + 4u > src_.size()) return false;
    uint16_t v = 0u;
    for (size_t i = 0u; i < 4u; ++i) {
      const char c = src_[pos_++];
      uint16_t d = 0u;
      if (c >= '0' && c <= '9') d = static_cast<uint16_t>(c - '0');
      else if (c >= 'a' && c <= 'f') d = static_cast<uint16_t>(c - 'a' + 10);
      else if (c >= 'A' && c <= 'F') d = static_cast<uint16_t>(c - 'A' + 10);
      else return false;
      v = static_cast<uint16_t>((v << 4u) | d);
    }
    out = v;
    return true;
  }

  bool parse_string(std::string& out) {
    if (!consume('"')) return false;
    out.clear();
    while (pos_ < src_.size()) {
      const auto c = static_cast<unsigned char>(src_[pos_++]);
      if (c == '"') return nve_utf8_valid(reinterpret_cast<const uint8_t*>(out.data()), out.size()) != 0;
      if (c < 0x20u) return false;
      if (c != '\\') {
        out.push_back(static_cast<char>(c));
        continue;
      }
      if (pos_ >= src_.size()) return false;
      const char esc = src_[pos_++];
      switch (esc) {
        case '"': out.push_back('"'); break;
        case '\\': out.push_back('\\'); break;
        case '/': out.push_back('/'); break;
        case 'b': out.push_back('\b'); break;
        case 'f': out.push_back('\f'); break;
        case 'n': out.push_back('\n'); break;
        case 'r': out.push_back('\r'); break;
        case 't': out.push_back('\t'); break;
        case 'u': {
          uint16_t u1 = 0u;
          if (!parse_hex4(u1)) return false;
          uint32_t cp = u1;
          if (u1 >= 0xD800u && u1 <= 0xDBFFu) {
            if (pos_ + 2u > src_.size() || src_[pos_] != '\\' || src_[pos_ + 1u] != 'u') return false;
            pos_ += 2u;
            uint16_t u2 = 0u;
            if (!parse_hex4(u2) || u2 < 0xDC00u || u2 > 0xDFFFu) return false;
            cp = 0x10000u + ((static_cast<uint32_t>(u1 - 0xD800u) << 10u) | static_cast<uint32_t>(u2 - 0xDC00u));
          } else if (u1 >= 0xDC00u && u1 <= 0xDFFFu) {
            return false;
          }
          if (!append_utf8(out, cp)) return false;
          break;
        }
        default: return false;
      }
    }
    return false;
  }

  bool parse_number(bool* is_uint, uint64_t* out_uint) noexcept {
    skip_ws();
    const size_t start = pos_;
    const bool neg = (pos_ < src_.size() && src_[pos_] == '-');
    if (neg) ++pos_;
    if (pos_ >= src_.size() || src_[pos_] < '0' || src_[pos_] > '9') return false;
    if (src_[pos_] == '0') {
      ++pos_;
      if (pos_ < src_.size() && src_[pos_] >= '0' && src_[pos_] <= '9') return false;
    } else {
      while (pos_ < src_.size() && src_[pos_] >= '0' && src_[pos_] <= '9') ++pos_;
    }
    bool has_frac_or_exp = false;
    if (pos_ < src_.size() && src_[pos_] == '.') {
      has_frac_or_exp = true;
      ++pos_;
      if (pos_ >= src_.size() || src_[pos_] < '0' || src_[pos_] > '9') return false;
      while (pos_ < src_.size() && src_[pos_] >= '0' && src_[pos_] <= '9') ++pos_;
    }
    if (pos_ < src_.size() && (src_[pos_] == 'e' || src_[pos_] == 'E')) {
      has_frac_or_exp = true;
      ++pos_;
      if (pos_ < src_.size() && (src_[pos_] == '+' || src_[pos_] == '-')) ++pos_;
      if (pos_ >= src_.size() || src_[pos_] < '0' || src_[pos_] > '9') return false;
      while (pos_ < src_.size() && src_[pos_] >= '0' && src_[pos_] <= '9') ++pos_;
    }
    if (is_uint != nullptr) *is_uint = false;
    if (!neg && !has_frac_or_exp && is_uint != nullptr && out_uint != nullptr) {
      uint64_t acc = 0u;
      bool overflow = false;
      for (size_t i = start; i < pos_; ++i) {
        const uint64_t d = static_cast<uint64_t>(src_[i] - '0');
        if (acc > (UINT64_MAX - d) / 10u) {
          overflow = true;
          break;
        }
        acc = acc * 10u + d;
      }
      if (!overflow) {
        *is_uint = true;
        *out_uint = acc;
      }
    }
    return true;
  }

  bool skip_value() {
    skip_ws();
    if (pos_ >= src_.size() || depth_ >= kMaxSkipDepth) return false;
    const char ch = src_[pos_];
    if (ch == '"') {
      std::string dummy;
      return parse_string(dummy);
    }
    if (ch == '{') {
      ++pos_;
      ++depth_;
      if (consume('}')) {
        --depth_;
        return true;
      }
      for (;;) {
        std::string k;
        if (!parse_string(k) || !consume(':') || !skip_value()) return false;
        if (consume('}')) {
          --depth_;
          return true;
        }
        if (!consume(',')) return false;
      }
    }
    if (ch == '[') {
      ++pos_;
      ++depth_;
      if (consume(']')) {
        --depth_;
        return true;
      }
      for (;;) {
        if (!skip_value()) return false;
        if (consume(']')) {
          --depth_;
          return true;
        }
        if (!consume(',')) return false;
      }
    }
    if (src_.substr(pos_).starts_with("true")) {
      pos_ += 4u;
      return true;
    }
    if (src_.substr(pos_).starts_with("false")) {
      pos_ += 5u;
      return true;
    }
    if (src_.substr(pos_).starts_with("null")) {
      pos_ += 4u;
      return true;
    }
    return parse_number(nullptr, nullptr);
  }

  bool parse_top_value(JsonFlatField& out) {
    skip_ws();
    if (pos_ >= src_.size()) return false;
    const char ch = src_[pos_];
    if (ch == '"') {
      out.kind = JsonFlatField::Kind::String;
      return parse_string(out.str_val);
    }
    if (src_.substr(pos_).starts_with("true")) {
      pos_ += 4u;
      out.kind = JsonFlatField::Kind::Bool;
      out.bool_val = true;
      return true;
    }
    if (src_.substr(pos_).starts_with("false")) {
      pos_ += 5u;
      out.kind = JsonFlatField::Kind::Bool;
      out.bool_val = false;
      return true;
    }
    if ((ch >= '0' && ch <= '9') || ch == '-') {
      bool is_u = false;
      uint64_t val = 0u;
      if (!parse_number(&is_u, &val)) return false;
      if (is_u) {
        out.kind = JsonFlatField::Kind::Integer;
        out.uint_val = val;
      } else {
        out.kind = JsonFlatField::Kind::Other;
      }
      return true;
    }
    out.kind = JsonFlatField::Kind::Other;
    return skip_value();
  }

  std::string_view src_;
  size_t pos_ = 0u;
  uint32_t depth_ = 0u;
};

}  // namespace nve::widgets_windows::detail
