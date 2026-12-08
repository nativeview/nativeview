/* Single-source C11 share-payload validation helpers matching `nativeview_share::contract`.
 * Consumed by Apple (ObjC/Swift), Linux (C/C++), Windows (C/C++), and Flutter Darwin leaves. */
#ifndef NV_SHARE_VALIDATION_H
#define NV_SHARE_VALIDATION_H

#include "nv_share_policy.generated.h"

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

static inline int nv_share_decode_utf8(
    const uint8_t* bytes, size_t len, size_t* idx, uint32_t* out_cp) {
  size_t i = *idx;
  uint8_t b0 = bytes[i];
  if (b0 < 0x80u) {
    *out_cp = (uint32_t)b0;
    *idx = i + 1u;
    return 1;
  }
  if ((b0 & 0xE0u) == 0xC0u) {
    if (i + 1u >= len) return 0;
    uint8_t b1 = bytes[i + 1u];
    if ((b1 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = ((uint32_t)(b0 & 0x1Fu) << 6) | (uint32_t)(b1 & 0x3Fu);
    if (cp < 0x80u) return 0;
    *out_cp = cp;
    *idx = i + 2u;
    return 1;
  }
  if ((b0 & 0xF0u) == 0xE0u) {
    if (i + 2u >= len) return 0;
    uint8_t b1 = bytes[i + 1u];
    uint8_t b2 = bytes[i + 2u];
    if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = ((uint32_t)(b0 & 0x0Fu) << 12) | ((uint32_t)(b1 & 0x3Fu) << 6) |
                  (uint32_t)(b2 & 0x3Fu);
    if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return 0;
    *out_cp = cp;
    *idx = i + 3u;
    return 1;
  }
  if ((b0 & 0xF8u) == 0xF0u) {
    if (i + 3u >= len) return 0;
    uint8_t b1 = bytes[i + 1u];
    uint8_t b2 = bytes[i + 2u];
    uint8_t b3 = bytes[i + 3u];
    if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u || (b3 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = ((uint32_t)(b0 & 0x07u) << 18) | ((uint32_t)(b1 & 0x3Fu) << 12) |
                  ((uint32_t)(b2 & 0x3Fu) << 6) | (uint32_t)(b3 & 0x3Fu);
    if (cp < 0x10000u || cp > 0x10FFFFu) return 0;
    *out_cp = cp;
    *idx = i + 4u;
    return 1;
  }
  return 0;
}

static inline int nv_share_is_unicode_disallowed(uint32_t cp) {
  return ((cp >= 0x0080u && cp <= 0x009Fu) || cp == 0x061Cu ||
          (cp >= 0x200Eu && cp <= 0x200Fu) || (cp >= 0x2028u && cp <= 0x202Eu) ||
          (cp >= 0x2066u && cp <= 0x2069u))
             ? 1
             : 0;
}

static inline int nv_share_is_unicode_whitespace(uint32_t cp) {
  return (cp == 0x0020u || (cp >= 0x0009u && cp <= 0x000Du) || cp == 0x0085u || cp == 0x00A0u ||
          cp == 0x1680u || (cp >= 0x2000u && cp <= 0x200Au) || cp == 0x2028u || cp == 0x2029u ||
          cp == 0x202Fu || cp == 0x205Fu || cp == 0x3000u)
             ? 1
             : 0;
}

static inline int nv_share_has_visible_content(const uint8_t* bytes, size_t len) {
  if (bytes == NULL || len == 0u) return 0;
  size_t i = 0u;
  while (i < len) {
    uint32_t cp = 0u;
    if (!nv_share_decode_utf8(bytes, len, &i, &cp)) return 0;
    if (cp <= 0x001Fu || cp == 0x007Fu || nv_share_is_unicode_disallowed(cp) ||
        nv_share_is_unicode_whitespace(cp)) {
      continue;
    }
    return 1;
  }
  return 0;
}

static inline int nv_share_validate_single_line(
    const uint8_t* bytes, size_t len, size_t max_bytes) {
  if (len == 0u) return 1;
  if (bytes == NULL || len > max_bytes) return 0;
  size_t i = 0u;
  while (i < len) {
    uint32_t cp = 0u;
    if (!nv_share_decode_utf8(bytes, len, &i, &cp)) return 0;
    if (cp < 0x0020u || cp == 0x007Fu || nv_share_is_unicode_disallowed(cp)) return 0;
  }
  return 1;
}

static inline int nv_share_validate_text(const uint8_t* bytes, size_t len, size_t max_bytes) {
  if (len == 0u) return 1;
  if (bytes == NULL || len > max_bytes) return 0;
  size_t i = 0u;
  while (i < len) {
    uint32_t cp = 0u;
    if (!nv_share_decode_utf8(bytes, len, &i, &cp)) return 0;
    if ((cp < 0x0020u && cp != '\n' && cp != '\r' && cp != '\t') || cp == 0x007Fu ||
        nv_share_is_unicode_disallowed(cp)) {
      return 0;
    }
  }
  return 1;
}

static inline int nv_share_ascii_eq_ci(const uint8_t* bytes, const char* lit, size_t n) {
  for (size_t i = 0u; i < n; ++i) {
    uint8_t a = bytes[i];
    uint8_t b = (uint8_t)lit[i];
    if (a >= 'A' && a <= 'Z') a = (uint8_t)(a + ('a' - 'A'));
    if (b >= 'A' && b <= 'Z') b = (uint8_t)(b + ('a' - 'A'));
    if (a != b) return 0;
  }
  return 1;
}

static inline size_t nv_share_utf8_truncate_len(
    const uint8_t* bytes, size_t len, size_t max_bytes) {
  if (bytes == NULL || len == 0u || max_bytes == 0u) return 0u;
  size_t end = len < max_bytes ? len : max_bytes;
  while (end > 0u && end < len && (bytes[end] & 0xC0u) == 0x80u) {
    --end;
  }
  return end;
}

static inline int nv_share_is_url_host_start(uint8_t ch) {
  return (ch != '/' && ch != '?' && ch != '#') ? 1 : 0;
}

static inline int nv_share_validate_url(const uint8_t* bytes, size_t len) {
  if (bytes == NULL || len == 0u || len > (size_t)NV_MAX_SHARE_URL_BYTES) return 0;
  size_t i = 0u;
  while (i < len) {
    uint32_t cp = 0u;
    if (!nv_share_decode_utf8(bytes, len, &i, &cp)) return 0;
    if (cp <= 0x0020u || cp == 0x007Fu || nv_share_is_unicode_disallowed(cp) ||
        nv_share_is_unicode_whitespace(cp)) {
      return 0;
    }
  }
  if (len > 8u && nv_share_ascii_eq_ci(bytes, "https://", 8u)) {
    return nv_share_is_url_host_start(bytes[8]);
  }
  if (len > 7u && nv_share_ascii_eq_ci(bytes, "http://", 7u)) {
    return nv_share_is_url_host_start(bytes[7]);
  }
  if (len > 7u && nv_share_ascii_eq_ci(bytes, "mailto:", 7u)) return 1;
  return 0;
}

static inline int nv_share_validate_file_path(const uint8_t* bytes, size_t len) {
  if (bytes == NULL || len == 0u || len > (size_t)NV_MAX_SHARE_FILE_PATH_BYTES) return 0;
  if (!nv_share_validate_single_line(bytes, len, (size_t)NV_MAX_SHARE_FILE_PATH_BYTES)) return 0;
  return nv_share_has_visible_content(bytes, len);
}

static inline int nv_share_validate_activity_type(const uint8_t* bytes, size_t len) {
  if (len == 0u) return 1;
  return nv_share_validate_single_line(bytes, len, (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES);
}

static inline int nv_share_validate_raw_payload(
    const uint8_t* title, size_t title_len,
    const uint8_t* text, size_t text_len,
    const uint8_t* url, size_t url_len, int has_url_field,
    const uint8_t* subject, size_t subject_len,
    const uint8_t* const* file_ptrs, const size_t* file_lens, size_t file_count) {
  if (title_len > 0u && !nv_share_validate_single_line(title, title_len, (size_t)NV_MAX_SHARE_TITLE_BYTES)) {
    return 0;
  }
  if (subject_len > 0u &&
      !nv_share_validate_single_line(subject, subject_len, (size_t)NV_MAX_SHARE_SUBJECT_BYTES)) {
    return 0;
  }
  int has_text = 0;
  if (text_len > 0u) {
    if (!nv_share_validate_text(text, text_len, (size_t)NV_MAX_SHARE_TEXT_BYTES)) return 0;
    has_text = nv_share_has_visible_content(text, text_len);
  }
  int has_url = 0;
  if (has_url_field || url_len > 0u) {
    if (!nv_share_validate_url(url, url_len)) return 0;
    has_url = 1;
  }
  if (file_count > (size_t)NV_MAX_SHARE_FILE_PATHS) return 0;
  if (file_count > 0u && (file_ptrs == NULL || file_lens == NULL)) return 0;
  for (size_t i = 0u; i < file_count; ++i) {
    if (!nv_share_validate_file_path(file_ptrs[i], file_lens[i])) return 0;
  }
  int has_files = file_count > 0u ? 1 : 0;
  return (has_text || has_url || has_files) ? 1 : 0;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_SHARE_VALIDATION_H */
