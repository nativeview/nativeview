/* Canonical Apple (macOS AppKit/Foundation & iOS/tvOS/visionOS UIKit/Foundation) C-ABI
 * SystemEnv core: theme snapshot, locale snapshot, and generation-guarded OS change observers.
 * Compiled identically by SwiftPM (`NativeViewSystemEnvAppleCore`), CMake (`nv_system_env_apple`),
 * `hosts/ios-shell/CMakeLists.txt`, `scripts/check-suites.sh`, and Cargo (`nativeview-system-env`). */
#ifndef NV_SYSTEM_ENV_APPLE_CORE_H
#define NV_SYSTEM_ENV_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_SYSTEM_ENV_APPLE_RUST_BUILD
#define nv_system_env_apple_get_theme nv_system_env_apple_rs_get_theme
#define nv_system_env_apple_text_scale_x1000 nv_system_env_apple_rs_text_scale_x1000
#define nv_system_env_apple_get_locale nv_system_env_apple_rs_get_locale
#define nv_system_env_apple_observer_create nv_system_env_apple_rs_observer_create
#define nv_system_env_apple_observer_start nv_system_env_apple_rs_observer_start
#define nv_system_env_apple_observer_stop nv_system_env_apple_rs_observer_stop
#define nv_system_env_apple_observer_destroy nv_system_env_apple_rs_observer_destroy
#define nv_system_env_apple_clamp_font_scale_x1000 nv_system_env_apple_rs_clamp_font_scale_x1000
#define nv_system_env_apple_clamp_scale_factor_x100 nv_system_env_apple_rs_clamp_scale_factor_x100
#endif

/* 12-byte POD matching `RawThemeSnapshot` (`color_scheme`: 0=Unspecified, 1=Light, 2=Dark;
 * `contrast`: 0=Standard, 1=High). */
typedef struct NvSystemEnvAppleTheme {
  uint8_t color_scheme;
  uint8_t contrast;
  uint8_t reduced_motion;
  uint8_t reduced_transparency;
  uint32_t accent_rgba;
  uint16_t font_scale_x1000;
  uint16_t scale_factor_x100;
} NvSystemEnvAppleTheme;

/* Invoked synchronously while UTF-8 locale strings remain valid inside `@autoreleasepool`. */
typedef void (*nv_system_env_apple_locale_cb)(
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
void nv_system_env_apple_get_theme(NvSystemEnvAppleTheme* out_theme);

#if TARGET_OS_OSX
/* The user's macOS text size (`font_scale_x1000` of the theme) alone: cheap, and needs no `NSApp`. */
uint16_t nv_system_env_apple_text_scale_x1000(void);
#endif

/* Samples the current Apple system locale & timezone snapshot and delivers it to `cb`. */
void nv_system_env_apple_get_locale(nv_system_env_apple_locale_cb cb, void* ctx);

/* Generation-guarded OS appearance / accessibility / locale observer. */
typedef void (*nv_system_env_apple_change_cb)(void* ctx);
typedef struct NvSystemEnvAppleObserver NvSystemEnvAppleObserver;

NvSystemEnvAppleObserver* nv_system_env_apple_observer_create(
    nv_system_env_apple_change_cb on_theme,
    nv_system_env_apple_change_cb on_locale,
    void* ctx);

/* Starts (or idempotently re-starts) OS observers on the main queue. Safe from any thread. */
void nv_system_env_apple_observer_start(NvSystemEnvAppleObserver* obs);

/* Detaches callbacks immediately and removes OS observers asynchronously on the main queue. */
void nv_system_env_apple_observer_stop(NvSystemEnvAppleObserver* obs);

/* Stops and releases `obs`. NULL is a no-op. */
void nv_system_env_apple_observer_destroy(NvSystemEnvAppleObserver* obs);

/* Single-source C11 font scale and display scale factor clamping helpers (`theme_helpers_c.h`). */
uint16_t nv_system_env_apple_clamp_font_scale_x1000(double factor);
uint16_t nv_system_env_apple_clamp_scale_factor_x100(double factor);

#ifdef __cplusplus
}
#endif

#endif /* NV_SYSTEM_ENV_APPLE_CORE_H */
