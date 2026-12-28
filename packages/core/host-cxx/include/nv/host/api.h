/* NV host runtime: portable C11 / C++20 macros and little-endian byte loaders.
 *
 * Every NV binary ABI is little-endian. The loaders below assemble values byte by byte, so they
 * are alignment-free, strict-aliasing-safe and `constexpr` in C++20 (compilers fold them to one
 * unaligned load on little-endian targets).
 */
#ifndef NV_HOST_API_H
#define NV_HOST_API_H

#ifndef __cplusplus
#include <stdbool.h>
#endif
#include <stddef.h>
#include <stdint.h>

#if defined(__cplusplus)
#define NV_EXTERN_C_BEGIN extern "C" {
#define NV_EXTERN_C_END }
/* `constexpr` functions are implicitly `inline` and usable in constant expressions. */
#define NV_INLINE constexpr inline
#ifndef NV_STATIC_ASSERT
#define NV_STATIC_ASSERT(cond, msg) static_assert((cond), msg)
#endif
#define NV_ALIGNOF(type) alignof(type)
/* Over-aligns a struct member (and so its struct), like Rust `#[repr(C, align(N))]`. */
#define NV_ALIGNAS(n) alignas(n)
#else
#define NV_EXTERN_C_BEGIN
#define NV_EXTERN_C_END
#define NV_INLINE static inline
#ifndef NV_STATIC_ASSERT
#define NV_STATIC_ASSERT(cond, msg) _Static_assert((cond), msg)
#endif
#define NV_ALIGNOF(type) _Alignof(type)
#define NV_ALIGNAS(n) _Alignas(n)
#endif

#define NV_OFFSETOF(type, member) offsetof(type, member)

/* Symbol visibility for functions exported across the C ABI (`nv_get_interface`, host shims).
 * Windows: `dllexport` while building the DLL (`NV_BUILDING_LIBRARY`), `dllimport` only when a
 * consumer opts in (`NV_IMPORTING_LIBRARY`); otherwise nothing, so static libraries link. A
 * build may predefine `NV_API` itself. */
#ifndef NV_API
#if defined(_WIN32)
#if defined(NV_BUILDING_LIBRARY)
#define NV_API __declspec(dllexport)
#elif defined(NV_IMPORTING_LIBRARY)
#define NV_API __declspec(dllimport)
#else
#define NV_API
#endif
#elif defined(__GNUC__) || defined(__clang__)
#define NV_API __attribute__((visibility("default")))
#else
#define NV_API
#endif
#endif

/* The binary ABI is little-endian only; refuse to compile anywhere else. */
#if defined(__BYTE_ORDER__) && defined(__ORDER_LITTLE_ENDIAN__)
NV_STATIC_ASSERT(__BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__, "NV requires a little-endian target");
#endif

NV_STATIC_ASSERT(sizeof(float) == 4, "NV requires IEEE-754 binary32 float");
NV_STATIC_ASSERT(sizeof(double) == 8, "NV requires IEEE-754 binary64 double");

NV_INLINE uint16_t nv_load_u16_le(const uint8_t* p) {
  return (uint16_t)((uint16_t)p[0] | (uint16_t)((uint16_t)p[1] << 8));
}

NV_INLINE uint32_t nv_load_u32_le(const uint8_t* p) {
  return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

NV_INLINE uint64_t nv_load_u64_le(const uint8_t* p) {
  return (uint64_t)nv_load_u32_le(p) | ((uint64_t)nv_load_u32_le(p + 4) << 32);
}

NV_INLINE void nv_store_u16_le(uint8_t* p, uint16_t v) {
  p[0] = (uint8_t)(v & 0xFFu);
  p[1] = (uint8_t)(v >> 8);
}

NV_INLINE void nv_store_u32_le(uint8_t* p, uint32_t v) {
  p[0] = (uint8_t)(v & 0xFFu);
  p[1] = (uint8_t)((v >> 8) & 0xFFu);
  p[2] = (uint8_t)((v >> 16) & 0xFFu);
  p[3] = (uint8_t)(v >> 24);
}

NV_INLINE void nv_store_u64_le(uint8_t* p, uint64_t v) {
  nv_store_u32_le(p, (uint32_t)(v & 0xFFFFFFFFu));
  nv_store_u32_le(p + 4, (uint32_t)(v >> 32));
}

/* Value of the ASCII hex digit `c` (`0-9`, `a-f`, `A-F`), or -1. */
NV_INLINE int nv_ascii_hex(uint8_t c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

/* Packs/unpacks RGBA8888 (`r` in low byte) without host-endian assumptions. */
NV_INLINE uint32_t nv_rgba_pack(uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
  return (uint32_t)r | ((uint32_t)g << 8u) | ((uint32_t)b << 16u) | ((uint32_t)a << 24u);
}
NV_INLINE uint8_t nv_rgba_r(uint32_t v) { return (uint8_t)(v & 0xFFu); }
NV_INLINE uint8_t nv_rgba_g(uint32_t v) { return (uint8_t)((v >> 8u) & 0xFFu); }
NV_INLINE uint8_t nv_rgba_b(uint32_t v) { return (uint8_t)((v >> 16u) & 0xFFu); }
NV_INLINE uint8_t nv_rgba_a(uint32_t v) { return (uint8_t)((v >> 24u) & 0xFFu); }

/* Zero-initializes `size` bytes at `out` when both `host` and `out` are non-NULL; returns 1 on success. */
static inline int nv_zero_out_if_valid(const void* host, void* out, size_t size) {
  if (host == NULL || out == NULL) return 0;
  unsigned char* p = (unsigned char*)out;
  for (size_t i = 0u; i < size; ++i) p[i] = 0u;
  return 1;
}

/* 1 when `[shift, shift + width)` is a non-empty bit range inside one 32-bit word. */
NV_INLINE int nv_bits_range_valid(uint32_t shift, uint32_t width) {
  return width >= 1u && width <= 32u && shift < 32u && shift + width <= 32u;
}

/* `bits[shift .. shift + width)` of `word`; total: an invalid range yields 0 (never a UB shift). */
NV_INLINE uint32_t nv_bits_extract(uint32_t word, uint32_t shift, uint32_t width) {
  if (!nv_bits_range_valid(shift, width)) return 0u;
  return width == 32u ? word : (word >> shift) & ((1u << width) - 1u);
}

/* Sign-extends the low `width` bits of `bits`; total: `width` outside `1..=32` yields 0. */
NV_INLINE int32_t nv_bits_sign_extend(uint32_t bits, uint32_t width) {
  if (width < 1u || width > 32u) return 0;
  const uint32_t sign = 1u << (width - 1u);
  const uint32_t masked = width >= 32u ? bits : bits & ((1u << width) - 1u);
  /* `masked - 2^width` in 64-bit: no implementation-defined unsigned -> signed narrowing. */
  return (masked & sign) != 0u ? (int32_t)((int64_t)masked - (int64_t)((uint64_t)1u << width))
                               : (int32_t)masked;
}

#endif /* NV_HOST_API_H */
