/* Canonical Apple (macOS AppKit/Foundation & iOS/tvOS/visionOS UIKit/Foundation) C-ABI
 * SystemEnv core: theme snapshot, locale snapshot, and generation-guarded OS change observers.
 * Compiled identically by SwiftPM (`NveSystemEnvAppleCore`), CMake (`nve_system_env_apple`),
 * `hosts/ios-shell/run-simulator.sh`, `scripts/check-suites.sh`, and Cargo (`nve-system-env`). */
#ifndef NVE_SYSTEM_ENV_APPLE_CORE_H
#define NVE_SYSTEM_ENV_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NVE_SYSTEM_ENV_APPLE_RUST_BUILD
#define nve_system_env_apple_get_theme nve_system_env_apple_rs_get_theme
#define nve_system_env_apple_get_locale nve_system_env_apple_rs_get_locale
#define nve_system_env_apple_observer_create nve_system_env_apple_rs_observer_create
#define nve_system_env_apple_observer_start nve_system_env_apple_rs_observer_start
#define nve_system_env_apple_observer_stop nve_system_env_apple_rs_observer_stop
#define nve_system_env_apple_observer_destroy nve_system_env_apple_rs_observer_destroy
#endif

/* 12-byte POD matching `RawThemeSnapshot` (`color_scheme`: 0=Unspecified, 1=Light, 2=Dark;
 * `contrast`: 0=Standard, 1=High). */
typedef struct NveSystemEnvAppleTheme {
  uint8_t color_scheme;
  uint8_t contrast;
  uint8_t reduced_motion;
  uint8_t reduced_transparency;
  uint32_t accent_rgba;
  uint16_t font_scale_x1000;
  uint16_t scale_factor_x100;
} NveSystemEnvAppleTheme;

/* Invoked synchronously while UTF-8 locale strings remain valid inside `@autoreleasepool`. */
typedef void (*nve_system_env_apple_locale_cb)(
    void* ctx,
    const uint8_t* tag,
    size_t tag_len,
    const uint8_t* language,
    size_t language_len,
    const uint8_t* region,
    size_t region_len,
    uint8_t is_rtl,
    uint8_t uses_24h_clock,
    const uint8_t* timezone,
    size_t timezone_len);

/* Samples the current Apple system theme & accessibility snapshot. Safe from main or background
 * threads (avoids main-queue `dispatch_sync` when `NSApp == nil` in headless CLI/test processes). */
void nve_system_env_apple_get_theme(NveSystemEnvAppleTheme* out_theme);

/* Samples the current Apple system locale & timezone snapshot and delivers it to `cb`. */
void nve_system_env_apple_get_locale(nve_system_env_apple_locale_cb cb, void* ctx);

/* Generation-guarded OS appearance / accessibility / locale observer. */
typedef void (*nve_system_env_apple_change_cb)(void* ctx);
typedef struct NveSystemEnvAppleObserver NveSystemEnvAppleObserver;

NveSystemEnvAppleObserver* nve_system_env_apple_observer_create(
    nve_system_env_apple_change_cb on_theme,
    nve_system_env_apple_change_cb on_locale,
    void* ctx);

/* Starts (or idempotently re-starts) OS observers on the main queue. Safe from any thread. */
void nve_system_env_apple_observer_start(NveSystemEnvAppleObserver* obs);

/* Detaches callbacks immediately and removes OS observers asynchronously on the main queue. */
void nve_system_env_apple_observer_stop(NveSystemEnvAppleObserver* obs);

/* Stops and releases `obs`. NULL is a no-op. */
void nve_system_env_apple_observer_destroy(NveSystemEnvAppleObserver* obs);

#ifdef __cplusplus
}
#endif

#endif /* NVE_SYSTEM_ENV_APPLE_CORE_H */
