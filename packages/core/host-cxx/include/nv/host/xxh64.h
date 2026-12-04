/* NV host runtime: canonical XXH64, bit-identical to the Rust `nativeview-hash` crate.
 *
 * One source for C11 (`static inline`) and C++20 (`constexpr`, so C++ bakes table keys and schema
 * hashes at compile time; see <nv/host/xxh64.hpp> for the typed C++ API).
 */
#ifndef NV_HOST_XXH64_H
#define NV_HOST_XXH64_H

#include "api.h"
#include "utf8.h"

#define NV_XXH64_PRIME1 UINT64_C(0x9E3779B185EBCA87)
#define NV_XXH64_PRIME2 UINT64_C(0xC2B2AE3D27D4EB4F)
#define NV_XXH64_PRIME3 UINT64_C(0x165667B19E3779F9)
#define NV_XXH64_PRIME4 UINT64_C(0x85EBCA77C2B2AE63)
#define NV_XXH64_PRIME5 UINT64_C(0x27D4EB2F165667C5)

/* Streaming XXH64 state; digests equal `nv_xxh64` for any chunking. */
typedef struct NvXxh64State {
  uint64_t total_len;
  uint64_t seed;
  uint64_t lanes[4];
  uint8_t buf[32];
  size_t buf_len;
} NvXxh64State;

/* 64-bit identity key (table keys, schema hashes, interface ids; Rust `nativeview_hash::Key64`). */
typedef struct NvKey64 {
  uint64_t value;
} NvKey64;

NV_INLINE uint64_t nv_xxh64_rotl(uint64_t x, unsigned r) { return (x << r) | (x >> (64u - r)); }

NV_INLINE uint64_t nv_xxh64_round(uint64_t acc, uint64_t lane) {
  return nv_xxh64_rotl(acc + lane * NV_XXH64_PRIME2, 31u) * NV_XXH64_PRIME1;
}

NV_INLINE uint64_t nv_xxh64_merge_round(uint64_t acc, uint64_t val) {
  return (acc ^ nv_xxh64_round(0u, val)) * NV_XXH64_PRIME1 + NV_XXH64_PRIME4;
}

NV_INLINE void nv_xxh64_stripe(uint64_t lanes[4], const uint8_t* p) {
  lanes[0] = nv_xxh64_round(lanes[0], nv_load_u64_le(p));
  lanes[1] = nv_xxh64_round(lanes[1], nv_load_u64_le(p + 8));
  lanes[2] = nv_xxh64_round(lanes[2], nv_load_u64_le(p + 16));
  lanes[3] = nv_xxh64_round(lanes[3], nv_load_u64_le(p + 24));
}

NV_INLINE NvXxh64State nv_xxh64_init(uint64_t seed) {
  NvXxh64State s = {
      0u,
      seed,
      {seed + NV_XXH64_PRIME1 + NV_XXH64_PRIME2, seed + NV_XXH64_PRIME2, seed, seed - NV_XXH64_PRIME1},
      {0u},
      0u};
  return s;
}

/* Feeds `data[0..len)`; `data` may be NULL when `len == 0`. */
NV_INLINE void nv_xxh64_update(NvXxh64State* s, const uint8_t* data, size_t len) {
  size_t i = 0u;
  s->total_len += (uint64_t)len;
  if (s->buf_len > 0u) {
    while (s->buf_len < 32u && i < len) s->buf[s->buf_len++] = data[i++];
    if (s->buf_len < 32u) return;
    nv_xxh64_stripe(s->lanes, s->buf);
    s->buf_len = 0u;
  }
  for (; i + 32u <= len; i += 32u) nv_xxh64_stripe(s->lanes, data + i);
  while (i < len) s->buf[s->buf_len++] = data[i++];
}

/* Digest of everything fed so far (the state stays usable). */
NV_INLINE uint64_t nv_xxh64_digest(const NvXxh64State* s) {
  uint64_t h = s->seed + NV_XXH64_PRIME5;
  size_t i = 0u;
  if (s->total_len >= 32u) {
    h = nv_xxh64_rotl(s->lanes[0], 1u) + nv_xxh64_rotl(s->lanes[1], 7u) +
        nv_xxh64_rotl(s->lanes[2], 12u) + nv_xxh64_rotl(s->lanes[3], 18u);
    h = nv_xxh64_merge_round(h, s->lanes[0]);
    h = nv_xxh64_merge_round(h, s->lanes[1]);
    h = nv_xxh64_merge_round(h, s->lanes[2]);
    h = nv_xxh64_merge_round(h, s->lanes[3]);
  }
  h += s->total_len;
  for (; i + 8u <= s->buf_len; i += 8u) {
    h ^= nv_xxh64_round(0u, nv_load_u64_le(s->buf + i));
    h = nv_xxh64_rotl(h, 27u) * NV_XXH64_PRIME1 + NV_XXH64_PRIME4;
  }
  if (i + 4u <= s->buf_len) {
    h ^= (uint64_t)nv_load_u32_le(s->buf + i) * NV_XXH64_PRIME1;
    h = nv_xxh64_rotl(h, 23u) * NV_XXH64_PRIME2 + NV_XXH64_PRIME3;
    i += 4u;
  }
  for (; i < s->buf_len; ++i) {
    h ^= (uint64_t)s->buf[i] * NV_XXH64_PRIME5;
    h = nv_xxh64_rotl(h, 11u) * NV_XXH64_PRIME1;
  }
  h ^= h >> 33;
  h *= NV_XXH64_PRIME2;
  h ^= h >> 29;
  h *= NV_XXH64_PRIME3;
  return h ^ (h >> 32);
}

/* One-shot canonical XXH64 of `data[0..len)` with `seed`. */
NV_INLINE uint64_t nv_xxh64(const uint8_t* data, size_t len, uint64_t seed) {
  NvXxh64State s = nv_xxh64_init(seed);
  nv_xxh64_update(&s, data, len);
  return nv_xxh64_digest(&s);
}

NV_INLINE uint32_t nv_key64_lo(NvKey64 key) { return (uint32_t)(key.value & 0xFFFFFFFFu); }
NV_INLINE uint32_t nv_key64_hi(NvKey64 key) { return (uint32_t)(key.value >> 32); }

NV_INLINE NvKey64 nv_key64_from_halves(uint32_t lo, uint32_t hi) {
  NvKey64 key = {((uint64_t)hi << 32) | (uint64_t)lo};
  return key;
}

NV_INLINE int nv_key64_eq(NvKey64 a, NvKey64 b) { return a.value == b.value; }

/* Identity of a UTF-8 name: `xxh64(name, 0)` (Rust `nativeview_hash::const_id` / `Key64::of`).
 * Returns 0 and leaves `*out` untouched when `out` is NULL, `name` is NULL with `len > 0`, or
 * `name[0..len)` is not well-formed UTF-8 (a Rust `&str`
 * can never hold such a name), else 1. */
#if defined(__cplusplus)
inline int nv_key64_of(const char* name, size_t len, NvKey64* out) {
  const uint8_t* bytes = reinterpret_cast<const uint8_t*>(name);
#else
static inline int nv_key64_of(const char* name, size_t len, NvKey64* out) {
  const uint8_t* bytes = (const uint8_t*)name;
#endif
  if (out == NULL || (name == NULL && len > 0u) || nv_utf8_valid(bytes, len) == 0) return 0;
  out->value = nv_xxh64(bytes, len, 0u);
  return 1;
}

#endif /* NV_HOST_XXH64_H */
