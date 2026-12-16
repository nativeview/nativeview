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
  CONDITION_VARIABLE presenter_idle_cv;
#else
  pthread_mutex_t lock;
  pthread_cond_t presenter_idle_cv;
#endif
  uint32_t presenter_in_flight;
  uint8_t presenter_detaching;
  NvSplashStateMachine sm;
  NvSplashWinPresenter presenter;
  NvSplashWinClockFn clock_fn;
  void* clock_ctx;
};

#if defined(_MSC_VER)
#define NV_SPLASH_TLS __declspec(thread)
#else
#define NV_SPLASH_TLS _Thread_local
#endif

static NV_SPLASH_TLS NvSplashWinHost* tls_win_cb_host = NULL;
static NV_SPLASH_TLS uint32_t tls_win_cb_depth = 0u;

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

static void nv_splash_win_wait_idle_locked(NvSplashWinHost* host) {
#if defined(_WIN32)
  (void)SleepConditionVariableSRW(&host->presenter_idle_cv, &host->lock, INFINITE, 0u);
#else
  pthread_cond_wait(&host->presenter_idle_cv, &host->lock);
#endif
}

static void nv_splash_win_wake_idle_locked(NvSplashWinHost* host) {
#if defined(_WIN32)
  WakeAllConditionVariable(&host->presenter_idle_cv);
#else
  pthread_cond_broadcast(&host->presenter_idle_cv);
#endif
}

static uint64_t nv_splash_win_default_now_ms(void* ctx) {
  (void)ctx;
#if defined(_WIN32)
  LARGE_INTEGER freq;
  LARGE_INTEGER counter;
  if (QueryPerformanceFrequency(&freq) && freq.QuadPart > 0 &&
      QueryPerformanceCounter(&counter) && counter.QuadPart >= 0) {
    const uint64_t q = (uint64_t)counter.QuadPart;
    const uint64_t f = (uint64_t)freq.QuadPart;
    return (q / f) * 1000u + ((q % f) * 1000u) / f;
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

static int nv_splash_win_acquire_presenter_locked(
    NvSplashWinHost* host, NvSplashWinPresenter* out_presenter) {
  if (host->presenter_detaching != 0u) {
    memset(out_presenter, 0, sizeof(*out_presenter));
    return 0;
  }
  if (host->presenter.on_hide_start == NULL && host->presenter.on_hide_complete == NULL &&
      host->presenter.on_query_metrics == NULL) {
    memset(out_presenter, 0, sizeof(*out_presenter));
    return 0;
  }
  *out_presenter = host->presenter;
  host->presenter_in_flight += 1u;
  return 1;
}

static void nv_splash_win_release_presenter_cb(NvSplashWinHost* host) {
  nv_splash_win_lock(host);
  if (host->presenter_in_flight > 0u) {
    host->presenter_in_flight -= 1u;
  }
  if (host->presenter_in_flight == 0u) {
    nv_splash_win_wake_idle_locked(host);
  }
  nv_splash_win_unlock(host);
}

static void nv_splash_win_invoke_hide_start(
    NvSplashWinHost* host,
    const NvSplashWinPresenter* presenter,
    uint8_t kind,
    uint32_t duration_ms,
    uint32_t scale_x1000) {
  if (presenter->on_hide_start != NULL) {
    NvSplashWinHost* prev_host = tls_win_cb_host;
    uint32_t prev_depth = tls_win_cb_depth;
    tls_win_cb_host = host;
    tls_win_cb_depth = (prev_host == host) ? (prev_depth + 1u) : 1u;
    presenter->on_hide_start(presenter->user_data, kind, duration_ms, scale_x1000);
    tls_win_cb_host = prev_host;
    tls_win_cb_depth = prev_depth;
  }
  nv_splash_win_release_presenter_cb(host);
}

static void nv_splash_win_invoke_hide_complete(
    NvSplashWinHost* host, const NvSplashWinPresenter* presenter) {
  if (presenter->on_hide_complete != NULL) {
    NvSplashWinHost* prev_host = tls_win_cb_host;
    uint32_t prev_depth = tls_win_cb_depth;
    tls_win_cb_host = host;
    tls_win_cb_depth = (prev_host == host) ? (prev_depth + 1u) : 1u;
    presenter->on_hide_complete(presenter->user_data);
    tls_win_cb_host = prev_host;
    tls_win_cb_depth = prev_depth;
  }
  nv_splash_win_release_presenter_cb(host);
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
  InitializeConditionVariable(&host->presenter_idle_cv);
#else
  if (pthread_mutex_init(&host->lock, NULL) != 0) {
    free(host);
    return NULL;
  }
  if (pthread_cond_init(&host->presenter_idle_cv, NULL) != 0) {
    pthread_mutex_destroy(&host->lock);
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
  nv_splash_win_set_presenter(host, NULL);
#if !defined(_WIN32)
  pthread_cond_destroy(&host->presenter_idle_cv);
  pthread_mutex_destroy(&host->lock);
#endif
  free(host);
}

void nv_splash_win_set_presenter(NvSplashWinHost* host, const NvSplashWinPresenter* presenter) {
  if (host == NULL) return;
  const uint32_t own_depth = (tls_win_cb_host == host) ? tls_win_cb_depth : 0u;
  nv_splash_win_lock(host);
  host->presenter_detaching = 1u;
  memset(&host->presenter, 0, sizeof(host->presenter));
  while (host->presenter_in_flight > own_depth) {
    nv_splash_win_wait_idle_locked(host);
  }
  if (presenter != NULL) {
    host->presenter = *presenter;
  }
  host->presenter_detaching = 0u;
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

int32_t nv_splash_win_set_geometry(
    NvSplashWinHost* host,
    float viewport_width,
    float viewport_height,
    uint8_t has_icon_rect,
    float icon_x,
    float icon_y,
    float icon_width,
    float icon_height) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  nv_splash_win_lock(host);
  const int32_t rc = nv_splash_sm_set_geometry(
      &host->sm,
      viewport_width,
      viewport_height,
      has_icon_rect,
      icon_x,
      icon_y,
      icon_width,
      icon_height);
  nv_splash_win_unlock(host);
  return rc;
}

uint8_t nv_splash_win_on_first_frame(NvSplashWinHost* host) {
  if (host == NULL) return 0u;
  NvSplashWinPresenter presenter;
  int pinned = 0;

  nv_splash_win_lock(host);
  const uint8_t hid = nv_splash_sm_on_first_frame(&host->sm);
  if (hid != 0u) {
    pinned = nv_splash_win_acquire_presenter_locked(host, &presenter);
  }
  nv_splash_win_unlock(host);

  if (pinned) {
    nv_splash_win_invoke_hide_complete(host, &presenter);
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
  uint8_t effective_kind = kind;
  uint32_t effective_scale_x1000 = scale_x1000;
  int pinned = 0;

  nv_splash_win_lock(host);
  const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
  const int32_t rc = nv_splash_sm_begin_hide(
      &host->sm, kind, duration_ms, scale_x1000, now_ms, &needs_anim, &immediate_hidden);
  if (rc == NV_SPLASH_OK && (needs_anim != 0u || immediate_hidden != 0u)) {
    effective_kind = host->sm.exit_kind;
    effective_scale_x1000 = host->sm.exit_scale_x1000;
    pinned = nv_splash_win_acquire_presenter_locked(host, &presenter);
  }
  nv_splash_win_unlock(host);

  if (rc != NV_SPLASH_OK) return rc;

  if (pinned) {
    if (needs_anim != 0u) {
      nv_splash_win_invoke_hide_start(
          host, &presenter, effective_kind, duration_ms, effective_scale_x1000);
    } else if (immediate_hidden != 0u) {
      nv_splash_win_invoke_hide_complete(host, &presenter);
    } else {
      nv_splash_win_release_presenter_cb(host);
    }
  }
  return NV_SPLASH_OK;
}

int32_t nv_splash_win_tick(NvSplashWinHost* host, NvSplashExitSample* out_sample) {
  if (host == NULL || out_sample == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashWinPresenter presenter;
  uint8_t just_completed = 0u;
  int pinned = 0;

  nv_splash_win_lock(host);
  const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
  *out_sample = nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  if (just_completed != 0u) {
    pinned = nv_splash_win_acquire_presenter_locked(host, &presenter);
  }
  nv_splash_win_unlock(host);

  if (pinned) {
    nv_splash_win_invoke_hide_complete(host, &presenter);
  }
  return NV_SPLASH_OK;
}

uint8_t nv_splash_win_complete_hide(NvSplashWinHost* host) {
  if (host == NULL) return 0u;

  NvSplashWinPresenter presenter;
  int pinned = 0;

  nv_splash_win_lock(host);
  const uint8_t completed = nv_splash_sm_complete_hide(&host->sm);
  if (completed != 0u) {
    pinned = nv_splash_win_acquire_presenter_locked(host, &presenter);
  }
  nv_splash_win_unlock(host);

  if (pinned) {
    nv_splash_win_invoke_hide_complete(host, &presenter);
  }
  return completed;
}

int32_t nv_splash_win_state(NvSplashWinHost* host, uint8_t* out_state) {
  if (host == NULL || out_state == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashWinPresenter presenter;
  uint8_t just_completed = 0u;
  int pinned = 0;

  nv_splash_win_lock(host);
  if (host->sm.state == NV_SPLASH_STATE_HIDING) {
    const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
    (void)nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  }
  *out_state = host->sm.state;
  if (just_completed != 0u) {
    pinned = nv_splash_win_acquire_presenter_locked(host, &presenter);
  }
  nv_splash_win_unlock(host);

  if (pinned) {
    nv_splash_win_invoke_hide_complete(host, &presenter);
  }
  return NV_SPLASH_OK;
}

int32_t nv_splash_win_metrics(NvSplashWinHost* host, NvSplashMetricsData* out_metrics) {
  if (host == NULL || out_metrics == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashWinPresenter presenter = {0};
  uint8_t just_completed = 0u;
  uint8_t state_snapshot = NV_SPLASH_STATE_HIDDEN;
  NvSplashMetricsData fallback;
  memset(&fallback, 0, sizeof(fallback));
  int pinned = 0;

  nv_splash_win_lock(host);
  if (host->sm.state == NV_SPLASH_STATE_HIDING) {
    const uint64_t now_ms = nv_splash_win_now_ms_locked(host);
    (void)nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  }
  state_snapshot = host->sm.state;
  const int32_t fallback_rc = nv_splash_sm_metrics(&host->sm, &fallback);
  if (just_completed != 0u || host->presenter.on_query_metrics != NULL) {
    pinned = nv_splash_win_acquire_presenter_locked(host, &presenter);
  }
  nv_splash_win_unlock(host);

  int32_t result_rc = fallback_rc;
  NvSplashMetricsData result = fallback;

  if (pinned) {
    NvSplashWinHost* prev_host = tls_win_cb_host;
    uint32_t prev_depth = tls_win_cb_depth;
    tls_win_cb_host = host;
    tls_win_cb_depth = (prev_host == host) ? (prev_depth + 1u) : 1u;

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
          result_rc = NV_SPLASH_INVALID_ARG;
        } else {
          result = live;
          result_rc = NV_SPLASH_OK;
        }
      }
    }

    tls_win_cb_host = prev_host;
    tls_win_cb_depth = prev_depth;
    nv_splash_win_release_presenter_cb(host);
  }

  if (result_rc != NV_SPLASH_OK) return result_rc;
  *out_metrics = result;
  return NV_SPLASH_OK;
}
