/* Single-source C11 deep-link URL validator (`nve_linking::contract`) shared by Apple, Windows,
 * and Linux C/ObjC cores. Zero heap allocations, zero external dependencies. */
#ifndef NVE_LINKING_URL_VALIDATE_C_H
#define NVE_LINKING_URL_VALIDATE_C_H

#include "nve_deep_link_policy.generated.h"

#include <stddef.h>
#include <stdint.h>

static inline int nve_linking_c_is_trim(uint8_t b) {
  return b == 0x20u || b == 0x09u || b == 0x0Au || b == 0x0Cu || b == 0x0Du;
}

static inline int nve_linking_c_is_alpha(uint8_t b) {
  return (b >= 0x41u && b <= 0x5Au) || (b >= 0x61u && b <= 0x7Au);
}

static inline int nve_linking_c_is_digit(uint8_t b) {
  return b >= 0x30u && b <= 0x39u;
}

/* Strict RFC 3629 UTF-8 check (rejects overlongs, surrogates, > U+10FFFF, truncated sequences). */
static inline int nve_linking_c_is_valid_utf8(const uint8_t* ptr, size_t len) {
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

/* Validates `url[0..url_len]` per `nve_linking::contract`. When `max_url_bytes == 0`, uses
 * `NVE_MAX_URL_BYTES`. Writes trimmed offset, length, and scheme colon offset when non-NULL. */
static inline uint8_t nve_linking_c_validate_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    size_t* out_start,
    size_t* out_len,
    size_t* out_colon) {
  if (url_len > 0u && url == NULL) return 0u;
  size_t cap = max_url_bytes > 0u ? max_url_bytes : (size_t)NVE_MAX_URL_BYTES;
  size_t start = 0u;
  size_t end = url_len;
  while (start < end && nve_linking_c_is_trim(url[start])) start += 1u;
  while (end > start && nve_linking_c_is_trim(url[end - 1u])) end -= 1u;
  size_t len = end - start;
  if (len == 0u || len > cap) return 0u;
  if (!nve_linking_c_is_valid_utf8(url + start, len)) return 0u;

  size_t colon = len;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t b = url[start + i];
    if (b <= 0x20u || b == 0x7Fu) return 0u;
    if (colon == len && b == 0x3Au) colon = i;
  }
  if (colon == 0u || colon + 1u >= len) return 0u;
  if (!nve_linking_c_is_alpha(url[start])) return 0u;
  for (size_t i = 1u; i < colon; ++i) {
    uint8_t b = url[start + i];
    if (!(nve_linking_c_is_alpha(b) || nve_linking_c_is_digit(b) ||
          b == '+' || b == '-' || b == '.')) {
      return 0u;
    }
  }
  if (out_start != NULL) *out_start = start;
  if (out_len != NULL) *out_len = len;
  if (out_colon != NULL) *out_colon = colon;
  return 1u;
}

#endif /* NVE_LINKING_URL_VALIDATE_C_H */
