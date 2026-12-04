/* Canonical Linux SystemEnv core (`org.freedesktop.portal.Settings` D-Bus over GIO GDBus,
 * `NV_TEXT_SCALE` / `GTK_TEXT_SCALE` / `gtk-xft-dpi` text scaling, and POSIX/GLib locale &
 * timezone detection; zero GTK3/GTK4/Qt UI dependencies).
 * Shared across `skia-shell`, `gtk-shell`, `qt-shell`, and `libnv_os_modules`. */
#ifndef NV_SYSTEM_ENV_LINUX_CORE_H
#define NV_SYSTEM_ENV_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_SYSTEM_ENV_LINUX_RUST_BUILD
#define nv_system_env_linux_parse_text_scale nv_system_env_linux_rs_parse_text_scale
#define nv_system_env_linux_get_theme nv_system_env_linux_rs_get_theme
#define nv_system_env_linux_get_locale nv_system_env_linux_rs_get_locale
#define nv_system_env_linux_portal_watcher_create nv_system_env_linux_rs_portal_watcher_create
#define nv_system_env_linux_portal_watcher_start nv_system_env_linux_rs_portal_watcher_start
#define nv_system_env_linux_portal_watcher_stop nv_system_env_linux_rs_portal_watcher_stop
#define nv_system_env_linux_portal_watcher_destroy nv_system_env_linux_rs_portal_watcher_destroy
#define nv_system_env_linux_portal_watcher_snapshot nv_system_env_linux_rs_portal_watcher_snapshot
#endif

typedef struct NvSystemEnvLinuxTheme {
  uint8_t color_scheme;          /* 0=Unspecified, 1=Light, 2=Dark */
  uint8_t contrast;              /* 0=Standard, 1=High */
  uint8_t reduced_motion;        /* 0 or 1 */
  uint8_t reduced_transparency;  /* 0 or 1 */
  uint32_t accent_rgba;          /* 0xRRGGBBAA */
  uint16_t font_scale_x1000;     /* [500, 3500] */
  uint16_t scale_factor_x100;    /* [50, 800] */
} NvSystemEnvLinuxTheme;

typedef struct NvSystemEnvLinuxPortalState {
  uint8_t has_color_scheme;
  uint8_t color_scheme;          /* 1=Light, 2=Dark */
  uint8_t has_contrast;
  uint8_t contrast;              /* 0=Standard, 1=High */
  uint8_t has_accent;
  uint32_t accent_rgba;          /* 0xRRGGBBAA */
} NvSystemEnvLinuxPortalState;

typedef void (*nv_system_env_linux_locale_cb)(
    void* ctx,
    const uint8_t* raw_tag,
    size_t raw_tag_len,
    const uint8_t* timezone,
    size_t timezone_len,
    uint8_t uses_24h_clock);

typedef void (*nv_system_env_linux_change_cb)(void* ctx);

/* Parses `NV_TEXT_SCALE` > `GTK_TEXT_SCALE` > `[Settings] gtk-xft-dpi` > 1000 (`1.0x`). */
uint16_t nv_system_env_linux_parse_text_scale(
    const char* env_nv,
    const char* env_gtk,
    const char* settings_ini);

/* Samples the Linux system theme (one-shot portal query under GIO + env/INI text scale). */
void nv_system_env_linux_get_theme(
    double scale_factor,
    NvSystemEnvLinuxTheme* out_theme);

/* Samples Linux locale (`LC_ALL`/`LC_MESSAGES`/`LANG`/GLib), timezone, and POSIX 24h clock. */
void nv_system_env_linux_get_locale(nv_system_env_linux_locale_cb cb, void* ctx);

/* Non-blocking async `org.freedesktop.portal.Settings` (`GDBus`) watcher (no-op without GIO). */
typedef struct NvSystemEnvLinuxPortalWatcher NvSystemEnvLinuxPortalWatcher;

NvSystemEnvLinuxPortalWatcher* nv_system_env_linux_portal_watcher_create(
    nv_system_env_linux_change_cb on_change,
    void* ctx);

void nv_system_env_linux_portal_watcher_start(NvSystemEnvLinuxPortalWatcher* watcher);
void nv_system_env_linux_portal_watcher_stop(NvSystemEnvLinuxPortalWatcher* watcher);
void nv_system_env_linux_portal_watcher_destroy(NvSystemEnvLinuxPortalWatcher* watcher);

void nv_system_env_linux_portal_watcher_snapshot(
    const NvSystemEnvLinuxPortalWatcher* watcher,
    NvSystemEnvLinuxPortalState* out_state);

#ifdef __cplusplus
}
#endif

#endif /* NV_SYSTEM_ENV_LINUX_CORE_H */
