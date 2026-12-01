/* Portable C11 filter-extension & path helpers shared by Apple, Win32, Linux, GTK, and Qt
 * filesystem implementations. Header-only so SwiftPM, CMake, Cargo, and iOS Simulator SDK
 * compile it with zero extra build flags. */
#ifndef NVE_FILESYSTEM_HELPERS_C_H
#define NVE_FILESYSTEM_HELPERS_C_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* StandardPathKind discriminants matching `spec/filesystem.nve.rs`. */
#define NVE_FS_STD_DATA 1u
#define NVE_FS_STD_CACHE 2u
#define NVE_FS_STD_CONFIG 3u
#define NVE_FS_STD_TEMP 4u
#define NVE_FS_STD_DOCUMENTS 5u
#define NVE_FS_STD_DOWNLOADS 6u

/* Returns 1 if `raw[0..raw_len]` (after trimming ASCII spaces/tabs) is `*` or `*.*`. */
static inline uint8_t nve_fs_c_is_wildcard_ext(const char* raw, size_t raw_len) {
  if (raw == NULL || raw_len == 0u) return 0u;
  size_t s = 0u;
  size_t e = raw_len;
  while (s < e && (raw[s] == ' ' || raw[s] == '\t')) ++s;
  while (e > s && (raw[e - 1u] == ' ' || raw[e - 1u] == '\t')) --e;
  size_t n = e - s;
  if (n == 1u && raw[s] == '*') return 1u;
  if (n == 3u && raw[s] == '*' && raw[s + 1u] == '.' && raw[s + 2u] == '*') return 1u;
  return 0u;
}

/* Normalizes a user-supplied file extension (`".png"`, `"*.png"`, `"png"`) to `"png"`.
 * Rejects empty results, control characters (`<= 0x20`, `0x7F`), path separators, and globs.
 * Returns 1 on valid extension (writing slice range to `*out_start`/`*out_len` if non-NULL),
 * or 0 on invalid. */
static inline uint8_t nve_fs_c_sanitize_extension(
    const char* raw,
    size_t raw_len,
    size_t* out_start,
    size_t* out_len) {
  if (raw == NULL || raw_len == 0u) return 0u;
  size_t s = 0u;
  size_t e = raw_len;
  while (s < e && (raw[s] == ' ' || raw[s] == '\t')) ++s;
  while (e > s && (raw[e - 1u] == ' ' || raw[e - 1u] == '\t')) --e;
  if (e - s >= 2u && raw[s] == '*' && raw[s + 1u] == '.') s += 2u;
  while (s < e && raw[s] == '.') ++s;
  if (s >= e) return 0u;
  for (size_t i = s; i < e; ++i) {
    unsigned char u = (unsigned char)raw[i];
    if (u <= 0x20u || u == 0x7Fu || raw[i] == '/' || raw[i] == '\\' || raw[i] == ';' ||
        raw[i] == ':' || raw[i] == '*' || raw[i] == '?') {
      return 0u;
    }
  }
  if (out_start != NULL) *out_start = s;
  if (out_len != NULL) *out_len = e - s;
  return 1u;
}

/* Returns `len` with trailing `'/'` characters stripped while preserving root `"/"`. */
static inline size_t nve_fs_c_strip_trailing_slash_len(const char* path, size_t len) {
  if (path == NULL) return 0u;
  while (len > 1u && path[len - 1u] == '/') --len;
  return len;
}

#ifdef __cplusplus
}
#endif

#endif /* NVE_FILESYSTEM_HELPERS_C_H */
