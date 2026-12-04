/* NV host runtime: allocation-free strict UTF-8 validation (single-sourced in
 * `nv_wire_c11.generated.h`, same acceptance as Rust `core::str::from_utf8`). */
#ifndef NV_HOST_UTF8_H
#define NV_HOST_UTF8_H

#include "api.h"
#include "../generated/nv_wire_c11.generated.h"

/* Returns 1 when `p[0..len)` is well-formed UTF-8 (`p` may be NULL only when `len == 0`). */
NV_INLINE int nv_utf8_valid(const uint8_t* p, size_t len) {
  return nv_c11_utf8_valid(p, len) ? 1 : 0;
}

#endif /* NV_HOST_UTF8_H */
