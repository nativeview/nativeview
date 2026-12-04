/* Header-only C mirror of the `asset://<rel>` policy of `nativeview_resources`
 * (`decode_relative_asset_path`, `DEFAULT_MAX_ASSET_BYTES`) for native image leaves that resolve
 * `asset://` without the Rust runtime (Apple ObjC decoder, `nativeview-assets` Apple core).
 * Parity with the Rust policy is enforced by `packages/modules/assets/tests/fixtures/
 * relative_paths.tsv`, which the Rust, Swift, and Java suites all replay. */
#ifndef NV_ASSET_PATH_H
#define NV_ASSET_PATH_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Mirrors `nativeview_resources::DEFAULT_MAX_ASSET_BYTES` (parity-tested by `nativeview-assets`). */
#define NV_ASSET_DEFAULT_MAX_BYTES 33554432u /* 32 MiB; a plain literal so Swift imports it */

/* One status per `nativeview_resources::AssetError` variant a native resolver can produce. */
typedef enum NvAssetStatus {
  NV_ASSET_OK = 0,
  NV_ASSET_NOT_HANDLED = 1, /* not an `asset://` URI */
  NV_ASSET_INVALID_URI = 2,
  NV_ASSET_INVALID_ENCODING = 3,
  NV_ASSET_PATH_TRAVERSAL = 4,
  NV_ASSET_NOT_FOUND = 5,
  NV_ASSET_NOT_REGULAR_FILE = 6,
  NV_ASSET_TOO_LARGE = 7,
  NV_ASSET_IO = 8,
} NvAssetStatus;

static inline bool nv_asset_is_space(unsigned char c) {
  return c == ' ' || c == '\t' || c == '\n' || c == '\v' || c == '\f' || c == '\r';
}

/* Trims ASCII whitespace and strips a case-insensitive `asset://`; returns the percent-encoded
 * relative payload (length in `*rel_len`) or NULL when `uri` is not an `asset://` URI. */
static inline const char *nv_asset_strip_scheme(const char *uri, size_t len, size_t *rel_len) {
  static const char k_scheme[] = "asset://";
  const size_t n = sizeof(k_scheme) - 1u;
  if (uri == NULL) return NULL;
  while (len && nv_asset_is_space((unsigned char)uri[0])) { ++uri; --len; }
  while (len && nv_asset_is_space((unsigned char)uri[len - 1u])) --len;
  if (len < n) return NULL;
  for (size_t i = 0; i < n; ++i) {
    unsigned char c = (unsigned char)uri[i];
    if (c >= 'A' && c <= 'Z') c = (unsigned char)(c + ('a' - 'A'));
    if (c != (unsigned char)k_scheme[i]) return NULL;
  }
  *rel_len = len - n;
  return uri + n;
}

static inline int nv_asset_hex(unsigned char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

/* Strict UTF-8 (no overlongs, surrogates, or code points above U+10FFFF), like `String::from_utf8`. */
static inline bool nv_asset_utf8_valid(const unsigned char *s, size_t n) {
  size_t i = 0;
  while (i < n) {
    const unsigned char c = s[i];
    size_t extra;
    uint32_t cp;
    if (c < 0x80u) { ++i; continue; }
    if (c >= 0xC2u && c <= 0xDFu) { extra = 1u; cp = c & 0x1Fu; }
    else if (c >= 0xE0u && c <= 0xEFu) { extra = 2u; cp = c & 0x0Fu; }
    else if (c >= 0xF0u && c <= 0xF4u) { extra = 3u; cp = c & 0x07u; }
    else return false;
    if (n - i <= extra) return false;
    for (size_t k = 1; k <= extra; ++k) {
      if ((s[i + k] & 0xC0u) != 0x80u) return false;
      cp = (cp << 6) | (s[i + k] & 0x3Fu);
    }
    if ((extra == 2u && (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu))) ||
        (extra == 3u && (cp < 0x10000u || cp > 0x10FFFFu))) {
      return false;
    }
    i += extra + 1u;
  }
  return true;
}

/* Percent-decodes then validates a relative asset path exactly like
 * `nativeview_resources::decode_relative_asset_path`: malformed escapes and empty paths/segments
 * are INVALID_URI; decoded NUL, a leading `/`, any `\`, `.`/`..` segments, and drive prefixes
 * (`C:`) are PATH_TRAVERSAL; non-UTF-8 results are INVALID_ENCODING. Writes the NUL-terminated
 * result into `out` (`cap >= len + 1` always suffices). */
static inline NvAssetStatus nv_asset_decode_relative(const char *rel, size_t len, char *out, size_t cap) {
  if (rel == NULL || out == NULL || cap == 0u) return NV_ASSET_INVALID_URI;
  size_t o = 0;
  for (size_t i = 0; i < len;) {
    unsigned char byte;
    if (rel[i] == '%') {
      if (len - i < 3u) return NV_ASSET_INVALID_URI;
      const int h = nv_asset_hex((unsigned char)rel[i + 1u]);
      const int l = nv_asset_hex((unsigned char)rel[i + 2u]);
      if (h < 0 || l < 0) return NV_ASSET_INVALID_URI;
      byte = (unsigned char)((h << 4) | l);
      i += 3u;
    } else {
      byte = (unsigned char)rel[i++];
    }
    if (byte == 0u) return NV_ASSET_PATH_TRAVERSAL;
    if (o + 1u >= cap) return NV_ASSET_INVALID_URI;
    out[o++] = (char)byte;
  }
  out[o] = '\0';
  if (!nv_asset_utf8_valid((const unsigned char *)out, o)) return NV_ASSET_INVALID_ENCODING;
  if (o == 0u) return NV_ASSET_INVALID_URI;
  if (out[0] == '/') return NV_ASSET_PATH_TRAVERSAL;
  for (size_t i = 0; i < o; ++i) {
    if (out[i] == '\\') return NV_ASSET_PATH_TRAVERSAL;
  }
  for (size_t start = 0; start <= o;) {
    size_t end = start;
    while (end < o && out[end] != '/') ++end;
    const size_t seg = end - start;
    const char *s = out + start;
    if (seg == 0u) return NV_ASSET_INVALID_URI;
    if ((seg == 1u && s[0] == '.') || (seg == 2u && s[0] == '.' && s[1] == '.') ||
        (seg >= 2u && ((s[0] | 0x20) >= 'a' && (s[0] | 0x20) <= 'z') && s[1] == ':')) {
      return NV_ASSET_PATH_TRAVERSAL;
    }
    start = end + 1u;
  }
  return NV_ASSET_OK;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_ASSET_PATH_H */
