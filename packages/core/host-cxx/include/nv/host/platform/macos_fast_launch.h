/* NV host runtime: single-source macOS Hyper-Fast Launch C11 ABI.
 *
 * Shared by both `packages/backends/apple` (`hosts/macos-shell`, CMake) and
 * `packages/backends/skia-desktop` (`hosts/skia-shell`, Cargo `build.rs` via `cc`).
 *
 * Phases:
 *   0. Parallel background display-mode + Metal device prewarm (never touches CFPreferences off-main).
 *   1. Instant SkyLight pre-window painted from cached `<frame0_path>.snap`, inline pixel buffer,
 *      or a theme-matched window surface with native-height titlebar strip.
 *   2. Guarded AppKit init-deferral swizzles (`_registerApplicationWithUIIntelligence`,
 *      `+[NSWritingToolsCoordinator isWritingToolsAvailable]`) + `NSWindowAnimationBehaviorNone`.
 *   3. Single-vsync atomic `SLSDisableUpdate` handoff to the real `NSWindow` and atomic
 *      Frame-0 snapshot persistence on exit.
 *
 * Automatically falls back silently on missing SPIs, headless mode, `--no-fast-launch`,
 * `NV_DISABLE_FAST_LAUNCH=1` (`NV_FAST_LAUNCH=0`), `NV_DISABLE_SKYLIGHT_LAUNCH=1`, or
 * `NV_DISABLE_APPKIT_SWIZZLE=1`.
 */
#ifndef NV_HOST_PLATFORM_MACOS_FAST_LAUNCH_H
#define NV_HOST_PLATFORM_MACOS_FAST_LAUNCH_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvMacosFastLaunchState NvMacosFastLaunchState;
typedef NvMacosFastLaunchState* NvMacosFastLaunchHandle;

typedef enum NvMacosFastLaunchPixelFormat {
  NV_MACOS_FAST_LAUNCH_PIXELS_NONE = 0,
  NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL = 1,
  NV_MACOS_FAST_LAUNCH_PIXELS_RGBA8_PREMUL = 2,
} NvMacosFastLaunchPixelFormat;

typedef enum NvMacosFastLaunchTheme {
  NV_MACOS_FAST_LAUNCH_THEME_SYSTEM = 0,
  NV_MACOS_FAST_LAUNCH_THEME_LIGHT = 1,
  NV_MACOS_FAST_LAUNCH_THEME_DARK = 2,
} NvMacosFastLaunchTheme;

typedef struct NvMacosFastLaunchRect {
  double content_x;
  double content_y;
  double content_w;
  double content_h;
  double frame_x;
  double frame_y;
  double frame_w;
  double frame_h;
  double skylight_x;
  double skylight_y;
  double titlebar_h;
  double display_scale;
  uint8_t valid;
  uint8_t skylight_active;
  uint8_t snapshot_hit;
  uint8_t dark_mode;
} NvMacosFastLaunchRect;

typedef struct NvMacosFastLaunchConfig {
  int32_t content_width;
  int32_t content_height;
  uint8_t disable_fast_launch;
  uint8_t headless;
  uint8_t theme;
  uint8_t initial_pixel_format;
  const char* frame0_path;
  uint64_t app_build_id;
  uint64_t env_hash;
  const uint8_t* initial_pixels;
  uint32_t initial_pixels_w;
  uint32_t initial_pixels_h;
  uint32_t initial_pixels_bpr;
  uint64_t process_start_ns;
} NvMacosFastLaunchConfig;

/* High-resolution monotonic `CLOCK_UPTIME_RAW` timestamp in nanoseconds. */
uint64_t nv_macos_fast_launch_now_ns(void);

/* Primary display backing scale via CoreGraphics without initializing AppKit. */
double nv_macos_fast_launch_primary_scale(void);

/* Resolves dark mode from `theme` override, `NV_COLOR_SCHEME`, or main-thread defaults. */
bool nv_macos_fast_launch_resolve_dark(uint8_t theme);

/* Begins Phases 0-2 before `[NSApplication sharedApplication]` / winit `EventLoop::build()`.
 * Always returns a non-NULL handle (even when disabled/headless) for uniform telemetry & cleanup. */
NvMacosFastLaunchHandle nv_macos_fast_launch_begin(const NvMacosFastLaunchConfig* config);

/* Returns true when fast-launch is enabled for `handle`. */
bool nv_macos_fast_launch_is_enabled(NvMacosFastLaunchHandle handle);

/* Returns planned centered primary-display coordinates (SkyLight top-left + Cocoa bottom-left). */
NvMacosFastLaunchRect nv_macos_fast_launch_planned_rect(NvMacosFastLaunchHandle handle);

/* Suppresses initial `NSWindow` open animation (`NSWindowAnimationBehaviorNone`) when fast-launch
 * is active. Passing `handle == NULL` checks the currently active process session. */
void nv_macos_fast_launch_prepare_window(NvMacosFastLaunchHandle handle, void* ns_window);

/* Phase 3: Atomically swaps SkyLight proxy window out and orders `ns_window` front inside
 * `SLSDisableUpdate` / `SLSReenableUpdate`, restoring `NSWindowAnimationBehaviorDefault` async. */
void nv_macos_fast_launch_handoff(NvMacosFastLaunchHandle handle, void* ns_window, bool activate);

/* Completes deferred AppKit init (UI Intelligence + Writing Tools) after Frame 1. Idempotent. */
void nv_macos_fast_launch_complete_deferred_init(NvMacosFastLaunchHandle handle);

/* Atomically writes `<frame0_path>.snap` alongside `frame0.nv02` from premultiplied BGRA8/RGBA8. */
bool nv_macos_fast_launch_save_snapshot(const char* frame0_path,
                                        const uint8_t* pixels,
                                        uint32_t px_w,
                                        uint32_t px_h,
                                        uint32_t bytes_per_row,
                                        uint8_t pixel_format,
                                        int32_t content_w_dips,
                                        int32_t content_h_dips,
                                        float scale,
                                        float titlebar_h,
                                        uint64_t app_build_id,
                                        uint64_t env_hash,
                                        bool dark_mode,
                                        void* ns_window);

/* Emits a named startup trace point to stderr when `NV_TRACE_STARTUP=1`. */
void nv_macos_fast_launch_trace(NvMacosFastLaunchHandle handle, const char* label);

/* Releases any remaining SkyLight window, flushes deferred init, and frees `handle`. */
void nv_macos_fast_launch_destroy(NvMacosFastLaunchHandle handle);

#ifdef __cplusplus
}
#endif

#endif /* NV_HOST_PLATFORM_MACOS_FAST_LAUNCH_H */
