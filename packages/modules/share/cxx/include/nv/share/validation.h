/* Single-source C11 share-payload validation helpers matching `nativeview_share::contract`.
 * Consumed by Apple (ObjC/Swift), Linux (C/C++), Windows (C/C++), and Flutter Darwin leaves. */
#ifndef NV_SHARE_VALIDATION_H
#define NV_SHARE_VALIDATION_H

#include "nv_share_policy.generated.h"
#include <stddef.h>
#include <stdint.h>

#if defined(__has_include) && __has_include(<nv/generated/nv_wire_c11.generated.h>)
#include <nv/generated/nv_wire_c11.generated.h>
#elif defined(__OBJC__)
@import CNvAbi;
#else
#include <nv/generated/nv_wire_c11.generated.h>
#endif

#ifdef __cplusplus
extern "C" {
#endif

static inline int nv_share_ascii_eq_ci(const uint8_t* bytes, const char* lit, size_t n) {
  for (size_t i = 0u; i < n; ++i) {
    uint8_t a = bytes[i], b = (uint8_t)lit[i];
    if (a >= 'A' && a <= 'Z') a = (uint8_t)(a + 32u);
    if (b >= 'A' && b <= 'Z') b = (uint8_t)(b + 32u);
    if (a != b) return 0;
  }
  return 1;
}

static inline size_t nv_share_utf8_truncate_len(const uint8_t* bytes, size_t len, size_t max_bytes) {
  if (!bytes || !len || !max_bytes) return 0u;
  size_t end = len < max_bytes ? len : max_bytes;
  while (end > 0u && end < len && (bytes[end] & 0xC0u) == 0x80u) --end;
  return end;
}

static inline int nv_share_has_visible_content(const uint8_t* bytes, size_t len) {
  if (!bytes || !len) return 0;
  for (size_t i = 0u; i < len;) {
    uint32_t cp = 0u;
    if (!nv_c11_utf8_decode_next(bytes, len, &i, &cp)) return 0;
    if (cp > 0x1Fu && cp != 0x7Fu && !nv_c11_is_unicode_disallowed_control_or_bidi(cp) &&
        !nv_c11_is_unicode_whitespace(cp)) return 1;
  }
  return 0;
}

static inline int nv_share_validate_chars(const uint8_t* bytes, size_t len, size_t max_bytes, int multiline) {
  if (!len) return 1;
  if (!bytes || len > max_bytes) return 0;
  for (size_t i = 0u; i < len;) {
    uint32_t cp = 0u;
    if (!nv_c11_utf8_decode_next(bytes, len, &i, &cp)) return 0;
    int ctrl = cp < 0x20u && (!multiline || (cp != '\n' && cp != '\r' && cp != '\t'));
    if (ctrl || cp == 0x7Fu || nv_c11_is_unicode_disallowed_control_or_bidi(cp)) return 0;
  }
  return 1;
}

static inline int nv_share_validate_url(const uint8_t* bytes, size_t len) {
  if (!bytes || !len || len > (size_t)NV_MAX_SHARE_URL_BYTES) return 0;
  for (size_t i = 0u; i < len;) {
    uint32_t cp = 0u;
    if (!nv_c11_utf8_decode_next(bytes, len, &i, &cp)) return 0;
    if (cp <= 0x20u || cp == 0x7Fu || nv_c11_is_unicode_disallowed_control_or_bidi(cp) ||
        nv_c11_is_unicode_whitespace(cp)) return 0;
  }
  if (len > 8u && nv_share_ascii_eq_ci(bytes, "https://", 8u)) return bytes[8] != '/' && bytes[8] != '?' && bytes[8] != '#';
  if (len > 7u && nv_share_ascii_eq_ci(bytes, "http://", 7u)) return bytes[7] != '/' && bytes[7] != '?' && bytes[7] != '#';
  return len > 7u && nv_share_ascii_eq_ci(bytes, "mailto:", 7u);
}

static inline int nv_share_validate_file_path(const uint8_t* bytes, size_t len) {
  return bytes && len && nv_share_validate_chars(bytes, len, (size_t)NV_MAX_SHARE_FILE_PATH_BYTES, 0) &&
         nv_share_has_visible_content(bytes, len);
}

static inline int nv_share_validate_activity_type(const uint8_t* bytes, size_t len) {
  return nv_share_validate_chars(bytes, len, (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES, 0);
}

static inline int nv_share_validate_raw_payload(
    const uint8_t* title, size_t title_len, const uint8_t* text, size_t text_len,
    const uint8_t* url, size_t url_len, int has_url_field, const uint8_t* subject, size_t subject_len,
    const uint8_t* const* file_ptrs, const size_t* file_lens, size_t file_count) {
  if (title_len && !nv_share_validate_chars(title, title_len, (size_t)NV_MAX_SHARE_TITLE_BYTES, 0)) return 0;
  if (subject_len && !nv_share_validate_chars(subject, subject_len, (size_t)NV_MAX_SHARE_SUBJECT_BYTES, 0)) return 0;
  int has_text = 0, has_url = 0;
  if (text_len) {
    if (!nv_share_validate_chars(text, text_len, (size_t)NV_MAX_SHARE_TEXT_BYTES, 1)) return 0;
    has_text = nv_share_has_visible_content(text, text_len);
  }
  if (has_url_field || url_len) {
    if (!nv_share_validate_url(url, url_len)) return 0;
    has_url = 1;
  }
  if (file_count > (size_t)NV_MAX_SHARE_FILE_PATHS || (file_count && (!file_ptrs || !file_lens))) return 0;
  for (size_t i = 0u; i < file_count; ++i) {
    if (!nv_share_validate_file_path(file_ptrs[i], file_lens[i])) return 0;
  }
  return (has_text || has_url || file_count > 0u) ? 1 : 0;
}

#ifdef __cplusplus
}
#endif
#endif /* NV_SHARE_VALIDATION_H */
