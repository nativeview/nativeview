/* Single-source C11 splash exit/metrics/width validation helpers matching
 * `nativeview_splash::contract` and `nv_splash_policy.generated.h`. */
#ifndef NV_SPLASH_VALIDATION_H
#define NV_SPLASH_VALIDATION_H

#include "nv_splash_exit_kind_policy.generated.h"
#include "nv_splash_policy.generated.h"

#include <math.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

static inline uint32_t nv_splash_default_image_width_dp(void) {
  return NV_DEFAULT_IMAGE_WIDTH_DP;
}

static inline uint32_t nv_splash_default_exit_duration_ms(void) {
  return NV_DEFAULT_EXIT_DURATION_MS;
}

static inline uint32_t nv_splash_default_exit_scale_x1000(void) {
  return NV_DEFAULT_EXIT_SCALE_X1000;
}

/* `scale_x1000` as a scale factor (`NV_EXIT_SCALE_IDENTITY_X1000` is `1.0`). */
static inline double nv_splash_scale_from_x1000(uint32_t scale_x1000) {
  return (double)scale_x1000 / (double)NV_EXIT_SCALE_IDENTITY_X1000;
}

static inline int nv_splash_is_valid_image_width_dp(uint32_t width_dp) {
  return (width_dp >= NV_MIN_IMAGE_WIDTH_DP && width_dp <= NV_MAX_IMAGE_WIDTH_DP) ? 1 : 0;
}

/* Validates `kind` (`NV_EXIT_KIND_*`), `duration_ms`, and `scale_x1000`. */
static inline int nv_splash_is_valid_exit(
    uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  if (duration_ms > NV_MAX_EXIT_DURATION_MS) return 0;
  if (kind == NV_EXIT_KIND_INSTANT) return duration_ms == 0u ? 1 : 0;
  if (kind == NV_EXIT_KIND_FADE) return 1;
  if (kind == NV_EXIT_KIND_SCALE_FADE) {
    return (scale_x1000 >= NV_MIN_EXIT_SCALE_X1000 && scale_x1000 <= NV_MAX_EXIT_SCALE_X1000)
               ? 1
               : 0;
  }
  return 0;
}

static inline int nv_splash_is_valid_metrics(
    float icon_x,
    float icon_y,
    float icon_width,
    float icon_height,
    float viewport_width,
    float viewport_height) {
  if (!isfinite(icon_x) || !isfinite(icon_y) || !isfinite(icon_width) || !isfinite(icon_height) ||
      !isfinite(viewport_width) || !isfinite(viewport_height)) {
    return 0;
  }
  if (icon_width < 0.0f || icon_height < 0.0f || viewport_width < 0.0f || viewport_height < 0.0f) {
    return 0;
  }
  return 1;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_SPLASH_VALIDATION_H */
