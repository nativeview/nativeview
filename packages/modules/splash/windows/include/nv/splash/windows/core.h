/* Canonical Windows C11 core for `splash`.
 * Uses `SRWLOCK` + `CONDITION_VARIABLE`, overflow-safe `QueryPerformanceCounter`, and
 * `SPI_GETCLIENTAREAANIMATION` on `_WIN32`, with portable POSIX mutex/condvar/clock fallback
 * for macOS/Linux ASan/UBSan host tests. */
#ifndef NV_SPLASH_WIN_CORE_H
#define NV_SPLASH_WIN_CORE_H

#include <nv/splash/state_machine.h>

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifdef NV_SPLASH_WIN_RUST_BUILD
#define nv_splash_win_is_supported nv_splash_win_rs_is_supported
#define nv_splash_win_create nv_splash_win_rs_create
#define nv_splash_win_destroy nv_splash_win_rs_destroy
#define nv_splash_win_set_presenter nv_splash_win_rs_set_presenter
#define nv_splash_win_set_clock nv_splash_win_rs_set_clock
#define nv_splash_win_configure nv_splash_win_rs_configure
#define nv_splash_win_set_reduced_motion nv_splash_win_rs_set_reduced_motion
#define nv_splash_win_refresh_reduced_motion nv_splash_win_rs_refresh_reduced_motion
#define nv_splash_win_set_viewport nv_splash_win_rs_set_viewport
#define nv_splash_win_set_icon_rect nv_splash_win_rs_set_icon_rect
#define nv_splash_win_set_geometry nv_splash_win_rs_set_geometry
#define nv_splash_win_on_first_frame nv_splash_win_rs_on_first_frame
#define nv_splash_win_prevent_auto_hide nv_splash_win_rs_prevent_auto_hide
#define nv_splash_win_hide nv_splash_win_rs_hide
#define nv_splash_win_tick nv_splash_win_rs_tick
#define nv_splash_win_complete_hide nv_splash_win_rs_complete_hide
#define nv_splash_win_state nv_splash_win_rs_state
#define nv_splash_win_metrics nv_splash_win_rs_metrics
#define nv_splash_win_px_to_dip nv_splash_win_rs_px_to_dip
#endif

typedef struct NvSplashWinHost NvSplashWinHost;

typedef uint64_t (*NvSplashWinClockFn)(void* ctx);

/* Optional UI presenter callbacks implemented by Win32 overlay host or test harnesses.
 * Always invoked OUTSIDE the internal lock under an active-callback barrier:
 * calling `nv_splash_win_set_presenter(host, NULL)` blocks until every in-flight callback
 * returns (zero UAF on overlay teardown). Win32 overlays MUST marshal UI work via
 * `PostMessageW` and push DIP geometry via `nv_splash_win_set_geometry`. */
typedef struct NvSplashWinPresenter {
  void* user_data;
  void (*on_hide_start)(void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
  void (*on_hide_complete)(void* user_data);
  /* Optional same-thread/headless hook; Win32 overlays leave this NULL and push cached geometry. */
  int (*on_query_metrics)(void* user_data, NvSplashMetricsData* out_metrics);
} NvSplashWinPresenter;

/* Returns 1 when `splash` is supported on this Windows host, else 0. */
uint8_t nv_splash_win_is_supported(void);

NvSplashWinHost* nv_splash_win_create(void);
void nv_splash_win_destroy(NvSplashWinHost* host);

/* Replaces or clears the presenter. Blocks until any in-flight callback referencing the
 * previous presenter returns (safe from re-entrant callbacks on the same thread). */
void nv_splash_win_set_presenter(NvSplashWinHost* host, const NvSplashWinPresenter* presenter);
void nv_splash_win_set_clock(NvSplashWinHost* host, NvSplashWinClockFn clock_fn, void* clock_ctx);

int32_t nv_splash_win_configure(
    NvSplashWinHost* host,
    uint32_t background_rgba,
    uint32_t dark_background_rgba,
    uint32_t image_width_dp,
    uint8_t hold_manual);
void nv_splash_win_set_reduced_motion(NvSplashWinHost* host, uint8_t reduced_motion);
/* Queries `SPI_GETCLIENTAREAANIMATION` on `_WIN32` and updates `reduced_motion`. */
uint8_t nv_splash_win_refresh_reduced_motion(NvSplashWinHost* host);
int32_t nv_splash_win_set_viewport(NvSplashWinHost* host, float width, float height);
int32_t nv_splash_win_set_icon_rect(
    NvSplashWinHost* host,
    uint8_t has_icon_rect,
    float x,
    float y,
    float width,
    float height);
/* Atomically updates cached viewport + icon DIP geometry from the UI thread so `metrics()`
 * can be queried safely from any thread without touching Win32 HWNDs off-thread. */
int32_t nv_splash_win_set_geometry(
    NvSplashWinHost* host,
    float viewport_width,
    float viewport_height,
    uint8_t has_icon_rect,
    float icon_x,
    float icon_y,
    float icon_width,
    float icon_height);

uint8_t nv_splash_win_on_first_frame(NvSplashWinHost* host);
int32_t nv_splash_win_prevent_auto_hide(NvSplashWinHost* host);
int32_t nv_splash_win_hide(
    NvSplashWinHost* host, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
int32_t nv_splash_win_tick(NvSplashWinHost* host, NvSplashExitSample* out_sample);
uint8_t nv_splash_win_complete_hide(NvSplashWinHost* host);
int32_t nv_splash_win_state(NvSplashWinHost* host, uint8_t* out_state);
int32_t nv_splash_win_metrics(NvSplashWinHost* host, NvSplashMetricsData* out_metrics);

/* Converts physical Win32 pixels to logical DIPs (`px * 96.0 / dpi`, guarding `dpi == 0`). */
float nv_splash_win_px_to_dip(int32_t px, uint32_t dpi);

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_WIN_CORE_H */
