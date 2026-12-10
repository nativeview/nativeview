#include <nv/splash/linux/core.h>

#include <assert.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct FakeClock {
  uint64_t now_ms;
} FakeClock;

static uint64_t fake_clock_now(void* ctx) {
  return ((const FakeClock*)ctx)->now_ms;
}

typedef struct TestPresenterCtx {
  NvSplashLinuxHost* host;
  int hide_start_calls;
  int hide_complete_calls;
  int query_metrics_calls;
  uint8_t last_kind;
  uint32_t last_duration_ms;
  uint32_t last_scale_x1000;
  int complete_synchronously;
  int provide_live_metrics;
  NvSplashMetricsData live_metrics;
} TestPresenterCtx;

static void presenter_on_hide_start(
    void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  TestPresenterCtx* p = (TestPresenterCtx*)user_data;
  p->hide_start_calls += 1;
  p->last_kind = kind;
  p->last_duration_ms = duration_ms;
  p->last_scale_x1000 = scale_x1000;

  /* Prove callback is invoked without holding the mutex (re-entrant state query). */
  uint8_t st = 0u;
  assert(nv_splash_linux_state(p->host, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_HIDING);

  if (p->complete_synchronously) {
    assert(nv_splash_linux_complete_hide(p->host) == 1u);
  }
}

static void presenter_on_hide_complete(void* user_data) {
  TestPresenterCtx* p = (TestPresenterCtx*)user_data;
  p->hide_complete_calls += 1;
}

static int presenter_on_query_metrics(void* user_data, NvSplashMetricsData* out_metrics) {
  TestPresenterCtx* p = (TestPresenterCtx*)user_data;
  p->query_metrics_calls += 1;
  if (!p->provide_live_metrics) return 0;
  *out_metrics = p->live_metrics;
  return 1;
}

/* Heap-allocated presenter target to stress ASan UAF detection during concurrent detach/free. */
typedef struct TeardownStressTarget {
  atomic_uint magic;
  atomic_int in_callback;
  atomic_int callback_hits;
} TeardownStressTarget;

static void stress_on_hide_start(
    void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  (void)kind;
  (void)duration_ms;
  (void)scale_x1000;
  TeardownStressTarget* t = (TeardownStressTarget*)user_data;
  atomic_fetch_add_explicit(&t->in_callback, 1, memory_order_acq_rel);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A5CAFEu);
  usleep(200);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A5CAFEu);
  atomic_fetch_add_explicit(&t->callback_hits, 1, memory_order_acq_rel);
  atomic_fetch_sub_explicit(&t->in_callback, 1, memory_order_acq_rel);
}

static void stress_on_hide_complete(void* user_data) {
  TeardownStressTarget* t = (TeardownStressTarget*)user_data;
  atomic_fetch_add_explicit(&t->in_callback, 1, memory_order_acq_rel);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A5CAFEu);
  usleep(200);
  assert(atomic_load_explicit(&t->magic, memory_order_acquire) == 0x51A5CAFEu);
  atomic_fetch_add_explicit(&t->callback_hits, 1, memory_order_acq_rel);
  atomic_fetch_sub_explicit(&t->in_callback, 1, memory_order_acq_rel);
}

typedef struct StressWorkerArgs {
  NvSplashLinuxHost* host;
  atomic_int* stop_flag;
} StressWorkerArgs;

static void* stress_hide_and_metrics_worker(void* arg) {
  StressWorkerArgs* w = (StressWorkerArgs*)arg;
  while (atomic_load_explicit(w->stop_flag, memory_order_acquire) == 0) {
    uint8_t st = 0u;
    NvSplashMetricsData m;
    assert(nv_splash_linux_state(w->host, &st) == NV_SPLASH_OK);
    assert(nv_splash_linux_metrics(w->host, &m) == NV_SPLASH_OK);
    (void)nv_splash_linux_hide(w->host, NV_SPLASH_EXIT_FADE, 200u, 1000u);
    (void)nv_splash_linux_complete_hide(w->host);
  }
  return NULL;
}

static int approx_eq(float a, float b) {
  return fabsf(a - b) < 1e-4f;
}

static void test_teardown_barrier_under_asan(void) {
  for (int round = 0; round < 32; ++round) {
    NvSplashLinuxHost* host = nv_splash_linux_create();
    assert(host != NULL);
    assert(nv_splash_linux_set_geometry(host, 800.0f, 600.0f, 1u, 340.0f, 240.0f, 120.0f, 120.0f) ==
           NV_SPLASH_OK);

    TeardownStressTarget* target = (TeardownStressTarget*)calloc(1u, sizeof(TeardownStressTarget));
    assert(target != NULL);
    atomic_store_explicit(&target->magic, 0x51A5CAFEu, memory_order_release);

    NvSplashLinuxPresenter presenter = {
        target, stress_on_hide_start, stress_on_hide_complete, NULL};
    nv_splash_linux_set_presenter(host, &presenter);

    atomic_int stop_flag;
    atomic_init(&stop_flag, 0);
    StressWorkerArgs args = {host, &stop_flag};

    pthread_t w1, w2;
    assert(pthread_create(&w1, NULL, stress_hide_and_metrics_worker, &args) == 0);
    assert(pthread_create(&w2, NULL, stress_hide_and_metrics_worker, &args) == 0);

    usleep(500);
    /* Must block until every in-flight callback referencing `target` returns. */
    nv_splash_linux_set_presenter(host, NULL);
    assert(atomic_load_explicit(&target->in_callback, memory_order_acquire) == 0);
    atomic_store_explicit(&target->magic, 0xDEADDEADu, memory_order_release);
    free(target);

    atomic_store_explicit(&stop_flag, 1, memory_order_release);
    assert(pthread_join(w1, NULL) == 0);
    assert(pthread_join(w2, NULL) == 0);
    nv_splash_linux_destroy(host);
  }
}

int main(void) {
  assert(nv_splash_linux_is_supported() == 1u);

  NvSplashLinuxHost* host = nv_splash_linux_create();
  assert(host != NULL);

  FakeClock clk = {1000u};
  nv_splash_linux_set_clock(host, fake_clock_now, &clk);

  TestPresenterCtx pctx;
  memset(&pctx, 0, sizeof(pctx));
  pctx.host = host;
  pctx.provide_live_metrics = 1;
  pctx.live_metrics.has_icon_rect = 1u;
  pctx.live_metrics.icon_x = 440.0f;
  pctx.live_metrics.icon_y = 240.0f;
  pctx.live_metrics.icon_width = 120.0f;
  pctx.live_metrics.icon_height = 120.0f;
  pctx.live_metrics.viewport_width = 1000.0f;
  pctx.live_metrics.viewport_height = 600.0f;

  NvSplashLinuxPresenter presenter = {
      &pctx, presenter_on_hide_start, presenter_on_hide_complete, presenter_on_query_metrics};
  nv_splash_linux_set_presenter(host, &presenter);

  uint8_t st = 0u;
  assert(nv_splash_linux_state(host, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_VISIBLE);

  /* prevent_auto_hide keeps splash open on first frame. */
  assert(nv_splash_linux_prevent_auto_hide(host) == NV_SPLASH_OK);
  assert(nv_splash_linux_on_first_frame(host) == 0u);
  assert(pctx.hide_complete_calls == 0);

  /* Live presenter metrics are merged with authoritative visible state. */
  NvSplashMetricsData m;
  assert(nv_splash_linux_metrics(host, &m) == NV_SPLASH_OK);
  assert(pctx.query_metrics_calls == 1);
  assert(m.visible == 1u && m.has_icon_rect == 1u);
  assert(approx_eq(m.icon_x, 440.0f) && approx_eq(m.viewport_width, 1000.0f));

  /* Validation rejects out-of-range duration and scale. */
  assert(nv_splash_linux_hide(host, NV_SPLASH_EXIT_INSTANT, 10u, 1000u) == NV_SPLASH_INVALID_ARG);
  assert(nv_splash_linux_hide(host, NV_SPLASH_EXIT_SCALE_FADE, 200u, 499u) == NV_SPLASH_INVALID_ARG);
  assert(nv_splash_linux_hide(host, NV_SPLASH_EXIT_FADE, NV_MAX_EXIT_DURATION_MS + 1u, 1000u) ==
         NV_SPLASH_INVALID_ARG);

  /* ScaleFade animates through Hiding; a second hide() while Hiding is an idempotent no-op. */
  assert(nv_splash_linux_hide(host, NV_SPLASH_EXIT_SCALE_FADE, 200u, 1100u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);
  assert(pctx.last_kind == NV_SPLASH_EXIT_SCALE_FADE);
  assert(pctx.last_duration_ms == 200u);
  assert(pctx.last_scale_x1000 == 1100u);
  assert(pctx.hide_complete_calls == 0);

  clk.now_ms = 1100u;
  assert(nv_splash_linux_hide(host, NV_SPLASH_EXIT_FADE, 50u, 1000u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);

  NvSplashExitSample sample;
  assert(nv_splash_linux_tick(host, &sample) == NV_SPLASH_OK);
  assert(sample.finished == 0u);
  assert(approx_eq(sample.opacity, 0.125f));
  assert(approx_eq(sample.scale, 1.0875f));

  clk.now_ms = 1200u;
  assert(nv_splash_linux_tick(host, &sample) == NV_SPLASH_OK);
  assert(sample.finished == 1u);
  assert(approx_eq(sample.opacity, 0.0f));
  assert(approx_eq(sample.scale, 1.1f));
  assert(pctx.hide_complete_calls == 1);

  assert(nv_splash_linux_state(host, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_HIDDEN);
  assert(nv_splash_linux_metrics(host, &m) == NV_SPLASH_OK);
  assert(m.visible == 0u);

  nv_splash_linux_destroy(host);

  /* Reduced motion downgrades ScaleFade to opacity-only Fade (scale == 1.0). */
  NvSplashLinuxHost* host_rm = nv_splash_linux_create();
  assert(host_rm != NULL);
  clk.now_ms = 5000u;
  nv_splash_linux_set_clock(host_rm, fake_clock_now, &clk);
  memset(&pctx, 0, sizeof(pctx));
  pctx.host = host_rm;
  nv_splash_linux_set_presenter(host_rm, &presenter);
  nv_splash_linux_set_reduced_motion(host_rm, 1u);
  assert(nv_splash_linux_hide(host_rm, NV_SPLASH_EXIT_SCALE_FADE, 200u, 1250u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);
  assert(pctx.last_kind == NV_SPLASH_EXIT_FADE);
  assert(pctx.last_scale_x1000 == 1000u);
  clk.now_ms = 5100u;
  assert(nv_splash_linux_tick(host_rm, &sample) == NV_SPLASH_OK);
  assert(approx_eq(sample.opacity, 0.125f));
  assert(approx_eq(sample.scale, 1.0f));
  nv_splash_linux_destroy(host_rm);

  /* Re-entrant synchronous complete_hide inside on_hide_start (no deadlock). */
  NvSplashLinuxHost* host2 = nv_splash_linux_create();
  assert(host2 != NULL);
  memset(&pctx, 0, sizeof(pctx));
  pctx.host = host2;
  pctx.complete_synchronously = 1;
  nv_splash_linux_set_presenter(host2, &presenter);
  assert(nv_splash_linux_hide(host2, NV_SPLASH_EXIT_FADE, 240u, 1000u) == NV_SPLASH_OK);
  assert(pctx.hide_start_calls == 1);
  assert(pctx.hide_complete_calls == 1);
  assert(nv_splash_linux_state(host2, &st) == NV_SPLASH_OK);
  assert(st == NV_SPLASH_STATE_HIDDEN);
  nv_splash_linux_destroy(host2);

  test_teardown_barrier_under_asan();
  return 0;
}
