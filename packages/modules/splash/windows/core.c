#if !defined(_WIN32)
#if !defined(_POSIX_C_SOURCE) || _POSIX_C_SOURCE < 200809L
#undef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif
#endif

#include <nv/splash/windows/core.h>

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <pthread.h>
#include <time.h>
#endif

struct NvSplashWinHost {
#if defined(_WIN32)
  SRWLOCK lock;
#else
  pthread_mutex_t lock;
#endif
  NvSplashStateMachine sm;
  NvSplashWinPresenter presenter;
  NvSplashWinClockFn clock_fn;
  void* clock_ctx;
};

static void nv_splash_win_lock(NvSplashWinHost* host) {
#if defined(_WIN32)
  AcquireSRWLockExclusive(&host->lock);
#else
  pthread_mutex_lock(&host->lock);
#endif
}

static void nv_splash_win_unlock(NvSplashWinHost* host) {
#if defined(_WIN32)
  ReleaseSRWLockExclusive(&host->lock);
#else
  pthread_mutex_unlock(&host->lock);
#endif
}

static uint64_t nv_splash_win_default_now_ms(void* ctx) {
  (void)ctx;
#if defined(_WIN32)
  LARGE_INTEGER freq;
  LARGE_INTEGER counter;
  if (QueryPerformanceFrequency(&freq) && freq.QuadPart > 0 && QueryPerformanceCounter(&counter)) {
    return (uint64_t)((counter.QuadPart * 1000LL) / freq.QuadPart);
  }
  return (uint64_t)GetTickCount64();
#else
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
    return 0u;
  }
  return (uint64_t)ts.tv_sec * 1000u + (uint64_t)(ts.tv_nsec / 1000000L);
#endif
}

static uint64_t nv_splash_win_now_ms_locked(const NvSplashWinHost* host) {
  if (host->clock_fn != NULL) {
    return host->clock_fn(host->clock_ctx);
  }
  return nv_splash_win_default_now_ms(NULL);
}

static uint8_t nv_splash_win_query_os_reduced_motion(void) {
#if defined(_WIN32)
  BOOL anim_enabled = TRUE;
  if (SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0u, &anim_enabled, 0u)) {
    return anim_enabled ? 0u : 1u;
  }
  return 0u;
#else
  return 0u;
#endif
}

uint8_t nv_splash_win_is_supported(void) {
  return 1u;
}

float nv_splash_win_px_to_dip(int32_t px, uint32_t dpi) {
  const uint32_t eff_dpi = (dpi == 0u) ? 96u : dpi;
  return (float)(((double)px * 96.0) / (double)eff_dpi);
}

NvSplashWinHost* nv_splash_win_create(void) {
  NvSplashWinHost* host = (NvSplashWinHost*)calloc(1u, sizeof(NvSplashWinHost));
  if (host == NULL) return NULL;
#if defined(_WIN32)
  InitializeSRWLock(&host->lock);
#else
  if (pthread_mutex_init(&host->lock, NULL) != 0) {
    free(host);
    return NULL;
  }
#endif
  nv_splash_sm_init(&host->sm);
  nv_splash_sm_set_reduced_motion(&host->sm, nv_splash_win_query_os_reduced_motion());
  return host;
}

void nv_splash_win_destroy(NvSplashWinHost* host) {
  if (host == NULL) return;
#if !defined(_WIN32)
  pthread_mutex_destroy(&host->lock);
#endif
  free(host);
}

void nv_splash_win_set_presenter(NvSplashWinHost* host, const NvSplashWinPresenter* presenter) {
  if (host == NULL) return;
  nv_splash_win_lock(host);
  if (presenter != NULL) {
    host->presenter = *presenter;
  } else {
    memset(&host->presenter, 0, sizeof(host->presenter));
  }
  nv_splash_win_unlock(host);
}

void nv_splash_win_set_clock(NvSplashWinHost* host, NvSplashWinClockFn clock_fn, void* clock_ctx) {
  if (host == NULL) return;
  nv_splash_win_lock(host);
  host->clock_fn = clock_fn;
  host->clock_ctx = clock_ctx;
  nv_splash_win_unlock(host);
}

int32_t nv_splash_win_configure(
    NvSplashWinHost* host,
    uint32_t background_rgba,
    uint32_t dark_background_rgba,
    uint32_t image_width_dp,
    uint8_t hold_manual) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  nv_splash_win_lock(host);
  const int32_t rc = nv_splash_sm_configure(
      &host->sm, background_rgba, dark_background_rgba, image_width_dp, hold_manual);
  nv_splash_win_unlock(host);
  return rc;
}

void nv_splash_win_set_reduced_motion(NvSplashWinHost* host, uint8_t reduced_motion) {
  if (host == NULL) return;
  nv_splash_win_lock(host);
  nv_splash_sm_set_reduced_motion(&host->sm, reduced_motion);
  nv_splash_win_unlock(host);
}

uint8_t nv_splash_win_refresh_reduced_motion(NvSplashWinHost* host) {
  const uint8_t reduced = nv_splash_win_query_os_reduced_motion();
  if (host != NULL) {
    nv_splash_win_set_reduced_motion(host, reduced);
  }
  return reduced;
}

int32_t nv_splash_win_set_viewport(NvSplashWinHost* host, float width, float height) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  nv_splash_win_lock(host);
  const int32_t rc = nv_splash_sm_set_viewport(&host->sm, width, height);
  nv_splash_win_unlock(host);
  return rc;
}

int32_t nv_splash_win_set_icon_rect(
    NvSplashWinHost* host,
    uint8_t has_icon_rect,
    float x,
    float y,
    float width,
    float height) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  nv_splash_win_lock(host);
  const int32_t rc = nv_splash_sm_set_icon_rect(&host->sm, has_icon_rect, x, y, width, height);
  nv_splash_win_unlock(host);
  return rc;
}

uint8_t nv_splash_win_on_first_frame(NvSplashWinHost* host) {
  if (host == NULL) return 0u;
  NvSplashWinPresenter presenter;
  nv_splash_win_lock(host);
  const uint8_t hid = nv_splash_sm_on_first_frame(&host->sm);
  presenter = host->presenter;
  nv_splash_win_unlock(host);

  if (hid != 0u && presenter.on_hide_complete != NULL) {
    presenter.on_hide_complete(presenter.user_data);
  }
  return hid;
}

int32_t nv_splash_win_prevent_auto_hide(NvSplashWinHost* host) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  nv_splash_win_lock(host);
  nv_splash_sm_prevent_auto_hide(&host->sm);
  nv_splash_win_unlock(host);
  return NV_SPLASH_OK;
}

int32_t nv_splash_win_hide(
    NvSplashWinHost* host, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashWinPresenter presenter;
  uint8_t needs_anim = 0u;
  uint8_t immediate_hidden = 0u;

  nv_splash_win_lock(host);
  const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
  const int32_t rc = nv_splash_sm_begin_hide(
      &host->sm, kind, duration_ms, scale_x1000, now_ms, &needs_anim, &immediate_hidden);
  presenter = host->presenter;
  nv_splash_win_unlock(host);

  if (rc != NV_SPLASH_OK) return rc;

  if (needs_anim != 0u && presenter.on_hide_start != NULL) {
    presenter.on_hide_start(presenter.user_data, kind, duration_ms, scale_x1000);
  } else if (immediate_hidden != 0u && presenter.on_hide_complete != NULL) {
    presenter.on_hide_complete(presenter.user_data);
  }
  return NV_SPLASH_OK;
}

int32_t nv_splash_win_tick(NvSplashWinHost* host, NvSplashExitSample* out_sample) {
  if (host == NULL || out_sample == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashWinPresenter presenter;
  uint8_t just_completed = 0u;

  nv_splash_win_lock(host);
  const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
  *out_sample = nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  presenter = host->presenter;
  nv_splash_win_unlock(host);

  if (just_completed != 0u && presenter.on_hide_complete != NULL) {
    presenter.on_hide_complete(presenter.user_data);
  }
  return NV_SPLASH_OK;
}

uint8_t nv_splash_win_complete_hide(NvSplashWinHost* host) {
  if (host == NULL) return 0u;

  NvSplashWinPresenter presenter;
  nv_splash_win_lock(host);
  const uint8_t completed = nv_splash_sm_complete_hide(&host->sm);
  presenter = host->presenter;
  nv_splash_win_unlock(host);

  if (completed != 0u && presenter.on_hide_complete != NULL) {
    presenter.on_hide_complete(presenter.user_data);
  }
  return completed;
}

int32_t nv_splash_win_state(NvSplashWinHost* host, uint8_t* out_state) {
  if (host == NULL || out_state == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashWinPresenter presenter;
  uint8_t just_completed = 0u;

  nv_splash_win_lock(host);
  if (host->sm.state == NV_SPLASH_STATE_HIDING) {
    const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
    (void)nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  }
  *out_state = host->sm.state;
  presenter = host->presenter;
  nv_splash_win_unlock(host);

  if (just_completed != 0u && presenter.on_hide_complete != NULL) {
    presenter.on_hide_complete(presenter.user_data);
  }
  return NV_SPLASH_OK;
}

int32_t nv_splash_win_metrics(NvSplashWinHost* host, NvSplashMetricsData* out_metrics) {
  if (host == NULL || out_metrics == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashWinPresenter presenter;
  uint8_t just_completed = 0u;
  uint8_t state_snapshot = NV_SPLASH_STATE_HIDDEN;
  NvSplashMetricsData fallback;
  memset(&fallback, 0, sizeof(fallback));

  nv_splash_win_lock(host);
  if (host->sm.state == NV_SPLASH_STATE_HIDING) {
    const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
    (void)nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  }
  state_snapshot = host->sm.state;
  const int32_t fallback_rc = nv_splash_sm_metrics(&host->sm, &fallback);
  presenter = host->presenter;
  nv_splash_win_unlock(host);

  if (just_completed != 0u && presenter.on_hide_complete != NULL) {
    presenter.on_hide_complete(presenter.user_data);
  }

  if (presenter.on_query_metrics != NULL) {
    NvSplashMetricsData live;
    memset(&live, 0, sizeof(live));
    if (presenter.on_query_metrics(presenter.user_data, &live) != 0) {
      live.visible = (state_snapshot != NV_SPLASH_STATE_HIDDEN) ? 1u : 0u;
      if (!nv_splash_is_valid_metrics(
              live.icon_x,
              live.icon_y,
              live.icon_width,
              live.icon_height,
              live.viewport_width,
              live.viewport_height)) {
        return NV_SPLASH_INVALID_ARG;
      }
      *out_metrics = live;
      return NV_SPLASH_OK;
    }
  }

  if (fallback_rc != NV_SPLASH_OK) return fallback_rc;
  *out_metrics = fallback;
  return NV_SPLASH_OK;
}
