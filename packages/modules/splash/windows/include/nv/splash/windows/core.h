/* Canonical Windows C11 core for `splash`.
 * Compiled identically by CMake (`nv_splash_win`) and Cargo (`nativeview-splash` `build.rs`). */
#ifndef NV_SPLASH_WIN_CORE_H
#define NV_SPLASH_WIN_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifdef NV_SPLASH_WIN_RUST_BUILD
#define nv_splash_win_is_supported nv_splash_win_rs_is_supported
#endif

/* Returns 1 when `splash` is supported on this Windows host, else 0. */
uint8_t nv_splash_win_is_supported(void);

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_WIN_CORE_H */
