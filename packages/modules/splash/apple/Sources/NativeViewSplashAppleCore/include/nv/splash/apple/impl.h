/* Canonical Apple (macOS & iOS/tvOS/watchOS/visionOS) C-ABI core for `splash`.
 * Compiled identically by SwiftPM (`NativeViewSplashAppleCore`), CMake (`nv_splash_apple`),
 * and Cargo (`nativeview-splash` `build.rs`). */
#ifndef NV_SPLASH_APPLE_CORE_H
#define NV_SPLASH_APPLE_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes matching `NvModStatus` (`nv_abi.generated.h`). */
#define NV_SPLASH_APPLE_OK 0
#define NV_SPLASH_APPLE_UNSUPPORTED (-2)
#define NV_SPLASH_APPLE_INVALID_ARG (-4)
#define NV_SPLASH_APPLE_INTERNAL_ERROR (-8)

/* Lifecycle states matching `SplashState`. */
#define NV_SPLASH_STATE_VISIBLE 1u
#define NV_SPLASH_STATE_HIDING 2u
#define NV_SPLASH_STATE_HIDDEN 3u

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_SPLASH_APPLE_RUST_BUILD
#define nv_splash_apple_is_supported nv_splash_apple_rs_is_supported
#define nv_splash_apple_default_image_width_pt nv_splash_apple_rs_default_image_width_pt
#define nv_splash_apple_default_exit_duration_ms nv_splash_apple_rs_default_exit_duration_ms
#define nv_splash_apple_shared nv_splash_apple_rs_shared
#define nv_splash_apple_create nv_splash_apple_rs_create
#define nv_splash_apple_create_with_config nv_splash_apple_rs_create_with_config
#define nv_splash_apple_destroy nv_splash_apple_rs_destroy
#define nv_splash_apple_attach_window_handle nv_splash_apple_rs_attach_window_handle
#define nv_splash_apple_attach_window nv_splash_apple_rs_attach_window
#define nv_splash_apple_notify_first_frame_handle nv_splash_apple_rs_notify_first_frame_handle
#define nv_splash_apple_notify_first_frame nv_splash_apple_rs_notify_first_frame
#define nv_splash_apple_force_hide_handle nv_splash_apple_rs_force_hide_handle
#define nv_splash_apple_force_hide nv_splash_apple_rs_force_hide
#define nv_splash_apple_prevent_auto_hide nv_splash_apple_rs_prevent_auto_hide
#define nv_splash_apple_hide nv_splash_apple_rs_hide
#define nv_splash_apple_state nv_splash_apple_rs_state
#define nv_splash_apple_metrics nv_splash_apple_rs_metrics
#define nv_splash_apple_set_reduce_motion_override nv_splash_apple_rs_set_reduce_motion_override
#endif

typedef struct NvSplashAppleHandle NvSplashAppleHandle;

typedef struct NvSplashAppleConfig {
  const char *background_hex;
  const char *dark_background_hex;
  const char *image_name;
  const char *dark_image_name;
  uint32_t image_width_pt;
  uint8_t hold_manual;
  uint8_t has_splash;
} NvSplashAppleConfig;

typedef struct NvSplashAppleMetrics {
  uint8_t visible;
  uint8_t has_icon_rect;
  float icon_x;
  float icon_y;
  float icon_width;
  float icon_height;
  float viewport_width;
  float viewport_height;
} NvSplashAppleMetrics;

/* Returns 1 on supported Apple UI platforms (iOS/macOS/tvOS/visionOS), else 0. */
uint8_t nv_splash_apple_is_supported(void);

/* Returns the single-sourced default icon width in logical pt (`NV_DEFAULT_IMAGE_WIDTH_DP`). */
uint32_t nv_splash_apple_default_image_width_pt(void);

/* Returns the single-sourced default exit duration in ms (`NV_DEFAULT_EXIT_DURATION_MS`). */
uint32_t nv_splash_apple_default_exit_duration_ms(void);

/* Returns the process-wide shared Apple splash handle initialized from `Bundle.main.infoDictionary`. */
NvSplashAppleHandle *nv_splash_apple_shared(void);

/* Creates an isolated handle initialized from `Bundle.main.infoDictionary`. */
NvSplashAppleHandle *nv_splash_apple_create(void);

/* Creates an isolated handle initialized from explicit `config` (must be non-null). */
NvSplashAppleHandle *nv_splash_apple_create_with_config(const NvSplashAppleConfig *config);

/* Releases caller ownership of an isolated handle (safe with in-flight blocks via ARC). */
void nv_splash_apple_destroy(NvSplashAppleHandle *handle);

/* Attaches the native splash overlay to `UIWindow *` (iOS) or `NSWindow *` (macOS). */
void nv_splash_apple_attach_window_handle(NvSplashAppleHandle *handle, void *native_window);

/* Attaches the process shared splash overlay to `UIWindow *` (iOS) or `NSWindow *` (macOS). */
void nv_splash_apple_attach_window(void *native_window);

/* Signals that the host painted its first frame; auto-hides atomically unless held/prevented. */
void nv_splash_apple_notify_first_frame_handle(NvSplashAppleHandle *handle);

/* Signals first frame on the process shared splash handle. */
void nv_splash_apple_notify_first_frame(void);

/* Unconditionally dismisses the splash overlay (used for fatal host error screens). */
void nv_splash_apple_force_hide_handle(NvSplashAppleHandle *handle);

/* Unconditionally dismisses the process shared splash overlay. */
void nv_splash_apple_force_hide(void);

/* Prevents automatic dismissal on first frame. */
int32_t nv_splash_apple_prevent_auto_hide(NvSplashAppleHandle *handle);

/* Dismisses the splash overlay using a validated exit transition. */
int32_t nv_splash_apple_hide(
    NvSplashAppleHandle *handle, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);

/* Reads the current lifecycle state (`NV_SPLASH_STATE_*`). */
int32_t nv_splash_apple_state(NvSplashAppleHandle *handle, uint8_t *out_state);

/* Reads current visibility, viewport size, and icon bounding rect in logical top-left pt. */
int32_t nv_splash_apple_metrics(NvSplashAppleHandle *handle, NvSplashAppleMetrics *out_metrics);

/* Test/accessibility override: `-1` = OS setting, `0` = off, `1` = reduce motion enabled. */
void nv_splash_apple_set_reduce_motion_override(NvSplashAppleHandle *handle, int8_t override_value);

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_APPLE_CORE_H */
