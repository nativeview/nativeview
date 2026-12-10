/* Canonical Apple (macOS & iOS/tvOS/watchOS/visionOS) C-ABI core for `splash`.
 * Compiled identically by SwiftPM (`NativeViewSplashAppleCore`), CMake (`nv_splash_apple`),
 * and Cargo (`nativeview-splash` `build.rs`). */
#ifndef NV_SPLASH_APPLE_CORE_H
#define NV_SPLASH_APPLE_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_SPLASH_APPLE_RUST_BUILD
#define nv_splash_apple_is_supported nv_splash_apple_rs_is_supported
#endif

/* Returns 1 when `splash` is supported on this Apple platform, else 0. */
uint8_t nv_splash_apple_is_supported(void);

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_APPLE_CORE_H */
