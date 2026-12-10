/* Win32 layered/child splash overlay controller (`NvWinSplashOverlay`) bridging `NvSplashWinHost`
 * to a parent Win32 `HWND` with `WM_TIMER` + `QueryPerformanceCounter` animation,
 * `SPI_GETCLIENTAREAANIMATION` reduced-motion respect, and DIP-scaled `metrics()`. */
#ifndef NV_SPLASH_WIN_OVERLAY_H
#define NV_SPLASH_WIN_OVERLAY_H

#include <nv/splash/windows/core.h>

#include <stdint.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvWinSplashOverlay NvWinSplashOverlay;

typedef struct NvWinSplashOverlayConfig {
  uint32_t background_rgba;
  uint32_t dark_background_rgba;
  uint32_t image_width_dp;
  uint8_t hold_manual;
  uint8_t dark_mode;
#if defined(_WIN32)
  HBITMAP icon_bitmap;
#else
  void* icon_bitmap;
#endif
  int32_t icon_pixel_width;
  int32_t icon_pixel_height;
} NvWinSplashOverlayConfig;

#if defined(_WIN32)
NvWinSplashOverlay* nv_win_splash_overlay_create(
    NvSplashWinHost* core, HWND parent_hwnd, const NvWinSplashOverlayConfig* config);
#else
NvWinSplashOverlay* nv_win_splash_overlay_create(
    NvSplashWinHost* core, void* parent_hwnd, const NvWinSplashOverlayConfig* config);
#endif

void nv_win_splash_overlay_destroy(NvWinSplashOverlay* overlay);
void nv_win_splash_overlay_sync_bounds(NvWinSplashOverlay* overlay);
void nv_win_splash_overlay_dismiss_immediately(NvWinSplashOverlay* overlay);

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_WIN_OVERLAY_H */
