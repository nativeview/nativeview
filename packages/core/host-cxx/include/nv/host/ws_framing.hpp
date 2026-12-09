// NV host runtime: pure RFC-6455 WebSocket URL parser, SHA-1/Base64 accept key computation,
// HTTP/1.1 101 handshake validator, and masked client frame encoder (zero OS socket headers).
#pragma once

#include <array>
#include <charconv>
#include <cstddef>
#include <cstdint>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "ascii.hpp"

namespace nv::host {

struct ParsedWsUrl {
  std::string host;
  std::string target = "/";
  uint16_t port = 80u;
  bool is_ipv6 = false;
};

namespace ws_detail {

inline constexpr uint32_t rotl32(uint32_t x, uint32_t n) noexcept {
  return (x << n) | (x >> (32u - n));
}

/// FIPS 180-4 SHA-1 (used strictly for RFC-6455 `Sec-WebSocket-Accept` handshake verification).
[[nodiscard]] inline std::array<uint8_t, 20> sha1(std::span<const uint8_t> msg) noexcept {
  uint32_t h0 = 0x67452301u;
  uint32_t h1 = 0xEFCDAB89u;
  uint32_t h2 = 0x98BADCFEu;
  uint32_t h3 = 0x10325476u;
  uint32_t h4 = 0xC3D2E1F0u;

  const uint64_t bit_len = static_cast<uint64_t>(msg.size()) * 8u;
  const size_t rem = msg.size() % 64u;
  const size_t pad_len = (rem < 56u) ? (56u - rem) : (120u - rem);
  const size_t total = msg.size() + pad_len + 8u;

  auto byte_at = [&](size_t idx) noexcept -> uint8_t {
    if (idx < msg.size()) return msg[idx];
    if (idx == msg.size()) return 0x80u;
    if (idx >= total - 8u) {
      const unsigned shift = static_cast<unsigned>((total - 1u - idx) * 8u);
      return static_cast<uint8_t>((bit_len >> shift) & 0xFFu);
    }
    return 0u;
  };

  for (size_t off = 0u; off < total; off += 64u) {
    uint32_t w[80]{};
    for (size_t i = 0u; i < 16u; ++i) {
      const size_t b = off + i * 4u;
      w[i] = (static_cast<uint32_t>(byte_at(b)) << 24u) |
             (static_cast<uint32_t>(byte_at(b + 1u)) << 16u) |
             (static_cast<uint32_t>(byte_at(b + 2u)) << 8u) |
             static_cast<uint32_t>(byte_at(b + 3u));
    }
    for (size_t i = 16u; i < 80u; ++i) {
      w[i] = rotl32(w[i - 3u] ^ w[i - 8u] ^ w[i - 14u] ^ w[i - 16u], 1u);
    }
    uint32_t a = h0, b = h1, c = h2, d = h3, e = h4;
    for (size_t i = 0u; i < 80u; ++i) {
      uint32_t f = 0u, k = 0u;
      if (i < 20u) {
        f = (b & c) | ((~b) & d);
        k = 0x5A827999u;
      } else if (i < 40u) {
        f = b ^ c ^ d;
        k = 0x6ED9EBA1u;
      } else if (i < 60u) {
        f = (b & c) | (b & d) | (c & d);
        k = 0x8F1BBCDCu;
      } else {
        f = b ^ c ^ d;
        k = 0xCA62C1D6u;
      }
      const uint32_t tmp = rotl32(a, 5u) + f + e + k + w[i];
      e = d;
      d = c;
      c = rotl32(b, 30u);
      b = a;
      a = tmp;
    }
    h0 += a;
    h1 += b;
    h2 += c;
    h3 += d;
    h4 += e;
  }

  std::array<uint8_t, 20> out{};
  const uint32_t hs[5] = {h0, h1, h2, h3, h4};
  for (size_t i = 0u; i < 5u; ++i) {
    out[i * 4u + 0u] = static_cast<uint8_t>((hs[i] >> 24u) & 0xFFu);
    out[i * 4u + 1u] = static_cast<uint8_t>((hs[i] >> 16u) & 0xFFu);
    out[i * 4u + 2u] = static_cast<uint8_t>((hs[i] >> 8u) & 0xFFu);
    out[i * 4u + 3u] = static_cast<uint8_t>(hs[i] & 0xFFu);
  }
  return out;
}

[[nodiscard]] inline std::string base64_encode(std::span<const uint8_t> data) {
  static constexpr char kTab[] =
      "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  std::string out;
  out.reserve(((data.size() + 2u) / 3u) * 4u);
  for (size_t i = 0u; i < data.size(); i += 3u) {
    const uint32_t a = data[i];
    const uint32_t b = (i + 1u < data.size()) ? data[i + 1u] : 0u;
    const uint32_t c = (i + 2u < data.size()) ? data[i + 2u] : 0u;
    const uint32_t tri = (a << 16u) | (b << 8u) | c;
    out.push_back(kTab[(tri >> 18u) & 0x3Fu]);
    out.push_back(kTab[(tri >> 12u) & 0x3Fu]);
    out.push_back((i + 1u < data.size()) ? kTab[(tri >> 6u) & 0x3Fu] : '=');
    out.push_back((i + 2u < data.size()) ? kTab[tri & 0x3Fu] : '=');
  }
  return out;
}

/// Computes RFC-6455 Section 1.3 `Sec-WebSocket-Accept` response value for `client_key`.
[[nodiscard]] inline std::string compute_ws_accept(std::string_view client_key) {
  static constexpr std::string_view kGuid = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
  std::string combined;
  combined.reserve(client_key.size() + kGuid.size());
  combined.append(client_key);
  combined.append(kGuid);
  const auto digest = sha1(std::span<const uint8_t>(
      reinterpret_cast<const uint8_t*>(combined.data()), combined.size()));
  return base64_encode(digest);
}

inline void append_masked_frame(std::vector<uint8_t>& out, uint8_t opcode,
                                std::span<const uint8_t> payload,
                                std::array<uint8_t, 4> mask) {
  out.push_back(static_cast<uint8_t>(0x80u | (opcode & 0x0Fu)));
  const size_t len = payload.size();
  if (len <= 125u) {
    out.push_back(static_cast<uint8_t>(0x80u | len));
  } else if (len <= 65535u) {
    out.push_back(static_cast<uint8_t>(0x80u | 126u));
    out.push_back(static_cast<uint8_t>((len >> 8u) & 0xFFu));
    out.push_back(static_cast<uint8_t>(len & 0xFFu));
  } else {
    out.push_back(static_cast<uint8_t>(0x80u | 127u));
    const uint64_t len64 = static_cast<uint64_t>(len);
    for (int s = 56; s >= 0; s -= 8) {
      out.push_back(static_cast<uint8_t>((len64 >> static_cast<unsigned>(s)) & 0xFFu));
    }
  }
  out.insert(out.end(), mask.begin(), mask.end());
  const size_t start = out.size();
  out.resize(start + len);
  for (size_t i = 0u; i < len; ++i) {
    out[start + i] = static_cast<uint8_t>(payload[i] ^ mask[i & 3u]);
  }
}

[[nodiscard]] inline bool header_has_token_ci(std::string_view value, std::string_view token) noexcept {
  size_t pos = 0u;
  while (pos < value.size()) {
    const size_t comma = value.find(',', pos);
    const std::string_view part =
        ascii_trim_spaces(comma == std::string_view::npos ? value.substr(pos) : value.substr(pos, comma - pos));
    if (ascii_iequals(part, token)) return true;
    if (comma == std::string_view::npos) break;
    pos = comma + 1u;
  }
  return false;
}

[[nodiscard]] inline bool validate_handshake_response(std::string_view headers,
                                                      std::string_view expected_accept) noexcept {
  const size_t first_eol = headers.find("\r\n");
  if (first_eol == std::string_view::npos) return false;
  const std::string_view status_line = headers.substr(0u, first_eol);
  if (status_line.size() < 12u || !ascii_starts_with_ci(status_line, "HTTP/1.")) return false;
  const size_t sp = status_line.find(' ');
  if (sp == std::string_view::npos || sp + 4u > status_line.size()) return false;
  if (status_line.substr(sp + 1u, 3u) != "101") return false;

  bool has_upgrade = false;
  bool has_conn = false;
  bool has_accept = false;
  size_t pos = first_eol + 2u;
  while (pos < headers.size()) {
    const size_t eol = headers.find("\r\n", pos);
    const std::string_view line =
        eol == std::string_view::npos ? headers.substr(pos) : headers.substr(pos, eol - pos);
    if (line.empty()) break;
    const size_t colon = line.find(':');
    if (colon != std::string_view::npos) {
      const std::string_view name = ascii_trim_spaces(line.substr(0u, colon));
      const std::string_view val = ascii_trim_spaces(line.substr(colon + 1u));
      if (ascii_iequals(name, "upgrade")) {
        has_upgrade = ascii_iequals(val, "websocket");
      } else if (ascii_iequals(name, "connection")) {
        has_conn = header_has_token_ci(val, "upgrade");
      } else if (ascii_iequals(name, "sec-websocket-accept")) {
        has_accept = (val == expected_accept);
      }
    }
    if (eol == std::string_view::npos) break;
    pos = eol + 2u;
  }
  return has_upgrade && has_conn && has_accept;
}

}  // namespace ws_detail

/// Parses a `ws://host[:port][/path[?query]]` URL (including `[::1]:port`).
[[nodiscard]] inline bool parse_ws_url(std::string_view url, ParsedWsUrl& out) {
  if (url.size() <= 5u || ascii_has_control(url)) return false;
  if (!ascii_iequals(url.substr(0u, 5u), "ws://")) return false;
  std::string_view rest = url.substr(5u);
  if (const size_t hash = rest.find('#'); hash != std::string_view::npos) rest = rest.substr(0u, hash);
  const size_t path_pos = rest.find_first_of("/?");
  const std::string_view authority = path_pos == std::string_view::npos ? rest : rest.substr(0u, path_pos);
  if (authority.empty()) return false;

  std::string_view host;
  std::string_view port_str;
  bool ipv6 = false;
  if (authority.front() == '[') {
    const size_t close = authority.find(']');
    if (close == std::string_view::npos || close <= 1u) return false;
    host = authority.substr(1u, close - 1u);
    ipv6 = true;
    if (close + 1u < authority.size()) {
      if (authority[close + 1u] != ':') return false;
      port_str = authority.substr(close + 2u);
      if (port_str.empty()) return false;
    }
  } else {
    const size_t colon = authority.rfind(':');
    if (colon != std::string_view::npos) {
      host = authority.substr(0u, colon);
      port_str = authority.substr(colon + 1u);
      if (port_str.empty()) return false;
    } else {
      host = authority;
    }
  }
  if (host.empty()) return false;

  uint16_t port = 80u;
  if (!port_str.empty()) {
    uint32_t parsed = 0u;
    const auto [end, ec] = std::from_chars(port_str.data(), port_str.data() + port_str.size(), parsed);
    if (ec != std::errc() || end != port_str.data() + port_str.size() || parsed == 0u || parsed > 65535u) {
      return false;
    }
    port = static_cast<uint16_t>(parsed);
  }

  out.host.assign(host);
  out.port = port;
  out.is_ipv6 = ipv6;
  if (path_pos == std::string_view::npos) {
    out.target = "/";
  } else if (rest[path_pos] == '?') {
    out.target = "/";
    out.target.append(rest.substr(path_pos));
  } else {
    out.target.assign(rest.substr(path_pos));
  }
  return true;
}

}  // namespace nv::host
