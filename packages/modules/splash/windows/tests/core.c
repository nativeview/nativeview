#include <nv/splash/windows/core.h>

#include <assert.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#if !defined(_WIN32)
#include <pthread.h>
#include <stdatomic.h>
#include <unistd.h>
#endif

typedef struct FakeClock {
  uint64_t now_ms;
} FakeClock;

static uint64_t fake_clock_now(void* ctx) {
  return ((const FakeClock*)ctx)->now_ms;
}

typedef struct WinPresenterCtx {
  NvSplashWinHost* host;
  int hide_start_calls;
  int hide_complete_calls;
  int query_metrics_calls;
  uint8_t last_kind;
  uint32_t last_scale_x1000;
  int complete_synchronously;
  NvSplashMetricsData live_metrics;
} WinPresenterCtx;

static void on_hide_start(
    void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  (void)duration_ms;
  WinPresenterCtx* p = (WinPresenterCtx*)user_data;
  p->hide_start_calls += 1;
  p->last_kind = kind;
  p->last_scale_x1000 = scale_x1000;

  /* Re-entrant read proves lock is released before presenter callbacks run. */
  uint8_t st = 0u;
  assert(nv_splash_win_state(p->host, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_HIDING);

  if (p->complete_synchronously) {
    assert(nv_splash_win_complete_hide(p->host) == 1u);
  }
}

static void on_hide_complete(void* user_data) {
  WinPresenterCtx* p = (WinPresenterCtx*)user_data;
  p->hide_complete_calls += 1;
}

static int on_query_metrics(void* user_data, NvSplashMetricsData* out_metrics) {
  WinPresenterCtx* p = (WinPresenterCtx*)user_data;
  p->query_metrics_calls += 1;
  *out_metrics = p->live_metrics;
  return 1;
}

static int approx_eq(float a, float b) {
  return fabsf(a - b) < 1e-4f;
}

#if !defined(_WIN32)
typedef struct WinStressTarget {
  atomic_uint magic;
  atomic_int in_callback;
} WinStressTarget;

static void win_stress_on_hide_start(
    void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  (void)kind;
  (void)duration_ms;
  (void)scale_x1000;
  WinStressTarget* t = (WinStressTarget*)user_data;
  atomic_fetch_add_explicit(&t->in_callback, 1, memory_order_acq_rel);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A54B00u);
  usleep(200);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A54B00u);
  atomic_fetch_sub_explicit(&t->in_callback, 1, memory_order_acq_rel);
}

static void win_stress_on_hide_complete(void* user_data) {
  WinStressTarget* t = (WinStressTarget*)user_data;
  atomic_fetch_add_explicit(&t->in_callback, 1, memory_order_acq_rel);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A54B00u);
  usleep(200);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A54B00u);
  atomic_fetch_sub_explicit(&t->in_callback, 1, memory_order_acq_rel);
}

typedef struct WinStressArgs {
  NvSplashWinHost* host;
  atomic_int* stop_flag;
} WinStressArgs;

static void* win_stress_worker(void* arg) {
  WinStressArgs* w = (WinStressArgs*)arg;
  while (atomic_load_explicit(w->stop_flag, memory_order_acquire) == 0) {
    uint8_t st = 0u;
    NvSplashMetricsData m;
    assert(nv_splash_win_state(w->host, &st) == NV_SPLASH_OK);
    assert(nv_splash_win_metrics(w->host, &m) == NV_SPLASH_OK);
    (void)nv_splash_win_hide(w->host, NV_SPLASH_EXIT_FADE, 200u, 1000u);
    (void)nv_splash_win_complete_hide(w->host);
  }
  return NULL;
}

static void test_win_teardown_barrier_under_asan(void) {
  for (int round = 0; round < 32; ++round) {
    NvSplashWinHost* host = nv_splash_win_create();
    assert(host != NULL);
    assert(nv_splash_win_set_geometry(host, 800.0f, 600.0f, 1u, 340.0f, 240.0f, 120.0f, 120.0f) ==
           NV_SPLASH_OK);

    WinStressTarget* target = (WinStressTarget*)calloc(1u, sizeof(WinStressTarget));
    assert(target != NULL);
    atomic_store_explicit(&target->magic, 0x51A54B00u, memory_order_release);

    NvSplashWinPresenter presenter = {
        target, win_stress_on_hide_start, win_stress_on_hide_complete, NULL};
    nv_splash_win_set_presenter(host, &presenter);

    atomic_int stop_flag;
    atomic_init(&stop_flag, 0);
    WinStressArgs args = {host, &stop_flag};

    pthread_t w1, w2;
    assert(pthread_create(&w1, NULL, win_stress_worker, &args) == 0);
    assert(pthread_create(&w2, NULL, win_stress_worker, &args) == 0);

    usleep(500);
    nv_splash_win_set_presenter(host, NULL);
    assert(atomic_load_explicit(&target->in_callback, memory_order_acquire) == 0);
    atomic_store_explicit(&target->magic, 0xDEADDEADu, memory_order_release);
    free(target);

    atomic_store_explicit(&stop_flag, 1, memory_order_release);
    assert(pthread_join(w1, NULL) == 0);
    assert(pthread_join(w2, NULL) == 0);
    nv_splash_win_destroy(host);
  }
}
#endif

int main(void) {
  assert(nv_splash_win_is_supported() == 1u);

  /* DIP conversion checks (96 DPI = 1x, 144 DPI = 1.5x, 192 DPI = 2x, 0 DPI safe fallback). */
  assert(approx_eq(nv_splash_win_px_to_dip(1920, 96u), 1920.0f));
  assert(approx_eq(nv_splash_win_px_to_dip(1920, 192u), 960.0f));
  assert(approx_eq(nv_splash_win_px_to_dip(144, 144u), 96.0f));
  assert(approx_eq(nv_splash_win_px_to_dip(120, 0u), 120.0f));

  NvSplashWinHost* host = nv_splash_win_create();
  assert(host != NULL);

  FakeClock clk = {2000u};
  nv_splash_win_set_clock(host, fake_clock_now, &clk);

  WinPresenterCtx pctx;
  memset(&pctx, 0, sizeof(pctx));
  pctx.host = host;
  pctx.live_metrics.has_icon_rect = 1u;
  pctx.live_metrics.icon_x = 340.0f;
  pctx.live_metrics.icon_y = 220.0f;
  pctx.live_metrics.icon_width = 120.0f;
  pctx.live_metrics.icon_height = 120.0f;
  pctx.live_metrics.viewport_width = 800.0f;
  pctx.live_metrics.viewport_height = 560.0f;

  NvSplashWinPresenter presenter = {&pctx, on_hide_start, on_hide_complete, on_query_metrics};
  nv_splash_win_set_presenter(host, &presenter);

  uint8_t st = 0u;
  assert(nv_splash_win_state(host, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_VISIBLE);

  /* Hold manual prevents auto-hide on first frame. */
  assert(nv_splash_win_configure(host, 0xFFFFFFFFu, 0x101010FFu, 120u, 1u) == NV_SPLASH_OK);
  assert(nv_splash_win_on_first_frame(host) == 0u);
  assert(pctx.hide_complete_calls == 0);

  /* Invalid exit rejected cleanly. */
  assert(nv_splash_win_hide(host, NV_SPLASH_EXIT_SCALE_FADE, 200u, 3001u) == NV_SPLASH_INVALID_ARG);

  /* Fade over 300ms animates and a second hide() while Hiding is an idempotent no-op. */
  assert(nv_splash_win_hide(host, NV_SPLASH_EXIT_FADE, 300u, 1000u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);
  assert(pctx.hide_complete_calls == 0);

  clk.now_ms = 2150u;
  assert(nv_splash_win_hide(host, NV_SPLASH_EXIT_SCALE_FADE, 500u, 1200u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);

  NvSplashExitSample sample;
  assert(nv_splash_win_tick(host, &sample) == NV_SPLASH_OK);
  assert(sample.finished == 0u);
  assert(approx_eq(sample.opacity, 0.125f));
  assert(approx_eq(sample.scale, 1.0f));

  NvSplashMetricsData m;
  assert(nv_splash_win_metrics(host, &m) == NV_SPLASH_OK);
  assert(m.visible == 1u && m.has_icon_rect == 1u);
  assert(approx_eq(m.viewport_width, 800.0f));

  clk.now_ms = 2300u;
  assert(nv_splash_win_tick(host, &sample) == NV_SPLASH_OK);
  assert(sample.finished == 1u);
  assert(pctx.hide_complete_calls == 1);
  assert(nv_splash_win_state(host, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_HIDDEN);
  assert(nv_splash_win_metrics(host, &m) == NV_SPLASH_OK);
  assert(m.visible == 0u);

  nv_splash_win_destroy(host);

  /* Reduced motion downgrades ScaleFade to opacity-only Fade (scale == 1.0). */
  NvSplashWinHost* host2 = nv_splash_win_create();
  assert(host2 != NULL);
  clk.now_ms = 4000u;
  nv_splash_win_set_clock(host2, fake_clock_now, &clk);
  memset(&pctx, 0, sizeof(pctx));
  pctx.host = host2;
  nv_splash_win_set_presenter(host2, &presenter);
  nv_splash_win_set_reduced_motion(host2, 1u);
  assert(nv_splash_win_hide(host2, NV_SPLASH_EXIT_SCALE_FADE, 200u, 1200u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);
  assert(pctx.last_kind == NV_SPLASH_EXIT_FADE);
  assert(pctx.last_scale_x1000 == 1000u);
  assert(pctx.hide_complete_calls == 0);
  clk.now_ms = 4100u;
  assert(nv_splash_win_tick(host2, &sample) == NV_SPLASH_OK);
  assert(approx_eq(sample.opacity, 0.125f));
  assert(approx_eq(sample.scale, 1.0f));
  clk.now_ms = 4200u;
  assert(nv_splash_win_tick(host2, &sample) == NV_SPLASH_OK);
  assert(sample.finished == 1u);
  assert(pctx.hide_complete_calls == 1);
  assert(nv_splash_win_state(host2, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_HIDDEN);
  nv_splash_win_destroy(host2);

  /* Re-entrant synchronous complete_hide inside on_hide_start (SRWLOCK safety). */
  NvSplashWinHost* host3 = nv_splash_win_create();
  assert(host3 != NULL);
  memset(&pctx, 0, sizeof(pctx));
  pctx.host = host3;
  pctx.complete_synchronously = 1;
  nv_splash_win_set_presenter(host3, &presenter);
  assert(nv_splash_win_hide(host3, NV_SPLASH_EXIT_FADE, 200u, 1000u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);
  assert(pctx.hide_complete_calls == 1);
  assert(nv_splash_win_state(host3, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_HIDDEN);
  nv_splash_win_destroy(host3);

#if !defined(_WIN32)
  test_win_teardown_barrier_under_asan();
#endif
  return 0;
}
