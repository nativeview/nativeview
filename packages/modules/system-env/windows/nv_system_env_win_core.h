/* Canonical Win32 SystemEnv core (Registry `AppsUseLightTheme` / `EnableTransparency` /
 * `TextScaleFactor`, `SPI_GETHIGHCONTRAST`, `SPI_GETCLIENTAREAANIMATION`, DWM accent color,
 * DPI scaling, and `GetUserDefaultLocaleName` / `GetLocaleInfoEx` / `GetDynamicTimeZoneInformation`).
 * Compiled identically by CMake (`nv_system_env_win`) and Cargo (`nativeview-system-env` `build.rs`). */
#ifndef NV_SYSTEM_ENV_WIN_CORE_H
#define NV_SYSTEM_ENV_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_SYSTEM_ENV_WIN_RUST_BUILD
#define nv_system_env_win_dpi_to_scale_x100 nv_system_env_win_rs_dpi_to_scale_x100
#define nv_system_env_win_get_theme nv_system_env_win_rs_get_theme
#define nv_system_env_win_get_locale nv_system_env_win_rs_get_locale
#endif

typedef struct NvSystemEnvWinTheme {
  uint8_t color_scheme;          /* 0=Unspecified, 1=Light, 2=Dark */
  uint8_t contrast;              /* 0=Standard, 1=High */
  uint8_t reduced_motion;        /* 0 or 1 */
  uint8_t reduced_transparency;  /* 0 or 1 */
  uint32_t accent_rgba;          /* 0xRRGGBBAA */
  uint16_t font_scale_x1000;     /* [500, 3500] */
  uint16_t scale_factor_x100;    /* [50, 800] */
} NvSystemEnvWinTheme;

typedef void (*nv_system_env_win_locale_cb)(
    void* ctx,
    const uint8_t* raw_tag,
    size_t raw_tag_len,
    const uint8_t* timezone,
    size_t timezone_len,
    uint8_t uses_24h_clock);

/* Portable Win32 DPI (`96` = 1.0x) to `scale_factor_x100` (`100` = 1.0x) converter. */
uint16_t nv_system_env_win_dpi_to_scale_x100(uint32_t dpi);

/* Samples Win32 theme, accessibility, DWM accent, text scale, and window/system DPI. */
void nv_system_env_win_get_theme(
    void* owner_hwnd,
    uint32_t fallback_dpi,
    NvSystemEnvWinTheme* out_theme);

/* Samples Win32 locale tag, 24h clock preference, and timezone name. */
void nv_system_env_win_get_locale(nv_system_env_win_locale_cb cb, void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_SYSTEM_ENV_WIN_CORE_H */
