/* Canonical Linux C11 core for `splash` (zero GTK or Qt UI toolkit dependency).
 * Shared by GTK4 (`gtk/`), Qt 6 (`qt/`), headless Linux hosts, and Cargo (`build.rs`). */
#ifndef NV_SPLASH_LINUX_CORE_H
#define NV_SPLASH_LINUX_CORE_H

#include <nv/splash/state_machine.h>

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifdef NV_SPLASH_LINUX_RUST_BUILD
#define nv_splash_linux_is_supported nv_splash_linux_rs_is_supported
#define nv_splash_linux_create nv_splash_linux_rs_create
#define nv_splash_linux_destroy nv_splash_linux_rs_destroy
#define nv_splash_linux_set_presenter nv_splash_linux_rs_set_presenter
#define nv_splash_linux_set_clock nv_splash_linux_rs_set_clock
#define nv_splash_linux_configure nv_splash_linux_rs_configure
#define nv_splash_linux_set_reduced_motion nv_splash_linux_rs_set_reduced_motion
#define nv_splash_linux_set_viewport nv_splash_linux_rs_set_viewport
#define nv_splash_linux_set_icon_rect nv_splash_linux_rs_set_icon_rect
#define nv_splash_linux_set_geometry nv_splash_linux_rs_set_geometry
#define nv_splash_linux_on_first_frame nv_splash_linux_rs_on_first_frame
#define nv_splash_linux_prevent_auto_hide nv_splash_linux_rs_prevent_auto_hide
#define nv_splash_linux_hide nv_splash_linux_rs_hide
#define nv_splash_linux_tick nv_splash_linux_rs_tick
#define nv_splash_linux_complete_hide nv_splash_linux_rs_complete_hide
#define nv_splash_linux_state nv_splash_linux_rs_state
#define nv_splash_linux_metrics nv_splash_linux_rs_metrics
#endif

typedef struct NvSplashLinuxHost NvSplashLinuxHost;

typedef uint64_t (*NvSplashLinuxClockFn)(void* ctx);

/* Optional UI presenter callbacks implemented by GTK4, Qt 6, or test harnesses.
 * Always invoked OUTSIDE the internal mutex under an active-callback barrier:
 * calling `nv_splash_linux_set_presenter(host, NULL)` blocks until every in-flight
 * callback returns (guaranteeing zero UAF on presenter destruction).
 * UI toolkit adapters MUST marshal UI work onto the toolkit main thread inside these
 * callbacks and push geometry via `nv_splash_linux_set_geometry` instead of calling
 * toolkit APIs off-thread in `on_query_metrics`. */
typedef struct NvSplashLinuxPresenter {
  void* user_data;
  void (*on_hide_start)(void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
  void (*on_hide_complete)(void* user_data);
  /* Optional same-thread/headless hook; UI toolkits leave this NULL and push cached geometry. */
  int (*on_query_metrics)(void* user_data, NvSplashMetricsData* out_metrics);
} NvSplashLinuxPresenter;

/* Returns 1 when `splash` is supported on this Linux host, else 0. */
uint8_t nv_splash_linux_is_supported(void);

NvSplashLinuxHost* nv_splash_linux_create(void);
void nv_splash_linux_destroy(NvSplashLinuxHost* host);

/* Replaces or clears the presenter. Blocks until any in-flight callback referencing the
 * previous presenter finishes (safe from re-entrant callbacks on the same thread). */
void nv_splash_linux_set_presenter(
    NvSplashLinuxHost* host, const NvSplashLinuxPresenter* presenter);
void nv_splash_linux_set_clock(
    NvSplashLinuxHost* host, NvSplashLinuxClockFn clock_fn, void* clock_ctx);

int32_t nv_splash_linux_configure(
    NvSplashLinuxHost* host,
    uint32_t background_rgba,
    uint32_t dark_background_rgba,
    uint32_t image_width_dp,
    uint8_t hold_manual);
void nv_splash_linux_set_reduced_motion(NvSplashLinuxHost* host, uint8_t reduced_motion);
int32_t nv_splash_linux_set_viewport(NvSplashLinuxHost* host, float width, float height);
int32_t nv_splash_linux_set_icon_rect(
    NvSplashLinuxHost* host,
    uint8_t has_icon_rect,
    float x,
    float y,
    float width,
    float height);
/* Atomically updates cached viewport + icon geometry from the UI thread so `metrics()`
 * can be queried safely from any thread without touching GTK/Qt widgets off-thread. */
int32_t nv_splash_linux_set_geometry(
    NvSplashLinuxHost* host,
    float viewport_width,
    float viewport_height,
    uint8_t has_icon_rect,
    float icon_x,
    float icon_y,
    float icon_width,
    float icon_height);

/* Notifies the core that the first app frame rendered; fires `on_hide_complete` if auto-hidden. */
uint8_t nv_splash_linux_on_first_frame(NvSplashLinuxHost* host);

int32_t nv_splash_linux_prevent_auto_hide(NvSplashLinuxHost* host);
int32_t nv_splash_linux_hide(
    NvSplashLinuxHost* host, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);

/* Samples and advances any in-flight exit animation at current monotonic time. */
int32_t nv_splash_linux_tick(NvSplashLinuxHost* host, NvSplashExitSample* out_sample);

/* Marks an in-flight animated hide finished (`Hiding -> Hidden`) and fires `on_hide_complete`. */
uint8_t nv_splash_linux_complete_hide(NvSplashLinuxHost* host);

int32_t nv_splash_linux_state(NvSplashLinuxHost* host, uint8_t* out_state);
int32_t nv_splash_linux_metrics(NvSplashLinuxHost* host, NvSplashMetricsData* out_metrics);

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_LINUX_CORE_H */
