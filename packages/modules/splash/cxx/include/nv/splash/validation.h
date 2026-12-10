/* Single-source C11 splash exit/metrics/width validation helpers matching
 * `nativeview_splash::contract` and `nv_splash_policy.generated.h`. */
#ifndef NV_SPLASH_VALIDATION_H
#define NV_SPLASH_VALIDATION_H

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

static inline int nv_splash_is_valid_image_width_dp(uint32_t width_dp) {
  return (width_dp >= NV_MIN_IMAGE_WIDTH_DP && width_dp <= NV_MAX_IMAGE_WIDTH_DP) ? 1 : 0;
}

/* Validates `kind` (1 = Instant, 2 = Fade, 3 = ScaleFade), `duration_ms`, and `scale_x1000`. */
static inline int nv_splash_is_valid_exit(
    uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  if (duration_ms > NV_MAX_EXIT_DURATION_MS) return 0;
  if (kind == 1u) return duration_ms == 0u ? 1 : 0;
  if (kind == 2u) return 1;
  if (kind == 3u) {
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
