/* Portable C11 splash lifecycle state machine & deterministic exit animation sampler.
 * Consumes single-source policy limits via `<nv/splash/validation.h>` (`nv_splash_policy.generated.h`).
 * Zero heap allocations; safe to include from pure-C11 OS cores and C++20 host/toolkit leaves. */
#ifndef NV_SPLASH_STATE_MACHINE_H
#define NV_SPLASH_STATE_MACHINE_H

#include <nv/splash/validation.h>

#include <math.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Canonical status codes matching `NV_MOD_*` in `nv_abi.generated.h`. */
#define NV_SPLASH_OK ((int32_t)0)
#define NV_SPLASH_UNSUPPORTED ((int32_t)-2)
#define NV_SPLASH_INVALID_ARG ((int32_t)-4)
#define NV_SPLASH_INTERNAL_ERROR ((int32_t)-8)

/* Canonical lifecycle states matching `SplashState` (`spec.rs`). */
#define NV_SPLASH_STATE_VISIBLE ((uint8_t)1u)
#define NV_SPLASH_STATE_HIDING ((uint8_t)2u)
#define NV_SPLASH_STATE_HIDDEN ((uint8_t)3u)

/* Canonical exit kinds matching `SplashExitKind` (`spec.rs`). */
#define NV_SPLASH_EXIT_INSTANT ((uint8_t)1u)
#define NV_SPLASH_EXIT_FADE ((uint8_t)2u)
#define NV_SPLASH_EXIT_SCALE_FADE ((uint8_t)3u)

/* Geometry and visibility snapshot returned by `nv_splash_sm_metrics`. */
typedef struct NvSplashMetricsData {
  uint8_t visible;
  uint8_t has_icon_rect;
  float icon_x;
  float icon_y;
  float icon_width;
  float icon_height;
  float viewport_width;
  float viewport_height;
} NvSplashMetricsData;

/* Evaluated exit animation frame at a given monotonic timestamp `now_ms`. */
typedef struct NvSplashExitSample {
  float opacity;
  float scale;
  uint8_t finished;
} NvSplashExitSample;

/* Portable splash screen state machine (stack/inline embeddable, zero heap allocation). */
typedef struct NvSplashStateMachine {
  uint8_t state;
  uint8_t hold_manual;
  uint8_t auto_hide_prevented;
  uint8_t reduced_motion;

  uint32_t background_rgba;
  uint32_t dark_background_rgba;
  uint32_t image_width_dp;

  float viewport_width;
  float viewport_height;
  uint8_t has_icon_rect;
  float icon_x;
  float icon_y;
  float icon_width;
  float icon_height;

  uint8_t exit_active;
  uint8_t exit_kind;
  uint32_t exit_duration_ms;
  uint32_t exit_scale_x1000;
  uint64_t exit_start_time_ms;
} NvSplashStateMachine;

static inline void nv_splash_sm_init(NvSplashStateMachine* sm) {
  if (!sm) return;
  sm->state = NV_SPLASH_STATE_VISIBLE;
  sm->hold_manual = 0u;
  sm->auto_hide_prevented = 0u;
  sm->reduced_motion = 0u;
  sm->background_rgba = 0xFFFFFFFFu;
  sm->dark_background_rgba = 0x000000FFu;
  sm->image_width_dp = nv_splash_default_image_width_dp();
  sm->viewport_width = 0.0f;
  sm->viewport_height = 0.0f;
  sm->has_icon_rect = 0u;
  sm->icon_x = 0.0f;
  sm->icon_y = 0.0f;
  sm->icon_width = 0.0f;
  sm->icon_height = 0.0f;
  sm->exit_active = 0u;
  sm->exit_kind = NV_SPLASH_EXIT_INSTANT;
  sm->exit_duration_ms = 0u;
  sm->exit_scale_x1000 = 1000u;
  sm->exit_start_time_ms = 0u;
}

static inline int32_t nv_splash_sm_configure(
    NvSplashStateMachine* sm,
    uint32_t background_rgba,
    uint32_t dark_background_rgba,
    uint32_t image_width_dp,
    uint8_t hold_manual) {
  if (!sm) return NV_SPLASH_INVALID_ARG;
  if (!nv_splash_is_valid_image_width_dp(image_width_dp)) {
    return NV_SPLASH_INVALID_ARG;
  }
  sm->background_rgba = background_rgba;
  sm->dark_background_rgba = dark_background_rgba;
  sm->image_width_dp = image_width_dp;
  sm->hold_manual = hold_manual ? 1u : 0u;
  return NV_SPLASH_OK;
}

static inline void nv_splash_sm_set_reduced_motion(
    NvSplashStateMachine* sm, uint8_t reduced_motion) {
  if (!sm) return;
  sm->reduced_motion = reduced_motion ? 1u : 0u;
}

static inline int32_t nv_splash_sm_set_viewport(
    NvSplashStateMachine* sm, float width, float height) {
  if (!sm) return NV_SPLASH_INVALID_ARG;
  if (!isfinite(width) || !isfinite(height) || width < 0.0f || height < 0.0f) {
    return NV_SPLASH_INVALID_ARG;
  }
  sm->viewport_width = width;
  sm->viewport_height = height;
  return NV_SPLASH_OK;
}

static inline int32_t nv_splash_sm_set_icon_rect(
    NvSplashStateMachine* sm,
    uint8_t has_icon_rect,
    float x,
    float y,
    float width,
    float height) {
  if (!sm) return NV_SPLASH_INVALID_ARG;
  if (!isfinite(x) || !isfinite(y) || !isfinite(width) || !isfinite(height) ||
      width < 0.0f || height < 0.0f) {
    return NV_SPLASH_INVALID_ARG;
  }
  sm->has_icon_rect = has_icon_rect ? 1u : 0u;
  sm->icon_x = x;
  sm->icon_y = y;
  sm->icon_width = width;
  sm->icon_height = height;
  return NV_SPLASH_OK;
}

static inline int32_t nv_splash_sm_set_geometry(
    NvSplashStateMachine* sm,
    float viewport_width,
    float viewport_height,
    uint8_t has_icon_rect,
    float icon_x,
    float icon_y,
    float icon_width,
    float icon_height) {
  if (!sm) return NV_SPLASH_INVALID_ARG;
  if (!nv_splash_is_valid_metrics(
          icon_x, icon_y, icon_width, icon_height, viewport_width, viewport_height)) {
    return NV_SPLASH_INVALID_ARG;
  }
  sm->viewport_width = viewport_width;
  sm->viewport_height = viewport_height;
  sm->has_icon_rect = has_icon_rect ? 1u : 0u;
  sm->icon_x = icon_x;
  sm->icon_y = icon_y;
  sm->icon_width = icon_width;
  sm->icon_height = icon_height;
  return NV_SPLASH_OK;
}

static inline void nv_splash_sm_prevent_auto_hide(NvSplashStateMachine* sm) {
  if (!sm) return;
  sm->auto_hide_prevented = 1u;
}

/* Called when the host renders its first frame. Returns 1 if auto-hide dismissed the splash,
 * or 0 if held open (manual policy, `prevent_auto_hide` called, or already hiding/hidden). */
static inline uint8_t nv_splash_sm_on_first_frame(NvSplashStateMachine* sm) {
  if (!sm) return 0u;
  if (sm->state != NV_SPLASH_STATE_VISIBLE) return 0u;
  if (sm->hold_manual != 0u || sm->auto_hide_prevented != 0u) return 0u;
  sm->state = NV_SPLASH_STATE_HIDDEN;
  sm->exit_active = 0u;
  sm->exit_kind = NV_SPLASH_EXIT_INSTANT;
  sm->exit_duration_ms = 0u;
  sm->exit_scale_x1000 = 1000u;
  sm->exit_start_time_ms = 0u;
  return 1u;
}

/* Begins a validated hide transition.
 * - Idempotent no-op when already `Hiding` or `Hidden` (does not restart an in-flight exit).
 * - Under `reduced_motion`, preserves opacity fade for `Fade` and downgrades `ScaleFade` to
 *   opacity-only `Fade` (`scale = 1.0`, zero zoom), matching Apple, Web, and Skia leaves.
 * Sets `*out_needs_animation` to 1 when the host should animate `Hiding -> Hidden` over time,
 * or 0 when the splash is now `Hidden` (or already `Hiding`/`Hidden`).
 * Sets `*out_transitioned_to_hidden` to 1 when this call immediately moved `Visible -> Hidden`. */
static inline int32_t nv_splash_sm_begin_hide(
    NvSplashStateMachine* sm,
    uint8_t kind,
    uint32_t duration_ms,
    uint32_t scale_x1000,
    uint64_t now_ms,
    uint8_t* out_needs_animation,
    uint8_t* out_transitioned_to_hidden) {
  if (out_needs_animation) *out_needs_animation = 0u;
  if (out_transitioned_to_hidden) *out_transitioned_to_hidden = 0u;
  if (!sm) return NV_SPLASH_INVALID_ARG;
  if (!nv_splash_is_valid_exit(kind, duration_ms, scale_x1000)) {
    return NV_SPLASH_INVALID_ARG;
  }
  if (sm->state == NV_SPLASH_STATE_HIDDEN || sm->state == NV_SPLASH_STATE_HIDING) {
    return NV_SPLASH_OK;
  }

  uint8_t effective_kind = kind;
  uint32_t effective_scale_x1000 = scale_x1000;
  if (sm->reduced_motion != 0u && effective_kind == NV_SPLASH_EXIT_SCALE_FADE) {
    effective_kind = NV_SPLASH_EXIT_FADE;
    effective_scale_x1000 = 1000u;
  }

  sm->exit_kind = effective_kind;
  sm->exit_duration_ms = duration_ms;
  sm->exit_scale_x1000 = effective_scale_x1000;
  sm->exit_start_time_ms = now_ms;

  if (effective_kind == NV_SPLASH_EXIT_INSTANT || duration_ms == 0u) {
    sm->state = NV_SPLASH_STATE_HIDDEN;
    sm->exit_active = 0u;
    if (out_transitioned_to_hidden) *out_transitioned_to_hidden = 1u;
    return NV_SPLASH_OK;
  }

  sm->state = NV_SPLASH_STATE_HIDING;
  sm->exit_active = 1u;
  if (out_needs_animation) *out_needs_animation = 1u;
  return NV_SPLASH_OK;
}

/* Pure deterministic animation curve sampler at `now_ms`.
 * Smooth cubic ease-out (`1 - (1 - t)^3`) for `Fade` and `ScaleFade`; instant finish on
 * `Instant` or `duration_ms == 0`; `reduced_motion` suppresses zoom (`scale = 1.0`) while
 * preserving opacity fade. Does not mutate `sm`. */
static inline NvSplashExitSample nv_splash_sm_sample_exit(
    const NvSplashStateMachine* sm, uint64_t now_ms) {
  NvSplashExitSample out;
  out.opacity = 0.0f;
  out.scale = 1.0f;
  out.finished = 1u;

  if (!sm) return out;

  const uint8_t use_scale =
      (sm->exit_kind == NV_SPLASH_EXIT_SCALE_FADE && sm->reduced_motion == 0u) ? 1u : 0u;
  const double target_scale = use_scale ? ((double)sm->exit_scale_x1000 / 1000.0) : 1.0;

  if (sm->state == NV_SPLASH_STATE_VISIBLE) {
    out.opacity = 1.0f;
    out.scale = 1.0f;
    out.finished = 0u;
    return out;
  }

  if (sm->state == NV_SPLASH_STATE_HIDDEN) {
    out.opacity = 0.0f;
    out.scale = (float)target_scale;
    out.finished = 1u;
    return out;
  }

  /* NV_SPLASH_STATE_HIDING */
  if (sm->exit_active == 0u || sm->exit_kind == NV_SPLASH_EXIT_INSTANT ||
      sm->exit_duration_ms == 0u) {
    out.opacity = 0.0f;
    out.scale = (float)target_scale;
    out.finished = 1u;
    return out;
  }

  const uint64_t elapsed =
      (now_ms > sm->exit_start_time_ms) ? (now_ms - sm->exit_start_time_ms) : 0u;
  if (elapsed >= (uint64_t)sm->exit_duration_ms) {
    out.opacity = 0.0f;
    out.scale = (float)target_scale;
    out.finished = 1u;
    return out;
  }

  const double t = (double)elapsed / (double)sm->exit_duration_ms;
  const double inv = 1.0 - t;
  const double eased = 1.0 - (inv * inv * inv);
  double opacity = 1.0 - eased;
  if (opacity < 0.0) opacity = 0.0;
  if (opacity > 1.0) opacity = 1.0;

  out.opacity = (float)opacity;
  out.scale = use_scale ? (float)(1.0 + (target_scale - 1.0) * eased) : 1.0f;
  out.finished = 0u;
  return out;
}

/* Advances an in-flight `Hiding` transition at `now_ms`.
 * Sets `*out_just_completed` to 1 iff this call transitioned `Hiding -> Hidden`. */
static inline NvSplashExitSample nv_splash_sm_advance(
    NvSplashStateMachine* sm, uint64_t now_ms, uint8_t* out_just_completed) {
  if (out_just_completed) *out_just_completed = 0u;
  const NvSplashExitSample sample = nv_splash_sm_sample_exit(sm, now_ms);
  if (sm && sm->state == NV_SPLASH_STATE_HIDING && sample.finished != 0u) {
    sm->state = NV_SPLASH_STATE_HIDDEN;
    sm->exit_active = 0u;
    if (out_just_completed) *out_just_completed = 1u;
  }
  return sample;
}

/* Force-completes an in-flight `Hiding` transition (`Hiding -> Hidden`).
 * Returns 1 if transitioned, else 0. */
static inline uint8_t nv_splash_sm_complete_hide(NvSplashStateMachine* sm) {
  if (!sm) return 0u;
  if (sm->state != NV_SPLASH_STATE_HIDING) return 0u;
  sm->state = NV_SPLASH_STATE_HIDDEN;
  sm->exit_active = 0u;
  return 1u;
}

static inline int32_t nv_splash_sm_metrics(
    const NvSplashStateMachine* sm, NvSplashMetricsData* out_metrics) {
  if (!sm || !out_metrics) return NV_SPLASH_INVALID_ARG;
  if (!nv_splash_is_valid_metrics(
          sm->icon_x,
          sm->icon_y,
          sm->icon_width,
          sm->icon_height,
          sm->viewport_width,
          sm->viewport_height)) {
    return NV_SPLASH_INVALID_ARG;
  }
  out_metrics->visible = (sm->state != NV_SPLASH_STATE_HIDDEN) ? 1u : 0u;
  out_metrics->has_icon_rect = sm->has_icon_rect;
  out_metrics->icon_x = sm->icon_x;
  out_metrics->icon_y = sm->icon_y;
  out_metrics->icon_width = sm->icon_width;
  out_metrics->icon_height = sm->icon_height;
  out_metrics->viewport_width = sm->viewport_width;
  out_metrics->viewport_height = sm->viewport_height;
  return NV_SPLASH_OK;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_STATE_MACHINE_H */
