/* Header-only C99/C11 zero-copy reader for binary `assets.nvmanifest` (`NVAM0001`).
 *
 * Shared across Apple (macOS/iOS ObjC), C++ desktop shells, and parity tests.
 * Uses Cyan4973 XXH64 (`nativeview_hash::xxh64`, seed 0) — zero FNV-1a, zero heap allocations.
 *
 * Layout (all little-endian, 8-byte aligned):
 *   Header (32 bytes):
 *     0..8   magic              = "NVAM0001"
 *     8..12  entry_count        (u32)
 *     12..16 base_url_len       (u32)
 *     16..20 entries_offset     (u32, align_up_8(32 + base_url_len))
 *     20..24 string_pool_offset (u32, entries_offset + entry_count * 64)
 *     24..28 string_pool_len    (u32)
 *     28..32 reserved           (u32, must be 0)
 *   Entry (64 bytes, sorted ascending by (path_hash, path_bytes)):
 *     0..8   path_hash   (u64)
 *     8..40  sha256      (u8[32])
 *     40..48 size        (u64)
 *     48..52 flags       (u32: bit 0 = BUNDLED, bit 1 = REMOTE)
 *     52..56 path_offset (u32 into string pool)
 *     56..60 path_len    (u32)
 *     60..64 pad         (u32, must be 0)
 */
#ifndef NV_ASSETS_MANIFEST_H
#define NV_ASSETS_MANIFEST_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_ASSET_MANIFEST_HEADER_LEN 32u
#define NV_ASSET_MANIFEST_ENTRY_STRIDE 64u
#define NV_ASSET_MANIFEST_MAX_ENTRIES 1000000u
#define NV_ASSET_MANIFEST_MAX_BASE_URL 4096u
#define NV_ASSET_MANIFEST_MAX_PATH 4096u

#define NV_ASSET_FLAG_BUNDLED (1u << 0)
#define NV_ASSET_FLAG_REMOTE (1u << 1)
#define NV_ASSET_FLAGS_KNOWN (NV_ASSET_FLAG_BUNDLED | NV_ASSET_FLAG_REMOTE)

typedef struct NvAssetManifestView {
  const uint8_t *buf;
  size_t buf_len;
  uint32_t entry_count;
  uint32_t base_url_len;
  uint32_t entries_offset;
  uint32_t string_pool_offset;
  uint32_t string_pool_len;
} NvAssetManifestView;

typedef struct NvAssetManifestEntryView {
  uint64_t path_hash;
  uint8_t sha256[32];
  uint64_t size;
  uint32_t flags;
  const char *path_ptr;
  uint32_t path_len;
} NvAssetManifestEntryView;

static inline uint32_t nv_am_read_u32_le(const uint8_t *p) {
  return ((uint32_t)p[0]) | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static inline uint64_t nv_am_read_u64_le(const uint8_t *p) {
  return ((uint64_t)nv_am_read_u32_le(p)) | (((uint64_t)nv_am_read_u32_le(p + 4u)) << 32);
}

static inline uint64_t nv_am_rotl64(uint64_t x, unsigned int r) {
  return (x << r) | (x >> (64u - r));
}

static inline uint64_t nv_am_xxh64_round(uint64_t acc, uint64_t lane) {
  const uint64_t p1 = UINT64_C(0x9E3779B185EBCA87);
  const uint64_t p2 = UINT64_C(0xC2B2AE3D27D4EB4F);
  acc += lane * p2;
  acc = nv_am_rotl64(acc, 31u);
  return acc * p1;
}

static inline uint64_t nv_am_xxh64_merge(uint64_t acc, uint64_t val) {
  const uint64_t p1 = UINT64_C(0x9E3779B185EBCA87);
  const uint64_t p4 = UINT64_C(0x85EBCA77C2B2AE63);
  acc ^= nv_am_xxh64_round(0u, val);
  return acc * p1 + p4;
}

/* Cyan4973 XXH64 matching `nativeview_hash::xxh64(bytes, seed)` bit-for-bit. */
static inline uint64_t nv_asset_xxh64(const uint8_t *data, size_t len, uint64_t seed) {
  const uint64_t p1 = UINT64_C(0x9E3779B185EBCA87);
  const uint64_t p2 = UINT64_C(0xC2B2AE3D27D4EB4F);
  const uint64_t p3 = UINT64_C(0x165667B19E3779F9);
  const uint64_t p4 = UINT64_C(0x85EBCA77C2B2AE63);
  const uint64_t p5 = UINT64_C(0x27D4EB2F165667C5);
  size_t i = 0u;
  uint64_t h;
  if (len >= 32u) {
    uint64_t v1 = seed + p1 + p2;
    uint64_t v2 = seed + p2;
    uint64_t v3 = seed;
    uint64_t v4 = seed - p1;
    while (i + 32u <= len) {
      v1 = nv_am_xxh64_round(v1, nv_am_read_u64_le(data + i));
      v2 = nv_am_xxh64_round(v2, nv_am_read_u64_le(data + i + 8u));
      v3 = nv_am_xxh64_round(v3, nv_am_read_u64_le(data + i + 16u));
      v4 = nv_am_xxh64_round(v4, nv_am_read_u64_le(data + i + 24u));
      i += 32u;
    }
    h = nv_am_rotl64(v1, 1u) + nv_am_rotl64(v2, 7u) + nv_am_rotl64(v3, 12u) + nv_am_rotl64(v4, 18u);
    h = nv_am_xxh64_merge(h, v1);
    h = nv_am_xxh64_merge(h, v2);
    h = nv_am_xxh64_merge(h, v3);
    h = nv_am_xxh64_merge(h, v4);
  } else {
    h = seed + p5;
  }
  h += (uint64_t)len;
  while (i + 8u <= len) {
    h ^= nv_am_xxh64_round(0u, nv_am_read_u64_le(data + i));
    h = nv_am_rotl64(h, 27u) * p1 + p4;
    i += 8u;
  }
  if (i + 4u <= len) {
    h ^= (uint64_t)nv_am_read_u32_le(data + i) * p1;
    h = nv_am_rotl64(h, 23u) * p2 + p3;
    i += 4u;
  }
  while (i < len) {
    h ^= (uint64_t)data[i] * p5;
    h = nv_am_rotl64(h, 11u) * p1;
    i += 1u;
  }
  h ^= h >> 33;
  h *= p2;
  h ^= h >> 29;
  h *= p3;
  h ^= h >> 32;
  return h;
}

/* Validates the `NVAM0001` header, alignment, padding, and section bounds (zero-copy). */
static inline bool nv_asset_manifest_parse(const uint8_t *buf, size_t buf_len, NvAssetManifestView *out) {
  if (buf == NULL || out == NULL || buf_len < NV_ASSET_MANIFEST_HEADER_LEN) return false;
  if (memcmp(buf, "NVAM0001", 8u) != 0) return false;
  const uint32_t entry_count = nv_am_read_u32_le(buf + 8u);
  const uint32_t base_url_len = nv_am_read_u32_le(buf + 12u);
  const uint32_t entries_offset = nv_am_read_u32_le(buf + 16u);
  const uint32_t string_pool_offset = nv_am_read_u32_le(buf + 20u);
  const uint32_t string_pool_len = nv_am_read_u32_le(buf + 24u);
  const uint32_t reserved = nv_am_read_u32_le(buf + 28u);
  if (reserved != 0u || entry_count > NV_ASSET_MANIFEST_MAX_ENTRIES ||
      base_url_len > NV_ASSET_MANIFEST_MAX_BASE_URL) {
    return false;
  }
  const uint64_t base_end = (uint64_t)NV_ASSET_MANIFEST_HEADER_LEN + (uint64_t)base_url_len;
  const uint64_t expected_entries = (base_end + 7u) & ~UINT64_C(7);
  if ((entries_offset & 7u) != 0u || (uint64_t)entries_offset != expected_entries) return false;
  const uint64_t entries_bytes = (uint64_t)entry_count * (uint64_t)NV_ASSET_MANIFEST_ENTRY_STRIDE;
  const uint64_t expected_pool = expected_entries + entries_bytes;
  if ((string_pool_offset & 7u) != 0u || (uint64_t)string_pool_offset != expected_pool) return false;
  const uint64_t total_len = expected_pool + (uint64_t)string_pool_len;
  if (total_len != (uint64_t)buf_len) return false;
  for (uint64_t p = base_end; p < expected_entries; ++p) {
    if (buf[p] != 0u) return false;
  }
  if (base_url_len > 0u && buf[NV_ASSET_MANIFEST_HEADER_LEN + base_url_len - 1u] == '/') return false;
  out->buf = buf;
  out->buf_len = buf_len;
  out->entry_count = entry_count;
  out->base_url_len = base_url_len;
  out->entries_offset = entries_offset;
  out->string_pool_offset = string_pool_offset;
  out->string_pool_len = string_pool_len;
  return true;
}

static inline const char *nv_asset_manifest_base_url(const NvAssetManifestView *m, size_t *out_len) {
  if (m == NULL || m->buf == NULL) {
    if (out_len != NULL) *out_len = 0u;
    return NULL;
  }
  if (out_len != NULL) *out_len = m->base_url_len;
  return (const char *)(m->buf + NV_ASSET_MANIFEST_HEADER_LEN);
}

/* Zero-copy O(log N) lookup by normalized relative path (`rel_path`, `rel_len`), scanning all
 * entries sharing `path_hash` with exact path comparison to handle hash collisions cleanly. */
static inline bool nv_asset_manifest_lookup(const NvAssetManifestView *m, const char *rel_path, size_t rel_len,
                                            NvAssetManifestEntryView *out) {
  if (m == NULL || m->buf == NULL || rel_path == NULL || rel_len == 0u || rel_len > NV_ASSET_MANIFEST_MAX_PATH ||
      out == NULL || m->entry_count == 0u) {
    return false;
  }
  const uint64_t target_hash = nv_asset_xxh64((const uint8_t *)rel_path, rel_len, 0u);
  const uint8_t *entries = m->buf + m->entries_offset;
  const uint8_t *pool = m->buf + m->string_pool_offset;
  uint32_t lo = 0u;
  uint32_t hi = m->entry_count;
  while (lo < hi) {
    const uint32_t mid = lo + ((hi - lo) >> 1);
    const uint64_t h = nv_am_read_u64_le(entries + (size_t)mid * NV_ASSET_MANIFEST_ENTRY_STRIDE);
    if (h < target_hash) {
      lo = mid + 1u;
    } else {
      hi = mid;
    }
  }
  for (uint32_t idx = lo; idx < m->entry_count; ++idx) {
    const uint8_t *rec = entries + (size_t)idx * NV_ASSET_MANIFEST_ENTRY_STRIDE;
    const uint64_t h = nv_am_read_u64_le(rec);
    if (h != target_hash) break;
    const uint32_t flags = nv_am_read_u32_le(rec + 48u);
    const uint32_t path_offset = nv_am_read_u32_le(rec + 52u);
    const uint32_t path_len = nv_am_read_u32_le(rec + 56u);
    const uint32_t pad = nv_am_read_u32_le(rec + 60u);
    if (pad != 0u || flags == 0u || (flags & ~NV_ASSET_FLAGS_KNOWN) != 0u) return false;
    if ((uint64_t)path_offset + (uint64_t)path_len > (uint64_t)m->string_pool_len) return false;
    if (path_len == rel_len && memcmp(pool + path_offset, rel_path, rel_len) == 0) {
      out->path_hash = h;
      memcpy(out->sha256, rec + 8u, 32u);
      out->size = nv_am_read_u64_le(rec + 40u);
      out->flags = flags;
      out->path_ptr = (const char *)(pool + path_offset);
      out->path_len = path_len;
      return true;
    }
  }
  return false;
}

static inline void nv_asset_manifest_format_sha256_hex(const uint8_t sha256[32], char out_hex[65]) {
  static const char k_hex[] = "0123456789abcdef";
  for (size_t i = 0u; i < 32u; ++i) {
    out_hex[i * 2u] = k_hex[(sha256[i] >> 4) & 0x0Fu];
    out_hex[i * 2u + 1u] = k_hex[sha256[i] & 0x0Fu];
  }
  out_hex[64] = '\0';
}

static inline bool nv_am_ci_eq(const char *a, size_t a_len, const char *lower, size_t b_len) {
  if (a_len != b_len) return false;
  for (size_t i = 0u; i < a_len; ++i) {
    unsigned char c = (unsigned char)a[i];
    if (c >= 'A' && c <= 'Z') c = (unsigned char)(c + ('a' - 'A'));
    if (c != (unsigned char)lower[i]) return false;
  }
  return true;
}

static inline bool nv_am_is_valid_port(const char *p, size_t len) {
  if (p == NULL || len == 0u || len > 5u) return false;
  unsigned int port = 0u;
  for (size_t i = 0u; i < len; ++i) {
    const unsigned char c = (unsigned char)p[i];
    if (c < '0' || c > '9') return false;
    port = port * 10u + (unsigned int)(c - '0');
  }
  return port <= 65535u;
}

/* Returns true iff `url` starts with `http://` or `https://` and its authority host is strictly
 * loopback (`localhost`, `127.0.0.0/8`, or `[::1]`) with no userinfo and a valid optional port. */
static inline bool nv_asset_manifest_is_loopback_url(const char *url, size_t len) {
  if (url == NULL || len < 8u) return false;
  size_t off = 0u;
  if (len >= 7u && nv_am_ci_eq(url, 7u, "http://", 7u)) {
    off = 7u;
  } else if (len >= 8u && nv_am_ci_eq(url, 8u, "https://", 8u)) {
    off = 8u;
  } else {
    return false;
  }
  const char *auth = url + off;
  size_t auth_len = 0u;
  while (off + auth_len < len && auth[auth_len] != '/' && auth[auth_len] != '?' && auth[auth_len] != '#') {
    if (auth[auth_len] == '@') return false;
    ++auth_len;
  }
  if (auth_len == 0u) return false;
  if (auth[0] == '[') {
    size_t close = 1u;
    while (close < auth_len && auth[close] != ']') ++close;
    if (close >= auth_len) return false;
    const size_t tail_off = close + 1u;
    if (tail_off < auth_len) {
      if (auth[tail_off] != ':' || !nv_am_is_valid_port(auth + tail_off + 1u, auth_len - tail_off - 1u)) {
        return false;
      }
    }
    return close == 4u && memcmp(auth + 1u, "::1", 3u) == 0;
  }
  size_t host_len = auth_len;
  for (size_t i = 0u; i < auth_len; ++i) {
    if (auth[i] == ':') {
      if (!nv_am_is_valid_port(auth + i + 1u, auth_len - i - 1u)) return false;
      host_len = i;
      break;
    }
  }
  if (nv_am_ci_eq(auth, host_len, "localhost", 9u)) return true;
  /* Strict IPv4 `127.a.b.c` check. */
  unsigned int octets[4] = {0u, 0u, 0u, 0u};
  size_t part = 0u;
  size_t digits = 0u;
  for (size_t i = 0u; i < host_len; ++i) {
    const unsigned char c = (unsigned char)auth[i];
    if (c == '.') {
      if (digits == 0u || part >= 3u) return false;
      ++part;
      digits = 0u;
    } else if (c >= '0' && c <= '9') {
      octets[part] = octets[part] * 10u + (unsigned int)(c - '0');
      if (octets[part] > 255u) return false;
      ++digits;
    } else {
      return false;
    }
  }
  return part == 3u && digits > 0u && octets[0] == 127u;
}

/* Formats `<base_url>/<sha256_hex>/<percent_encoded_rel_path>` into `out` (NUL-terminated). */
static inline bool nv_asset_manifest_format_remote_url(const NvAssetManifestView *m,
                                                       const NvAssetManifestEntryView *e, char *out,
                                                       size_t cap, size_t *out_len) {
  static const char k_upper_hex[] = "0123456789ABCDEF";
  if (m == NULL || e == NULL || out == NULL || m->base_url_len == 0u) return false;
  char sha_hex[65];
  nv_asset_manifest_format_sha256_hex(e->sha256, sha_hex);
  const size_t prefix_len = (size_t)m->base_url_len + 1u + 64u + 1u;
  if (cap <= prefix_len) return false;
  memcpy(out, m->buf + NV_ASSET_MANIFEST_HEADER_LEN, m->base_url_len);
  size_t pos = m->base_url_len;
  out[pos++] = '/';
  memcpy(out + pos, sha_hex, 64u);
  pos += 64u;
  out[pos++] = '/';
  for (uint32_t i = 0u; i < e->path_len; ++i) {
    const unsigned char b = (unsigned char)e->path_ptr[i];
    const bool unreserved = (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z') || (b >= '0' && b <= '9') ||
                            b == '-' || b == '.' || b == '_' || b == '~' || b == '/';
    if (unreserved) {
      if (pos + 1u >= cap) return false;
      out[pos++] = (char)b;
    } else {
      if (pos + 3u >= cap) return false;
      out[pos++] = '%';
      out[pos++] = k_upper_hex[(b >> 4) & 0x0Fu];
      out[pos++] = k_upper_hex[b & 0x0Fu];
    }
  }
  out[pos] = '\0';
  if (out_len != NULL) *out_len = pos;
  return true;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_ASSETS_MANIFEST_H */
