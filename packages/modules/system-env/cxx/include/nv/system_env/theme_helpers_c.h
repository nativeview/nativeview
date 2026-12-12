/* Single-source C11 theme color/scale math helpers shared by Apple, Windows, and Linux
 * SystemEnv cores. Zero external dependencies. */
#ifndef NV_SYSTEM_ENV_THEME_HELPERS_C_H
#define NV_SYSTEM_ENV_THEME_HELPERS_C_H

#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* Optional process-level appearance override via `NV_COLOR_SCHEME=dark|light`
 * for deterministic headless captures & CI (0 = unset/live OS, 1 = Light, 2 = Dark). */
static inline uint8_t nv_sysenv_c_env_color_scheme_override(void) {
  const char* raw = NULL;
#if defined(_WIN32)
  char buf[16];
  size_t len = 0u;
  if (getenv_s(&len, buf, sizeof(buf), "NV_COLOR_SCHEME") == 0 && len > 1u) {
    raw = buf;
  }
#else
  raw = getenv("NV_COLOR_SCHEME");
#endif
  if (raw == NULL || raw[0] == '\0') return 0u;
  if ((raw[0] == 'd' || raw[0] == 'D') && (raw[1] == 'a' || raw[1] == 'A') &&
      (raw[2] == 'r' || raw[2] == 'R') && (raw[3] == 'k' || raw[3] == 'K') && raw[4] == '\0') {
    return 2u;
  }
  if ((raw[0] == 'l' || raw[0] == 'L') && (raw[1] == 'i' || raw[1] == 'I') &&
      (raw[2] == 'g' || raw[2] == 'G') && (raw[3] == 'h' || raw[3] == 'H') &&
      (raw[4] == 't' || raw[4] == 'T') && raw[5] == '\0') {
    return 1u;
  }
  return 0u;
}

static inline uint32_t nv_sysenv_c_pack_rgba8(uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
  return ((uint32_t)r << 24u) | ((uint32_t)g << 16u) | ((uint32_t)b << 8u) | (uint32_t)a;
}

static inline uint8_t nv_sysenv_c_norm_channel(double v) {
  if (!isfinite(v) || v <= 0.0) return 0u;
  if (v >= 1.0) return 255u;
  return (uint8_t)lround(v * 255.0);
}

static inline uint32_t nv_sysenv_c_pack_rgba_norm(double r, double g, double b, double a) {
  return nv_sysenv_c_pack_rgba8(
      nv_sysenv_c_norm_channel(r),
      nv_sysenv_c_norm_channel(g),
      nv_sysenv_c_norm_channel(b),
      nv_sysenv_c_norm_channel(a));
}

static inline uint32_t nv_sysenv_c_argb_to_rgba(uint32_t argb, int force_opaque) {
  uint8_t a = force_opaque ? 0xFFu : (uint8_t)((argb >> 24u) & 0xFFu);
  uint8_t r = (uint8_t)((argb >> 16u) & 0xFFu);
  uint8_t g = (uint8_t)((argb >> 8u) & 0xFFu);
  uint8_t b = (uint8_t)(argb & 0xFFu);
  return nv_sysenv_c_pack_rgba8(r, g, b, a);
}

static inline uint16_t nv_sysenv_c_clamp_u16(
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

static inline uint16_t nv_sysenv_c_clamp_font_scale_x1000(double factor) {
  return nv_sysenv_c_clamp_u16(factor, 1000.0, 500u, 3500u, 1000u);
}

static inline uint16_t nv_sysenv_c_clamp_scale_factor_x100(double factor) {
  return nv_sysenv_c_clamp_u16(factor, 100.0, 50u, 800u, 100u);
}

#endif /* NV_SYSTEM_ENV_THEME_HELPERS_C_H */
