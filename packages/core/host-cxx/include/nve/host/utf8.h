/* NVE host runtime: allocation-free strict UTF-8 validation (single-sourced in
 * `nve_wire_c11.generated.h`, same acceptance as Rust `core::str::from_utf8`). */
#ifndef NVE_HOST_UTF8_H
#define NVE_HOST_UTF8_H

#include "api.h"
#include "../generated/nve_wire_c11.generated.h"

/* Returns 1 when `p[0..len)` is well-formed UTF-8 (`p` may be NULL only when `len == 0`). */
NVE_INLINE int nve_utf8_valid(const uint8_t* p, size_t len) {
  return nve_c11_utf8_valid(p, len) ? 1 : 0;
}

#endif /* NVE_HOST_UTF8_H */
