/* Splash UI presenter callbacks and the presenter slot shared by the desktop C11 splash cores
 * (Linux, Windows). Callbacks run OUTSIDE the host's mutex under an active-callback barrier:
 * replacing or clearing the presenter blocks until every in-flight callback returns, so a
 * presenter is never used after its owner tore it down. UI adapters (GTK4, Qt 6, Win32)
 * marshal UI work onto their main thread and push geometry instead of calling toolkit APIs from
 * `on_query_metrics`. */
#ifndef NV_SPLASH_PRESENTER_H
#define NV_SPLASH_PRESENTER_H

#include <nv/splash/state_machine.h>

#include <stdint.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvSplashPresenter {
  void* user_data;
  void (*on_hide_start)(void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
  void (*on_hide_complete)(void* user_data);
  /* Optional same-thread/headless hook; UI toolkits leave this NULL and push cached geometry. */
  int (*on_query_metrics)(void* user_data, NvSplashMetricsData* out_metrics);
} NvSplashPresenter;

/* The installed presenter and its in-flight barrier, guarded by the owning host's mutex. */
typedef struct NvSplashPresenterSlot {
  NvSplashPresenter presenter;
  uint32_t in_flight;
  uint8_t detaching;
} NvSplashPresenterSlot;

/* Snapshots the presenter into `out` and pins it (`in_flight`), unless it is being replaced or
 * has no callbacks. Returns 1 when pinned: the caller must release the pin after invoking. Call
 * with the host's mutex held. */
static inline int nv_splash_presenter_acquire_locked(
    NvSplashPresenterSlot* slot, NvSplashPresenter* out) {
  const NvSplashPresenter* p = &slot->presenter;
  if (slot->detaching != 0u ||
      (p->on_hide_start == NULL && p->on_hide_complete == NULL && p->on_query_metrics == NULL)) {
    memset(out, 0, sizeof(*out));
    return 0;
  }
  *out = *p;
  slot->in_flight += 1u;
  return 1;
}

/* Drops one pin; returns 1 when no callback is in flight any more (wake the waiters). Call with
 * the host's mutex held. */
static inline int nv_splash_presenter_release_locked(NvSplashPresenterSlot* slot) {
  if (slot->in_flight > 0u) slot->in_flight -= 1u;
  return slot->in_flight == 0u;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_PRESENTER_H */
