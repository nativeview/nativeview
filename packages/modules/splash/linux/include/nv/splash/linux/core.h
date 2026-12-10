/* Canonical Linux C11 core for `splash` (zero GTK or Qt UI toolkit dependency).
 * Compiled identically by CMake (`nv_splash_linux`) and Cargo (`nativeview-splash` `build.rs`). */
#ifndef NV_SPLASH_LINUX_CORE_H
#define NV_SPLASH_LINUX_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifdef NV_SPLASH_LINUX_RUST_BUILD
#define nv_splash_linux_is_supported nv_splash_linux_rs_is_supported
#endif

/* Returns 1 when `splash` is supported on this Linux host, else 0. */
uint8_t nv_splash_linux_is_supported(void);

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_LINUX_CORE_H */
