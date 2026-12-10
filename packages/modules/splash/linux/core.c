#if !defined(_POSIX_C_SOURCE) || _POSIX_C_SOURCE < 200809L
#undef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/splash/linux/core.h>

#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

struct NvSplashLinuxHost {
  pthread_mutex_t mu;
  pthread_cond_t presenter_idle_cv;
  uint32_t presenter_in_flight;
  uint8_t presenter_detaching;
  NvSplashStateMachine sm;
  NvSplashLinuxPresenter presenter;
  NvSplashLinuxClockFn clock_fn;
  void* clock_ctx;
};

/* Tracks same-thread re-entrant presenter callbacks so a callback calling `set_presenter`
 * does not self-deadlock on its own in-flight count. */
static _Thread_local NvSplashLinuxHost* tls_linux_cb_host = NULL;
static _Thread_local uint32_t tls_linux_cb_depth = 0u;

static uint64_t nv_splash_linux_default_now_ms(void* ctx) {
  (void)ctx;
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
    return 0u;
  }
  return (uint64_t)ts.tv_sec * 1000u + (uint64_t)(ts.tv_nsec / 1000000L);
}

static uint64_t nv_splash_linux_now_ms_locked(const NvSplashLinuxHost* host) {
  if (host->clock_fn != NULL) {
    return host->clock_fn(host->clock_ctx);
  }
  return nv_splash_linux_default_now_ms(NULL);
}

/* Snapshot presenter under lock and pin `presenter_in_flight` unless detaching.
 * Returns 1 if caller MUST call `nv_splash_linux_release_presenter_cb` after invoking. */
static int nv_splash_linux_acquire_presenter_locked(
    NvSplashLinuxHost* host, NvSplashLinuxPresenter* out_presenter) {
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

static void nv_splash_linux_release_presenter_cb(NvSplashLinuxHost* host) {
  pthread_mutex_lock(&host->mu);
  if (host->presenter_in_flight > 0u) {
    host->presenter_in_flight -= 1u;
  }
  if (host->presenter_in_flight == 0u) {
    pthread_cond_broadcast(&host->presenter_idle_cv);
  }
  pthread_mutex_unlock(&host->mu);
}

static void nv_splash_linux_invoke_hide_start(
    NvSplashLinuxHost* host,
    const NvSplashLinuxPresenter* presenter,
    uint8_t kind,
    uint32_t duration_ms,
    uint32_t scale_x1000) {
  if (presenter->on_hide_start != NULL) {
    NvSplashLinuxHost* prev_host = tls_linux_cb_host;
    uint32_t prev_depth = tls_linux_cb_depth;
    tls_linux_cb_host = host;
    tls_linux_cb_depth = (prev_host == host) ? (prev_depth + 1u) : 1u;
    presenter->on_hide_start(presenter->user_data, kind, duration_ms, scale_x1000);
    tls_linux_cb_host = prev_host;
    tls_linux_cb_depth = prev_depth;
  }
  nv_splash_linux_release_presenter_cb(host);
}

static void nv_splash_linux_invoke_hide_complete(
    NvSplashLinuxHost* host, const NvSplashLinuxPresenter* presenter) {
  if (presenter->on_hide_complete != NULL) {
    NvSplashLinuxHost* prev_host = tls_linux_cb_host;
    uint32_t prev_depth = tls_linux_cb_depth;
    tls_linux_cb_host = host;
    tls_linux_cb_depth = (prev_host == host) ? (prev_depth + 1u) : 1u;
    presenter->on_hide_complete(presenter->user_data);
    tls_linux_cb_host = prev_host;
    tls_linux_cb_depth = prev_depth;
  }
  nv_splash_linux_release_presenter_cb(host);
}

uint8_t nv_splash_linux_is_supported(void) {
  return 1u;
}

NvSplashLinuxHost* nv_splash_linux_create(void) {
  NvSplashLinuxHost* host = (NvSplashLinuxHost*)calloc(1u, sizeof(NvSplashLinuxHost));
  if (host == NULL) return NULL;
  if (pthread_mutex_init(&host->mu, NULL) != 0) {
    free(host);
    return NULL;
  }
  if (pthread_cond_init(&host->presenter_idle_cv, NULL) != 0) {
    pthread_mutex_destroy(&host->mu);
    free(host);
    return NULL;
  }
  nv_splash_sm_init(&host->sm);
  return host;
}

void nv_splash_linux_destroy(NvSplashLinuxHost* host) {
  if (host == NULL) return;
  nv_splash_linux_set_presenter(host, NULL);
  pthread_cond_destroy(&host->presenter_idle_cv);
  pthread_mutex_destroy(&host->mu);
  free(host);
}

void nv_splash_linux_set_presenter(
    NvSplashLinuxHost* host, const NvSplashLinuxPresenter* presenter) {
  if (host == NULL) return;
  const uint32_t own_depth = (tls_linux_cb_host == host) ? tls_linux_cb_depth : 0u;
  pthread_mutex_lock(&host->mu);
  host->presenter_detaching = 1u;
  memset(&host->presenter, 0, sizeof(host->presenter));
  while (host->presenter_in_flight > own_depth) {
    pthread_cond_wait(&host->presenter_idle_cv, &host->mu);
  }
  if (presenter != NULL) {
    host->presenter = *presenter;
  }
  host->presenter_detaching = 0u;
  pthread_mutex_unlock(&host->mu);
}

void nv_splash_linux_set_clock(
    NvSplashLinuxHost* host, NvSplashLinuxClockFn clock_fn, void* clock_ctx) {
  if (host == NULL) return;
  pthread_mutex_lock(&host->mu);
  host->clock_fn = clock_fn;
  host->clock_ctx = clock_ctx;
  pthread_mutex_unlock(&host->mu);
}

int32_t nv_splash_linux_configure(
    NvSplashLinuxHost* host,
    uint32_t background_rgba,
    uint32_t dark_background_rgba,
    uint32_t image_width_dp,
    uint8_t hold_manual) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  pthread_mutex_lock(&host->mu);
  const int32_t rc = nv_splash_sm_configure(
      &host->sm, background_rgba, dark_background_rgba, image_width_dp, hold_manual);
  pthread_mutex_unlock(&host->mu);
  return rc;
}

void nv_splash_linux_set_reduced_motion(NvSplashLinuxHost* host, uint8_t reduced_motion) {
  if (host == NULL) return;
  pthread_mutex_lock(&host->mu);
  nv_splash_sm_set_reduced_motion(&host->sm, reduced_motion);
  pthread_mutex_unlock(&host->mu);
}

int32_t nv_splash_linux_set_viewport(NvSplashLinuxHost* host, float width, float height) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  pthread_mutex_lock(&host->mu);
  const int32_t rc = nv_splash_sm_set_viewport(&host->sm, width, height);
  pthread_mutex_unlock(&host->mu);
  return rc;
}

int32_t nv_splash_linux_set_icon_rect(
    NvSplashLinuxHost* host,
    uint8_t has_icon_rect,
    float x,
    float y,
    float width,
    float height) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  pthread_mutex_lock(&host->mu);
  const int32_t rc = nv_splash_sm_set_icon_rect(&host->sm, has_icon_rect, x, y, width, height);
  pthread_mutex_unlock(&host->mu);
  return rc;
}

int32_t nv_splash_linux_set_geometry(
    NvSplashLinuxHost* host,
    float viewport_width,
    float viewport_height,
    uint8_t has_icon_rect,
    float icon_x,
    float icon_y,
    float icon_width,
    float icon_height) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  pthread_mutex_lock(&host->mu);
  const int32_t rc = nv_splash_sm_set_geometry(
      &host->sm,
      viewport_width,
      viewport_height,
      has_icon_rect,
      icon_x,
      icon_y,
      icon_width,
      icon_height);
  pthread_mutex_unlock(&host->mu);
  return rc;
}

uint8_t nv_splash_linux_on_first_frame(NvSplashLinuxHost* host) {
  if (host == NULL) return 0u;
  NvSplashLinuxPresenter presenter;
  int pinned = 0;

  pthread_mutex_lock(&host->mu);
  const uint8_t hid = nv_splash_sm_on_first_frame(&host->sm);
  if (hid != 0u) {
    pinned = nv_splash_linux_acquire_presenter_locked(host, &presenter);
  }
  pthread_mutex_unlock(&host->mu);

  if (pinned) {
    nv_splash_linux_invoke_hide_complete(host, &presenter);
  }
  return hid;
}

int32_t nv_splash_linux_prevent_auto_hide(NvSplashLinuxHost* host) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;
  pthread_mutex_lock(&host->mu);
  nv_splash_sm_prevent_auto_hide(&host->sm);
  pthread_mutex_unlock(&host->mu);
  return NV_SPLASH_OK;
}

int32_t nv_splash_linux_hide(
    NvSplashLinuxHost* host, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  if (host == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashLinuxPresenter presenter;
  uint8_t needs_anim = 0u;
  uint8_t immediate_hidden = 0u;
  uint8_t effective_kind = kind;
  uint32_t effective_scale_x1000 = scale_x1000;
  int pinned = 0;

  pthread_mutex_lock(&host->mu);
  const uint64_t now_ms = nv_splash_linux_now_ms_locked(host);
  const int32_t rc = nv_splash_sm_begin_hide(
      &host->sm, kind, duration_ms, scale_x1000, now_ms, &needs_anim, &immediate_hidden);
  if (rc == NV_SPLASH_OK && (needs_anim != 0u || immediate_hidden != 0u)) {
    effective_kind = host->sm.exit_kind;
    effective_scale_x1000 = host->sm.exit_scale_x1000;
    pinned = nv_splash_linux_acquire_presenter_locked(host, &presenter);
  }
  pthread_mutex_unlock(&host->mu);

  if (rc != NV_SPLASH_OK) return rc;

  if (pinned) {
    if (needs_anim != 0u) {
      nv_splash_linux_invoke_hide_start(
          host, &presenter, effective_kind, duration_ms, effective_scale_x1000);
    } else if (immediate_hidden != 0u) {
      nv_splash_linux_invoke_hide_complete(host, &presenter);
    } else {
      nv_splash_linux_release_presenter_cb(host);
    }
  }
  return NV_SPLASH_OK;
}

int32_t nv_splash_linux_tick(NvSplashLinuxHost* host, NvSplashExitSample* out_sample) {
  if (host == NULL || out_sample == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashLinuxPresenter presenter;
  uint8_t just_completed = 0u;
  int pinned = 0;

  pthread_mutex_lock(&host->mu);
  const uint64_t now_ms = nv_splash_linux_now_ms_locked(host);
  *out_sample = nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  if (just_completed != 0u) {
    pinned = nv_splash_linux_acquire_presenter_locked(host, &presenter);
  }
  pthread_mutex_unlock(&host->mu);

  if (pinned) {
    nv_splash_linux_invoke_hide_complete(host, &presenter);
  }
  return NV_SPLASH_OK;
}

uint8_t nv_splash_linux_complete_hide(NvSplashLinuxHost* host) {
  if (host == NULL) return 0u;

  NvSplashLinuxPresenter presenter;
  int pinned = 0;

  pthread_mutex_lock(&host->mu);
  const uint8_t completed = nv_splash_sm_complete_hide(&host->sm);
  if (completed != 0u) {
    pinned = nv_splash_linux_acquire_presenter_locked(host, &presenter);
  }
  pthread_mutex_unlock(&host->mu);

  if (pinned) {
    nv_splash_linux_invoke_hide_complete(host, &presenter);
  }
  return completed;
}

int32_t nv_splash_linux_state(NvSplashLinuxHost* host, uint8_t* out_state) {
  if (host == NULL || out_state == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashLinuxPresenter presenter;
  uint8_t just_completed = 0u;
  int pinned = 0;

  pthread_mutex_lock(&host->mu);
  if (host->sm.state == NV_SPLASH_STATE_HIDING) {
    const uint64_t now_ms = nv_splash_linux_now_ms_locked(host);
    (void)nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  }
  *out_state = host->sm.state;
  if (just_completed != 0u) {
    pinned = nv_splash_linux_acquire_presenter_locked(host, &presenter);
  }
  pthread_mutex_unlock(&host->mu);

  if (pinned) {
    nv_splash_linux_invoke_hide_complete(host, &presenter);
  }
  return NV_SPLASH_OK;
}

int32_t nv_splash_linux_metrics(NvSplashLinuxHost* host, NvSplashMetricsData* out_metrics) {
  if (host == NULL || out_metrics == NULL) return NV_SPLASH_INVALID_ARG;

  NvSplashLinuxPresenter presenter;
  uint8_t just_completed = 0u;
  uint8_t state_snapshot = NV_SPLASH_STATE_HIDDEN;
  NvSplashMetricsData fallback;
  memset(&fallback, 0, sizeof(fallback));
  int pinned = 0;

  pthread_mutex_lock(&host->mu);
  if (host->sm.state == NV_SPLASH_STATE_HIDING) {
    const uint64_t now_ms = nv_splash_linux_now_ms_locked(host);
    (void)nv_splash_sm_advance(&host->sm, now_ms, &just_completed);
  }
  state_snapshot = host->sm.state;
  const int32_t fallback_rc = nv_splash_sm_metrics(&host->sm, &fallback);
  if (just_completed != 0u || host->presenter.on_query_metrics != NULL) {
    pinned = nv_splash_linux_acquire_presenter_locked(host, &presenter);
  }
  pthread_mutex_unlock(&host->mu);

  int32_t result_rc = fallback_rc;
  NvSplashMetricsData result = fallback;

  if (pinned) {
    NvSplashLinuxHost* prev_host = tls_linux_cb_host;
    uint32_t prev_depth = tls_linux_cb_depth;
    tls_linux_cb_host = host;
    tls_linux_cb_depth = (prev_host == host) ? (prev_depth + 1u) : 1u;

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

    tls_linux_cb_host = prev_host;
    tls_linux_cb_depth = prev_depth;
    nv_splash_linux_release_presenter_cb(host);
  }

  if (result_rc != NV_SPLASH_OK) return result_rc;
  *out_metrics = result;
  return NV_SPLASH_OK;
}
