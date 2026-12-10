#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/state_machine.h>

#include <cassert>
#include <cmath>
#include <limits>

namespace {

constexpr float kEps = 1e-4f;

bool approx_eq(float a, float b, float eps = kEps) {
  return std::fabs(a - b) <= eps;
}

void test_policy_and_validation() {
  static_assert(NV_SPLASH_STATE_VISIBLE == NV_HYBRID_SPLASH_STATE_VISIBLE);
  static_assert(NV_SPLASH_STATE_HIDING == NV_HYBRID_SPLASH_STATE_HIDING);
  static_assert(NV_SPLASH_STATE_HIDDEN == NV_HYBRID_SPLASH_STATE_HIDDEN);
  static_assert(NV_SPLASH_EXIT_INSTANT == NV_HYBRID_SPLASH_EXIT_KIND_INSTANT);
  static_assert(NV_SPLASH_EXIT_FADE == NV_HYBRID_SPLASH_EXIT_KIND_FADE);
  static_assert(NV_SPLASH_EXIT_SCALE_FADE == NV_HYBRID_SPLASH_EXIT_KIND_SCALE_FADE);

  assert(nv_splash_default_image_width_dp() == NV_DEFAULT_IMAGE_WIDTH_DP);
  assert(nv_splash_default_exit_duration_ms() == NV_DEFAULT_EXIT_DURATION_MS);
  assert(nv_splash_default_exit_scale_x1000() == NV_DEFAULT_EXIT_SCALE_X1000);

  assert(nv_splash_is_valid_image_width_dp(NV_MIN_IMAGE_WIDTH_DP) == 1);
  assert(nv_splash_is_valid_image_width_dp(NV_MAX_IMAGE_WIDTH_DP) == 1);
  assert(nv_splash_is_valid_image_width_dp(NV_MIN_IMAGE_WIDTH_DP - 1u) == 0);
  assert(nv_splash_is_valid_image_width_dp(NV_MAX_IMAGE_WIDTH_DP + 1u) == 0);

  // Instant requires duration_ms == 0.
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_INSTANT, 0u, 1000u) == 1);
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_INSTANT, 1u, 1000u) == 0);

  // Fade allows 0..=MAX_EXIT_DURATION_MS.
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_FADE, 0u, 1000u) == 1);
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_FADE, NV_MAX_EXIT_DURATION_MS, 1000u) == 1);
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_FADE, NV_MAX_EXIT_DURATION_MS + 1u, 1000u) == 0);

  // ScaleFade enforces both duration and scale bounds.
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_SCALE_FADE, 240u, NV_MIN_EXIT_SCALE_X1000) == 1);
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_SCALE_FADE, 240u, NV_MAX_EXIT_SCALE_X1000) == 1);
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_SCALE_FADE, 240u, NV_MIN_EXIT_SCALE_X1000 - 1u) == 0);
  assert(nv_splash_is_valid_exit(NV_SPLASH_EXIT_SCALE_FADE, 240u, NV_MAX_EXIT_SCALE_X1000 + 1u) == 0);
  assert(nv_splash_is_valid_exit(0u, 0u, 1000u) == 0);
  assert(nv_splash_is_valid_exit(4u, 0u, 1000u) == 0);

  const float nan_v = std::numeric_limits<float>::quiet_NaN();
  const float inf_v = std::numeric_limits<float>::infinity();
  assert(nv_splash_is_valid_metrics(10.0f, 20.0f, 120.0f, 120.0f, 800.0f, 600.0f) == 1);
  assert(nv_splash_is_valid_metrics(nan_v, 0.0f, 0.0f, 0.0f, 0.0f, 0.0f) == 0);
  assert(nv_splash_is_valid_metrics(0.0f, inf_v, 0.0f, 0.0f, 0.0f, 0.0f) == 0);
  assert(nv_splash_is_valid_metrics(0.0f, 0.0f, -1.0f, 0.0f, 0.0f, 0.0f) == 0);
  assert(nv_splash_is_valid_metrics(0.0f, 0.0f, 0.0f, 0.0f, 0.0f, -0.5f) == 0);
}

void test_first_frame_and_hold_policies() {
  NvSplashStateMachine sm{};
  nv_splash_sm_init(&sm);
  assert(sm.state == NV_SPLASH_STATE_VISIBLE);
  assert(sm.hold_manual == 0u);
  assert(sm.auto_hide_prevented == 0u);

  // Default policy dismisses on first frame.
  assert(nv_splash_sm_on_first_frame(&sm) == 1u);
  assert(sm.state == NV_SPLASH_STATE_HIDDEN);
  assert(nv_splash_sm_on_first_frame(&sm) == 0u);

  // Manual hold keeps splash visible on first frame.
  nv_splash_sm_init(&sm);
  assert(nv_splash_sm_configure(&sm, 0x112233FFu, 0x050607FFu, 160u, 1u) == NV_SPLASH_OK);
  assert(nv_splash_sm_on_first_frame(&sm) == 0u);
  assert(sm.state == NV_SPLASH_STATE_VISIBLE);

  // `prevent_auto_hide` also holds default-policy splash open on first frame.
  nv_splash_sm_init(&sm);
  nv_splash_sm_prevent_auto_hide(&sm);
  assert(sm.auto_hide_prevented == 1u);
  assert(nv_splash_sm_on_first_frame(&sm) == 0u);
  assert(sm.state == NV_SPLASH_STATE_VISIBLE);

  // Invalid configure width is rejected without mutating existing config.
  assert(nv_splash_sm_configure(&sm, 0xAABBCCFFu, 0x000000FFu, 10u, 1u) == NV_SPLASH_INVALID_ARG);
  assert(sm.image_width_dp == NV_DEFAULT_IMAGE_WIDTH_DP);
}

void test_fade_scale_fade_and_idempotent_hiding() {
  NvSplashStateMachine sm{};
  nv_splash_sm_init(&sm);

  // Visible state samples as fully opaque, scale 1.0, unfinished.
  auto s0 = nv_splash_sm_sample_exit(&sm, 1000u);
  assert(approx_eq(s0.opacity, 1.0f));
  assert(approx_eq(s0.scale, 1.0f));
  assert(s0.finished == 0u);

  // ScaleFade over 400ms to 1.20x starting at t=1000ms.
  uint8_t needs_anim = 0u;
  uint8_t immediate_hidden = 0u;
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_SCALE_FADE, 400u, 1200u, 1000u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(needs_anim == 1u);
  assert(immediate_hidden == 0u);
  assert(sm.state == NV_SPLASH_STATE_HIDING);

  // Calling hide() again while Hiding is an idempotent no-op (does NOT restart animation).
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_FADE, 100u, 1000u, 1200u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(needs_anim == 0u);
  assert(immediate_hidden == 0u);
  assert(sm.state == NV_SPLASH_STATE_HIDING);
  assert(sm.exit_start_time_ms == 1000u);
  assert(sm.exit_duration_ms == 400u);
  assert(sm.exit_kind == NV_SPLASH_EXIT_SCALE_FADE);

  // Even while Hiding, invalid exit arguments are still rejected.
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_INSTANT, 10u, 1000u, 1200u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_INVALID_ARG);

  // Midpoint t = 0.5: cubic ease-out = 1 - 0.5^3 = 0.875 -> opacity = 0.125, scale = 1.175.
  auto s_mid = nv_splash_sm_sample_exit(&sm, 1200u);
  assert(approx_eq(s_mid.opacity, 0.125f));
  assert(approx_eq(s_mid.scale, 1.175f));
  assert(s_mid.finished == 0u);

  // Exact end timestamp finishes and `advance` transitions Hiding -> Hidden once.
  uint8_t just_completed = 0u;
  auto s_end = nv_splash_sm_advance(&sm, 1400u, &just_completed);
  assert(approx_eq(s_end.opacity, 0.0f));
  assert(approx_eq(s_end.scale, 1.2f));
  assert(s_end.finished == 1u);
  assert(just_completed == 1u);
  assert(sm.state == NV_SPLASH_STATE_HIDDEN);

  // Second advance does not report completion again.
  auto s_after = nv_splash_sm_advance(&sm, 1500u, &just_completed);
  assert(s_after.finished == 1u);
  assert(just_completed == 0u);
}

void test_instant_zero_duration_and_reduced_motion() {
  NvSplashStateMachine sm{};
  uint8_t needs_anim = 9u;
  uint8_t immediate_hidden = 9u;

  // Instant hides immediately.
  nv_splash_sm_init(&sm);
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_INSTANT, 0u, 1000u, 100u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(needs_anim == 0u);
  assert(immediate_hidden == 1u);
  assert(sm.state == NV_SPLASH_STATE_HIDDEN);

  // Second hide when already Hidden is an idempotent no-op.
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_FADE, 240u, 1000u, 200u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(needs_anim == 0u);
  assert(immediate_hidden == 0u);

  // Fade with duration_ms == 0 settles immediately.
  nv_splash_sm_init(&sm);
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_FADE, 0u, 1000u, 100u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(needs_anim == 0u);
  assert(immediate_hidden == 1u);
  assert(sm.state == NV_SPLASH_STATE_HIDDEN);

  // Reduced motion preserves opacity fade and downgrades ScaleFade to opacity-only (scale == 1.0).
  nv_splash_sm_init(&sm);
  nv_splash_sm_set_reduced_motion(&sm, 1u);
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_SCALE_FADE, 400u, 1300u, 100u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(needs_anim == 1u);
  assert(immediate_hidden == 0u);
  assert(sm.state == NV_SPLASH_STATE_HIDING);
  assert(sm.exit_kind == NV_SPLASH_EXIT_FADE);
  assert(sm.exit_scale_x1000 == 1000u);

  auto rm_mid = nv_splash_sm_sample_exit(&sm, 300u);
  assert(approx_eq(rm_mid.opacity, 0.125f));
  assert(approx_eq(rm_mid.scale, 1.0f));
  assert(rm_mid.finished == 0u);

  uint8_t just_completed = 0u;
  auto rm_end = nv_splash_sm_advance(&sm, 500u, &just_completed);
  assert(approx_eq(rm_end.opacity, 0.0f));
  assert(approx_eq(rm_end.scale, 1.0f));
  assert(rm_end.finished == 1u);
  assert(just_completed == 1u);
  assert(sm.state == NV_SPLASH_STATE_HIDDEN);

  // Reduced motion also preserves Fade opacity curve.
  nv_splash_sm_init(&sm);
  nv_splash_sm_set_reduced_motion(&sm, 1u);
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_FADE, 200u, 1000u, 100u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(needs_anim == 1u);
  auto rf_mid = nv_splash_sm_sample_exit(&sm, 200u);
  assert(approx_eq(rf_mid.opacity, 0.125f));
  assert(approx_eq(rf_mid.scale, 1.0f));
}

void test_metrics_and_geometry() {
  NvSplashStateMachine sm{};
  nv_splash_sm_init(&sm);
  assert(nv_splash_sm_set_geometry(&sm, 1280.0f, 720.0f, 1u, 580.0f, 300.0f, 120.0f, 120.0f) ==
         NV_SPLASH_OK);

  NvSplashMetricsData m{};
  assert(nv_splash_sm_metrics(&sm, &m) == NV_SPLASH_OK);
  assert(m.visible == 1u);
  assert(m.has_icon_rect == 1u);
  assert(approx_eq(m.icon_x, 580.0f));
  assert(approx_eq(m.icon_y, 300.0f));
  assert(approx_eq(m.icon_width, 120.0f));
  assert(approx_eq(m.icon_height, 120.0f));
  assert(approx_eq(m.viewport_width, 1280.0f));
  assert(approx_eq(m.viewport_height, 720.0f));

  // Negative/non-finite geometry rejected cleanly.
  assert(nv_splash_sm_set_viewport(&sm, -1.0f, 100.0f) == NV_SPLASH_INVALID_ARG);
  assert(nv_splash_sm_set_icon_rect(&sm, 1u, 0.0f, 0.0f, std::numeric_limits<float>::quiet_NaN(), 10.0f) ==
         NV_SPLASH_INVALID_ARG);

  // Hiding still reports visible == 1, Hidden reports visible == 0.
  uint8_t needs_anim = 0u;
  uint8_t immediate_hidden = 0u;
  assert(nv_splash_sm_begin_hide(
             &sm, NV_SPLASH_EXIT_FADE, 200u, 1000u, 10u, &needs_anim, &immediate_hidden) ==
         NV_SPLASH_OK);
  assert(nv_splash_sm_metrics(&sm, &m) == NV_SPLASH_OK);
  assert(m.visible == 1u);
  assert(nv_splash_sm_complete_hide(&sm) == 1u);
  assert(nv_splash_sm_complete_hide(&sm) == 0u);
  assert(nv_splash_sm_metrics(&sm, &m) == NV_SPLASH_OK);
  assert(m.visible == 0u);
}

}  // namespace

int main() {
  test_policy_and_validation();
  test_first_frame_and_hold_policies();
  test_fade_scale_fade_and_idempotent_hiding();
  test_instant_zero_duration_and_reduced_motion();
  test_metrics_and_geometry();
  return 0;
}
