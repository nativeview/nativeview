#ifndef NV_WEB_AUTH_VALIDATION_H
#define NV_WEB_AUTH_VALIDATION_H

#if defined(__has_include) && \
    __has_include(<nv/web_auth/nv_web_auth_policy.generated.h>)
#include <nv/web_auth/nv_web_auth_policy.generated.h>
#else
#include "nv_web_auth_policy.generated.h"
#endif

#include <stddef.h>
#include <stdint.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Strict RFC 3629 UTF-8 decoder: rejects overlongs, UTF-16 surrogates, and > U+10FFFF. */
static inline int nv_web_auth_decode_utf8_next(
    const uint8_t* ptr,
    size_t len,
    size_t* io_pos,
    uint32_t* out_cp) {
  size_t i = *io_pos;
  if (i >= len) return 0;
  uint8_t b0 = ptr[i];
  if (b0 < 0x80u) {
    *out_cp = (uint32_t)b0;
    *io_pos = i + 1u;
    return 1;
  }
  if ((b0 & 0xE0u) == 0xC0u) {
    if (i + 1u >= len) return 0;
    uint8_t b1 = ptr[i + 1u];
    if ((b1 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = (((uint32_t)(b0 & 0x1Fu)) << 6) | (uint32_t)(b1 & 0x3Fu);
    if (cp < 0x80u) return 0;
    *out_cp = cp;
    *io_pos = i + 2u;
    return 1;
  }
  if ((b0 & 0xF0u) == 0xE0u) {
    if (i + 2u >= len) return 0;
    uint8_t b1 = ptr[i + 1u];
    uint8_t b2 = ptr[i + 2u];
    if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = (((uint32_t)(b0 & 0x0Fu)) << 12) | (((uint32_t)(b1 & 0x3Fu)) << 6) |
                  (uint32_t)(b2 & 0x3Fu);
    if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return 0;
    *out_cp = cp;
    *io_pos = i + 3u;
    return 1;
  }
  if ((b0 & 0xF8u) == 0xF0u) {
    if (i + 3u >= len) return 0;
    uint8_t b1 = ptr[i + 1u];
    uint8_t b2 = ptr[i + 2u];
    uint8_t b3 = ptr[i + 3u];
    if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u || (b3 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = (((uint32_t)(b0 & 0x07u)) << 18) | (((uint32_t)(b1 & 0x3Fu)) << 12) |
                  (((uint32_t)(b2 & 0x3Fu)) << 6) | (uint32_t)(b3 & 0x3Fu);
    if (cp < 0x10000u || cp > 0x10FFFFu) return 0;
    *out_cp = cp;
    *io_pos = i + 4u;
    return 1;
  }
  return 0;
}

static inline uint8_t nv_web_auth_ascii_lower(uint8_t b) {
  return (b >= (uint8_t)'A' && b <= (uint8_t)'Z') ? (uint8_t)(b + 32u) : b;
}

static inline int nv_web_auth_eq_ascii_ci(const uint8_t* ptr, size_t len, const char* lit) {
  size_t lit_len = strlen(lit);
  if (len != lit_len) return 0;
  for (size_t i = 0u; i < len; ++i) {
    if (nv_web_auth_ascii_lower(ptr[i]) != nv_web_auth_ascii_lower((uint8_t)lit[i])) {
      return 0;
    }
  }
  return 1;
}

static inline int nv_web_auth_is_unicode_disallowed(uint32_t cp) {
  if (cp <= 0x0020u || (cp >= 0x007Fu && cp <= 0x009Fu)) return 1;
  if (cp == (uint32_t)'"' || cp == (uint32_t)'<' || cp == (uint32_t)'>' ||
      cp == (uint32_t)'\\' || cp == (uint32_t)'`' || cp == (uint32_t)'{' ||
      cp == (uint32_t)'}' || cp == (uint32_t)'|' || cp == (uint32_t)'^') {
    return 1;
  }
  if (cp == 0x0085u || cp == 0x00A0u || cp == 0x061Cu || cp == 0x1680u) return 1;
  if (cp >= 0x2000u && cp <= 0x200Fu) return 1;
  if (cp >= 0x2028u && cp <= 0x202Fu) return 1;
  if (cp == 0x205Fu || (cp >= 0x2066u && cp <= 0x2069u) || cp == 0x3000u) return 1;
  return 0;
}

static inline int nv_web_auth_has_valid_url_chars(const uint8_t* ptr, size_t len) {
  size_t pos = 0u;
  while (pos < len) {
    uint32_t cp = 0u;
    if (!nv_web_auth_decode_utf8_next(ptr, len, &pos, &cp)) return 0;
    if (nv_web_auth_is_unicode_disallowed(cp)) return 0;
  }
  return 1;
}

static inline int nv_web_auth_is_valid_port(const uint8_t* ptr, size_t len) {
  if (len == 0u || len > 5u) return 0;
  uint32_t val = 0u;
  for (size_t i = 0u; i < len; ++i) {
    if (ptr[i] < (uint8_t)'0' || ptr[i] > (uint8_t)'9') return 0;
    val = val * 10u + (uint32_t)(ptr[i] - (uint8_t)'0');
  }
  return val <= 65535u ? 1 : 0;
}

static inline int nv_web_auth_validate_auth_url(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u || len > (size_t)NV_MAX_WEB_AUTH_URL_BYTES) return 0;
  if (!nv_web_auth_has_valid_url_chars(ptr, len)) return 0;

  /* Locate "://" */
  size_t sep = 0u;
  int found = 0;
  for (size_t i = 0u; i + 2u < len; ++i) {
    if (ptr[i] == (uint8_t)':' && ptr[i + 1u] == (uint8_t)'/' && ptr[i + 2u] == (uint8_t)'/') {
      sep = i;
      found = 1;
      break;
    }
  }
  if (!found || sep == 0u) return 0;

  int is_https = nv_web_auth_eq_ascii_ci(ptr, sep, "https");
  int is_http = nv_web_auth_eq_ascii_ci(ptr, sep, "http");
  if (!is_https && !is_http) return 0;

  const uint8_t* rest = ptr + sep + 3u;
  size_t rest_len = len - (sep + 3u);
  size_t auth_len = rest_len;
  for (size_t i = 0u; i < rest_len; ++i) {
    if (rest[i] == (uint8_t)'/' || rest[i] == (uint8_t)'?' || rest[i] == (uint8_t)'#') {
      auth_len = i;
      break;
    }
  }
  if (auth_len == 0u) return 0;
  for (size_t i = 0u; i < auth_len; ++i) {
    if (rest[i] == (uint8_t)'@') return 0;
  }

  const uint8_t* host = rest;
  size_t host_len = auth_len;
  if (rest[0] == (uint8_t)'[') {
    size_t close = 0u;
    int has_close = 0;
    for (size_t i = 1u; i < auth_len; ++i) {
      if (rest[i] == (uint8_t)']') {
        close = i;
        has_close = 1;
        break;
      }
    }
    if (!has_close) return 0;
    host_len = close + 1u;
    if (host_len < auth_len) {
      if (rest[host_len] != (uint8_t)':') return 0;
      if (!nv_web_auth_is_valid_port(rest + host_len + 1u, auth_len - host_len - 1u)) return 0;
    }
  } else {
    for (size_t i = 0u; i < auth_len; ++i) {
      if (rest[i] == (uint8_t)':') {
        host_len = i;
        if (!nv_web_auth_is_valid_port(rest + i + 1u, auth_len - i - 1u)) return 0;
        break;
      }
    }
  }
  if (host_len == 0u) return 0;

  if (is_https) {
    int all_dots = 1;
    for (size_t i = 0u; i < host_len; ++i) {
      if (host[i] != (uint8_t)'.') {
        all_dots = 0;
        break;
      }
    }
    return all_dots ? 0 : 1;
  }

  /* http:// strictly limited to RFC 8252 loopback hosts. */
  if ((host_len == 9u && memcmp(host, "127.0.0.1", 9u) == 0) ||
      (host_len == 5u && memcmp(host, "[::1]", 5u) == 0) ||
      nv_web_auth_eq_ascii_ci(host, host_len, "localhost")) {
    return 1;
  }
  return 0;
}

static inline int nv_web_auth_validate_callback_scheme(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u || len > (size_t)NV_MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES) return 0;
  uint8_t c0 = ptr[0];
  if (!((c0 >= (uint8_t)'A' && c0 <= (uint8_t)'Z') ||
        (c0 >= (uint8_t)'a' && c0 <= (uint8_t)'z'))) {
    return 0;
  }
  for (size_t i = 1u; i < len; ++i) {
    uint8_t c = ptr[i];
    int ok = (c >= (uint8_t)'A' && c <= (uint8_t)'Z') ||
             (c >= (uint8_t)'a' && c <= (uint8_t)'z') ||
             (c >= (uint8_t)'0' && c <= (uint8_t)'9') ||
             c == (uint8_t)'+' || c == (uint8_t)'-' || c == (uint8_t)'.';
    if (!ok) return 0;
  }
  if (nv_web_auth_eq_ascii_ci(ptr, len, "javascript") ||
      nv_web_auth_eq_ascii_ci(ptr, len, "data") ||
      nv_web_auth_eq_ascii_ci(ptr, len, "file") ||
      nv_web_auth_eq_ascii_ci(ptr, len, "about") ||
      nv_web_auth_eq_ascii_ci(ptr, len, "vbscript") ||
      nv_web_auth_eq_ascii_ci(ptr, len, "blob") ||
      nv_web_auth_eq_ascii_ci(ptr, len, "filesystem")) {
    return 0;
  }
  return 1;
}

#ifndef NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES
#define NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES 16384u
#endif

static inline int nv_web_auth_validate_callback_url(
    const uint8_t* ptr,
    size_t len,
    const uint8_t* expected_scheme,
    size_t expected_scheme_len) {
  if (!nv_web_auth_validate_callback_scheme(expected_scheme, expected_scheme_len)) return 0;
  if (ptr == NULL || len == 0u || len > (size_t)NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES) return 0;
  if (!nv_web_auth_has_valid_url_chars(ptr, len)) return 0;
  size_t colon = 0u;
  int found = 0;
  for (size_t i = 0u; i < len; ++i) {
    if (ptr[i] == (uint8_t)':') {
      colon = i;
      found = 1;
      break;
    }
  }
  if (!found || colon != expected_scheme_len) return 0;
  for (size_t i = 0u; i < colon; ++i) {
    if (nv_web_auth_ascii_lower(ptr[i]) != nv_web_auth_ascii_lower(expected_scheme[i])) {
      return 0;
    }
  }
  return 1;
}

static inline int nv_web_auth_validate_request(
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len) {
  return nv_web_auth_validate_auth_url(url, url_len) &&
         nv_web_auth_validate_callback_scheme(callback_scheme, callback_scheme_len);
}

#ifdef __cplusplus
}
#endif

#endif /* NV_WEB_AUTH_VALIDATION_H */
