/* Single-source C11 deep-link URL validator (`nativeview_linking::contract`) shared by Apple, Windows,
 * and Linux C/ObjC cores. Zero heap allocations, zero external dependencies. */
#ifndef NV_LINKING_URL_VALIDATE_C_H
#define NV_LINKING_URL_VALIDATE_C_H

#include "nv_deep_link_policy.generated.h"

#include <stddef.h>
#include <stdint.h>

static inline int nv_linking_c_is_trim(uint8_t b) {
  return b == 0x20u || b == 0x09u || b == 0x0Au || b == 0x0Cu || b == 0x0Du;
}

static inline int nv_linking_c_is_alpha(uint8_t b) {
  return (b >= 0x41u && b <= 0x5Au) || (b >= 0x61u && b <= 0x7Au);
}

static inline int nv_linking_c_is_digit(uint8_t b) {
  return b >= 0x30u && b <= 0x39u;
}

/* Strict RFC 3629 UTF-8 check (rejects overlongs, surrogates, > U+10FFFF, truncated sequences). */
static inline int nv_linking_c_is_valid_utf8(const uint8_t* ptr, size_t len) {
  size_t i = 0u;
  while (i < len) {
    uint8_t b0 = ptr[i];
    if (b0 < 0x80u) {
      i += 1u;
    } else if ((b0 & 0xE0u) == 0xC0u) {
      if (i + 1u >= len) return 0;
      uint8_t b1 = ptr[i + 1u];
      if ((b1 & 0xC0u) != 0x80u) return 0;
      uint32_t cp = ((uint32_t)(b0 & 0x1Fu) << 6u) | (uint32_t)(b1 & 0x3Fu);
      if (cp < 0x80u) return 0;
      i += 2u;
    } else if ((b0 & 0xF0u) == 0xE0u) {
      if (i + 2u >= len) return 0;
      uint8_t b1 = ptr[i + 1u];
      uint8_t b2 = ptr[i + 2u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u) return 0;
      uint32_t cp = ((uint32_t)(b0 & 0x0Fu) << 12u) | ((uint32_t)(b1 & 0x3Fu) << 6u) |
                    (uint32_t)(b2 & 0x3Fu);
      if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return 0;
      i += 3u;
    } else if ((b0 & 0xF8u) == 0xF0u) {
      if (i + 3u >= len) return 0;
      uint8_t b1 = ptr[i + 1u];
      uint8_t b2 = ptr[i + 2u];
      uint8_t b3 = ptr[i + 3u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u || (b3 & 0xC0u) != 0x80u) return 0;
      uint32_t cp = ((uint32_t)(b0 & 0x07u) << 18u) | ((uint32_t)(b1 & 0x3Fu) << 12u) |
                    ((uint32_t)(b2 & 0x3Fu) << 6u) | (uint32_t)(b3 & 0x3Fu);
      if (cp < 0x10000u || cp > 0x10FFFFu) return 0;
      i += 4u;
    } else {
      return 0;
    }
  }
  return 1;
}

/* Validates `url[0..url_len]` per `nativeview_linking::contract`. When `max_url_bytes == 0`, uses
 * `NV_MAX_URL_BYTES`. Writes trimmed offset, length, and scheme colon offset when non-NULL. */
static inline uint8_t nv_linking_c_validate_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    size_t* out_start,
    size_t* out_len,
    size_t* out_colon) {
  if (url_len > 0u && url == NULL) return 0u;
  size_t cap = max_url_bytes > 0u ? max_url_bytes : (size_t)NV_MAX_URL_BYTES;
  size_t start = 0u;
  size_t end = url_len;
  while (start < end && nv_linking_c_is_trim(url[start])) start += 1u;
  while (end > start && nv_linking_c_is_trim(url[end - 1u])) end -= 1u;
  size_t len = end - start;
  if (len == 0u || len > cap) return 0u;
  if (!nv_linking_c_is_valid_utf8(url + start, len)) return 0u;

  size_t colon = len;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t b = url[start + i];
    if (b <= 0x20u || b == 0x7Fu) return 0u;
    if (colon == len && b == 0x3Au) colon = i;
  }
  if (colon == 0u || colon + 1u >= len) return 0u;
  if (!nv_linking_c_is_alpha(url[start])) return 0u;
  for (size_t i = 1u; i < colon; ++i) {
    uint8_t b = url[start + i];
    if (!(nv_linking_c_is_alpha(b) || nv_linking_c_is_digit(b) ||
          b == '+' || b == '-' || b == '.')) {
      return 0u;
    }
  }
  if (out_start != NULL) *out_start = start;
  if (out_len != NULL) *out_len = len;
  if (out_colon != NULL) *out_colon = colon;
  return 1u;
}

/* Structured validation codes returned by `nv_linking_c_validate_outgoing_url`. */
enum {
  NV_LINKING_URL_OK = 0,
  NV_LINKING_URL_ERR_EMPTY = 1,
  NV_LINKING_URL_ERR_TOO_LONG = 2,
  NV_LINKING_URL_ERR_CONTROL_OR_WHITESPACE = 3,
  NV_LINKING_URL_ERR_MISSING_SCHEME = 4,
  NV_LINKING_URL_ERR_INVALID_SCHEME = 5,
  NV_LINKING_URL_ERR_MISSING_TARGET = 6,
  NV_LINKING_URL_ERR_MISSING_AUTHORITY = 7,
  NV_LINKING_URL_ERR_BLOCKED_SCHEME = 8,
  NV_LINKING_URL_ERR_BACKSLASH_BEFORE_QUERY = 9,
};

static inline int nv_linking_c_ascii_iequals(const uint8_t* ptr, size_t len, const char* lit) {
  size_t i = 0u;
  for (; lit[i] != '\0'; ++i) {
    if (i >= len) return 0;
    uint8_t a = ptr[i];
    uint8_t b = (uint8_t)lit[i];
    if (a >= 'A' && a <= 'Z') a = (uint8_t)(a + ('a' - 'A'));
    if (b >= 'A' && b <= 'Z') b = (uint8_t)(b + ('a' - 'A'));
    if (a != b) return 0;
  }
  return i == len;
}

static inline int nv_linking_c_is_denied_scheme(const uint8_t* scheme, size_t scheme_len) {
  if (scheme_len < 2u) return 1;
  static const char* const kDeniedSchemes[] = {
      "file",        "javascript",      "vbscript",      "data",        "cmd",
      "shell",       "ms-msdt",         "search",        "search-ms",   "ms-cxh",
      "ms-officecmd","ms-appinstaller", "ms-word",       "ms-excel",    "ms-powerpoint",
      "ms-access",   "ms-visio",        "ms-project",    "mhtml",       "jscript",
      "wsh",         "powershell",
  };
  const size_t count = sizeof(kDeniedSchemes) / sizeof(kDeniedSchemes[0]);
  for (size_t i = 0u; i < count; ++i) {
    if (nv_linking_c_ascii_iequals(scheme, scheme_len, kDeniedSchemes[i])) return 1;
  }
  return 0;
}

static inline int nv_linking_c_is_valid_port(const uint8_t* ptr, size_t len) {
  if (len == 0u || len > 5u) return 0;
  uint32_t value = 0u;
  for (size_t i = 0u; i < len; ++i) {
    if (!nv_linking_c_is_digit(ptr[i])) return 0;
    value = value * 10u + (uint32_t)(ptr[i] - '0');
  }
  return value <= 65535u;
}

static inline int nv_linking_c_is_hex(uint8_t b) {
  return nv_linking_c_is_digit(b) || (b >= 'a' && b <= 'f') || (b >= 'A' && b <= 'F');
}

static inline int nv_linking_c_is_unreserved(uint8_t b) {
  return nv_linking_c_is_alpha(b) || nv_linking_c_is_digit(b) ||
         b == '-' || b == '.' || b == '_' || b == '~';
}

static inline int nv_linking_c_is_sub_delim(uint8_t b) {
  return b == '!' || b == '$' || b == '&' || b == '\'' || b == '(' || b == ')' ||
         b == '*' || b == '+' || b == ',' || b == ';' || b == '=';
}

/* Validates RFC 3986 `IPv4address` (`dec-octet "." dec-octet "." dec-octet "." dec-octet`,
 * rejecting leading zeros like `01` and values > 255). */
static inline int nv_linking_c_is_valid_ipv4(const uint8_t* ptr, size_t len) {
  size_t i = 0u;
  for (int octet = 0; octet < 4; ++octet) {
    if (octet > 0) {
      if (i >= len || ptr[i] != '.') return 0;
      i += 1u;
    }
    if (i >= len || !nv_linking_c_is_digit(ptr[i])) return 0;
    uint8_t first = ptr[i];
    uint32_t val = 0u;
    int digits = 0;
    while (i < len && nv_linking_c_is_digit(ptr[i])) {
      if (digits == 1 && first == '0') return 0;
      val = val * 10u + (uint32_t)(ptr[i] - '0');
      digits += 1;
      if (digits > 3 || val > 255u) return 0;
      i += 1u;
    }
    if (digits == 0) return 0;
  }
  return i == len;
}

/* Validates RFC 3986 §3.2.2 `IPv6address` with zero heap allocations. */
static inline int nv_linking_c_is_valid_ipv6(const uint8_t* ptr, size_t len) {
  if (len < 2u) return 0;
  size_t i = 0u;
  int groups = 0;
  int seen_double_colon = 0;
  if (ptr[0] == ':') {
    if (ptr[1] != ':') return 0;
    seen_double_colon = 1;
    i = 2u;
    if (i == len) return 1;
    if (ptr[i] == ':') return 0;
  }
  while (i < len) {
    if (groups >= 8) return 0;
    size_t group_start = i;
    while (i < len && nv_linking_c_is_hex(ptr[i])) i += 1u;
    size_t hex_len = i - group_start;
    if (i < len && ptr[i] == '.') {
      if (groups == 0 && !seen_double_colon) return 0;
      if (!nv_linking_c_is_valid_ipv4(ptr + group_start, len - group_start)) return 0;
      groups += 2;
      i = len;
      break;
    }
    if (hex_len == 0u || hex_len > 4u) return 0;
    groups += 1;
    if (i == len) break;
    if (ptr[i] != ':') return 0;
    i += 1u;
    if (i == len) return 0;
    if (ptr[i] == ':') {
      if (seen_double_colon) return 0;
      seen_double_colon = 1;
      i += 1u;
      if (i == len) break;
      if (ptr[i] == ':') return 0;
    }
  }
  return seen_double_colon ? (groups < 8) : (groups == 8);
}

/* Validates RFC 3986 `IP-literal` inner body (`IPvFuture` or `IPv6address` + optional RFC 6874
 * `%25<ZoneID>` where `ZoneID = 1*( unreserved / pct-encoded )`). */
static inline int nv_linking_c_is_valid_ip_literal(const uint8_t* ptr, size_t len) {
  if (len == 0u) return 0;
  if (ptr[0] == 'v' || ptr[0] == 'V') {
    size_t i = 1u;
    while (i < len && nv_linking_c_is_hex(ptr[i])) i += 1u;
    if (i == 1u || i >= len || ptr[i] != '.') return 0;
    i += 1u;
    if (i >= len) return 0;
    for (; i < len; ++i) {
      uint8_t c = ptr[i];
      if (!(nv_linking_c_is_unreserved(c) || nv_linking_c_is_sub_delim(c) || c == ':')) {
        return 0;
      }
    }
    return 1;
  }
  size_t addr_len = len;
  for (size_t i = 0u; i < len; ++i) {
    if (ptr[i] == '%') {
      if (i + 3u >= len || ptr[i + 1u] != '2' || ptr[i + 2u] != '5') return 0;
      size_t z = i + 3u;
      while (z < len) {
        if (ptr[z] == '%') {
          if (z + 2u >= len || !nv_linking_c_is_hex(ptr[z + 1u]) ||
              !nv_linking_c_is_hex(ptr[z + 2u])) {
            return 0;
          }
          z += 3u;
        } else if (nv_linking_c_is_unreserved(ptr[z])) {
          z += 1u;
        } else {
          return 0;
        }
      }
      addr_len = i;
      break;
    }
  }
  return nv_linking_c_is_valid_ipv6(ptr, addr_len);
}

/* Validates RFC 3986 `http`/`https` authority (`//` + optional `userinfo@` + non-empty host +
 * optional `:port` where port <= 65535, and valid IPv6/IPvFuture `[...]` bracket host). */
static inline int nv_linking_c_has_valid_http_authority(const uint8_t* rest, size_t rest_len) {
  if (rest_len <= 2u || rest[0] != '/' || rest[1] != '/') return 0;
  size_t auth_start = 2u;
  size_t auth_end = auth_start;
  while (auth_end < rest_len) {
    uint8_t c = rest[auth_end];
    if (c == '/' || c == '?' || c == '#' || c == '\\') break;
    auth_end += 1u;
  }
  if (auth_end == auth_start) return 0;
  size_t host_start = auth_start;
  for (size_t i = auth_start; i < auth_end; ++i) {
    if (rest[i] == '@') host_start = i + 1u;
  }
  if (host_start >= auth_end) return 0;
  if (rest[host_start] == '[') {
    size_t close = auth_end;
    for (size_t i = host_start + 1u; i < auth_end; ++i) {
      if (rest[i] == ']') {
        close = i;
        break;
      }
      if (rest[i] == '[') return 0;
    }
    if (close == auth_end || close <= host_start + 1u) return 0;
    if (!nv_linking_c_is_valid_ip_literal(rest + host_start + 1u, close - (host_start + 1u))) {
      return 0;
    }
    if (close + 1u < auth_end) {
      if (rest[close + 1u] != ':') return 0;
      return nv_linking_c_is_valid_port(rest + close + 2u, auth_end - (close + 2u));
    }
    return 1;
  }
  size_t port_colon = auth_end;
  for (size_t i = host_start; i < auth_end; ++i) {
    uint8_t c = rest[i];
    if (c == '[' || c == ']') return 0;
    if (port_colon == auth_end && c == ':') port_colon = i;
  }
  if (port_colon == host_start) return 0;
  if (port_colon < auth_end) {
    return nv_linking_c_is_valid_port(rest + port_colon + 1u, auth_end - (port_colon + 1u));
  }
  return 1;
}

/* Validates an outgoing URL per `nativeview_linking::contract`, returning `NV_LINKING_URL_OK`
 * or a specific `NV_LINKING_URL_ERR_*` code. When `deny_blocked_schemes != 0`, rejects dangerous
 * schemes, single-letter drive prefixes, and backslashes before `?` or `#`. Also requires an
 * authority host for `http`/`https`. */
static inline uint8_t nv_linking_c_validate_outgoing_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    uint8_t deny_blocked_schemes,
    size_t* out_start,
    size_t* out_len,
    size_t* out_colon) {
  if (url_len > 0u && url == NULL) return NV_LINKING_URL_ERR_EMPTY;
  size_t cap = max_url_bytes > 0u ? max_url_bytes : (size_t)NV_MAX_URL_BYTES;
  size_t start = 0u;
  size_t end = url_len;
  while (start < end && nv_linking_c_is_trim(url[start])) start += 1u;
  while (end > start && nv_linking_c_is_trim(url[end - 1u])) end -= 1u;
  size_t len = end - start;
  if (len == 0u) return NV_LINKING_URL_ERR_EMPTY;
  if (len > cap) return NV_LINKING_URL_ERR_TOO_LONG;
  if (!nv_linking_c_is_valid_utf8(url + start, len)) return NV_LINKING_URL_ERR_CONTROL_OR_WHITESPACE;

  size_t colon = len;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t b = url[start + i];
    if (b <= 0x20u || b == 0x7Fu) return NV_LINKING_URL_ERR_CONTROL_OR_WHITESPACE;
    if (colon == len && b == 0x3Au) colon = i;
  }
  if (colon == len) return NV_LINKING_URL_ERR_MISSING_SCHEME;
  if (colon == 0u || !nv_linking_c_is_alpha(url[start])) return NV_LINKING_URL_ERR_INVALID_SCHEME;
  for (size_t i = 1u; i < colon; ++i) {
    uint8_t b = url[start + i];
    if (!(nv_linking_c_is_alpha(b) || nv_linking_c_is_digit(b) ||
          b == '+' || b == '-' || b == '.')) {
      return NV_LINKING_URL_ERR_INVALID_SCHEME;
    }
  }
  if (colon + 1u >= len) return NV_LINKING_URL_ERR_MISSING_TARGET;

  const uint8_t* trimmed = url + start;
  const uint8_t* rest = trimmed + colon + 1u;
  const size_t rest_len = len - colon - 1u;

  if (out_start != NULL) *out_start = start;
  if (out_len != NULL) *out_len = len;
  if (out_colon != NULL) *out_colon = colon;

  if (nv_linking_c_ascii_iequals(trimmed, colon, "http") ||
      nv_linking_c_ascii_iequals(trimmed, colon, "https")) {
    if (!nv_linking_c_has_valid_http_authority(rest, rest_len)) {
      return NV_LINKING_URL_ERR_MISSING_AUTHORITY;
    }
  }

  if (deny_blocked_schemes != 0u) {
    if (nv_linking_c_is_denied_scheme(trimmed, colon)) {
      return NV_LINKING_URL_ERR_BLOCKED_SCHEME;
    }
    for (size_t i = 0u; i < rest_len; ++i) {
      if (rest[i] == '?' || rest[i] == '#') break;
      if (rest[i] == '\\') return NV_LINKING_URL_ERR_BACKSLASH_BEFORE_QUERY;
    }
  }

  return NV_LINKING_URL_OK;
}

#endif /* NV_LINKING_URL_VALIDATE_C_H */
