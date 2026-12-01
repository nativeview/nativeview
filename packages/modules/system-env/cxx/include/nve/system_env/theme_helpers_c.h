/* Single-source C11 theme color/scale math helpers shared by Apple, Windows, and Linux
 * SystemEnv cores. Zero external dependencies. */
#ifndef NVE_SYSTEM_ENV_THEME_HELPERS_C_H
#define NVE_SYSTEM_ENV_THEME_HELPERS_C_H

#include <math.h>
#include <stdint.h>

static inline uint32_t nve_sysenv_c_pack_rgba8(uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
  return ((uint32_t)r << 24u) | ((uint32_t)g << 16u) | ((uint32_t)b << 8u) | (uint32_t)a;
}

static inline uint8_t nve_sysenv_c_norm_channel(double v) {
  if (!isfinite(v) || v <= 0.0) return 0u;
  if (v >= 1.0) return 255u;
  return (uint8_t)lround(v * 255.0);
}

static inline uint32_t nve_sysenv_c_pack_rgba_norm(double r, double g, double b, double a) {
  return nve_sysenv_c_pack_rgba8(
      nve_sysenv_c_norm_channel(r),
      nve_sysenv_c_norm_channel(g),
      nve_sysenv_c_norm_channel(b),
      nve_sysenv_c_norm_channel(a));
}

static inline uint32_t nve_sysenv_c_argb_to_rgba(uint32_t argb, int force_opaque) {
  uint8_t a = force_opaque ? 0xFFu : (uint8_t)((argb >> 24u) & 0xFFu);
  uint8_t r = (uint8_t)((argb >> 16u) & 0xFFu);
  uint8_t g = (uint8_t)((argb >> 8u) & 0xFFu);
  uint8_t b = (uint8_t)(argb & 0xFFu);
  return nve_sysenv_c_pack_rgba8(r, g, b, a);
}

static inline uint16_t nve_sysenv_c_clamp_u16(
    double factor,
    double unit,
    uint16_t min_val,
    uint16_t max_val,
    uint16_t fallback) {
  if (!isfinite(factor) || factor <= 0.0 || !isfinite(unit) || unit <= 0.0 || min_val > max_val) {
    return fallback;
  }
  double scaled = factor * unit;
  if (!isfinite(scaled)) return max_val;
  double rounded = round(scaled);
  if (rounded <= (double)min_val) return min_val;
  if (rounded >= (double)max_val) return max_val;
  return (uint16_t)rounded;
}

static inline uint16_t nve_sysenv_c_clamp_font_scale_x1000(double factor) {
  return nve_sysenv_c_clamp_u16(factor, 1000.0, 500u, 3500u, 1000u);
}

static inline uint16_t nve_sysenv_c_clamp_scale_factor_x100(double factor) {
  return nve_sysenv_c_clamp_u16(factor, 100.0, 50u, 800u, 100u);
}

#endif /* NVE_SYSTEM_ENV_THEME_HELPERS_C_H */
