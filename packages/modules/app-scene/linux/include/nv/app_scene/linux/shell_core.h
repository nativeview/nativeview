/* Canonical pure-GIO / POSIX C11 Linux app-scene OS helpers (ZERO GTK3/GTK4 UI calls — preserves
 * `[INV:desktop-zero-gtk3-muda-tray-icon]` and `[INV:os-module-single-source]`).
 *
 * Provides:
 * - Launcher badge emission via `com.canonical.Unity.LauncherEntry` D-Bus signal when compiled
 *   with GIO and a session bus is available (honest `NV_AS_LINUX_UNSUPPORTED` otherwise).
 * - Wayland display-server detection (`WAYLAND_DISPLAY` / `XDG_SESSION_TYPE`). */
#ifndef NV_APP_SCENE_LINUX_CORE_H
#define NV_APP_SCENE_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_AS_LINUX_OK_NONE 1
#define NV_AS_LINUX_OK 0
#define NV_AS_LINUX_UNSUPPORTED -2
#define NV_AS_LINUX_INVALID_ARG -4
#define NV_AS_LINUX_NOT_FOUND -5
#define NV_AS_LINUX_CANCELLED -6
#define NV_AS_LINUX_INTERNAL_ERROR -8

#ifdef NV_APP_SCENE_LINUX_RUST_BUILD
#define nv_as_linux_is_wayland nv_as_linux_rs_is_wayland
#define nv_as_linux_has_session_bus nv_as_linux_rs_has_session_bus
#define nv_as_linux_supports_app_badge nv_as_linux_rs_supports_app_badge
#define nv_as_linux_parse_badge_count nv_as_linux_rs_parse_badge_count
#define nv_as_linux_set_progress nv_as_linux_rs_set_progress
#define nv_as_linux_set_app_badge nv_as_linux_rs_set_app_badge
#endif

uint8_t nv_as_linux_is_wayland(void);
uint8_t nv_as_linux_has_session_bus(void);
uint8_t nv_as_linux_supports_app_badge(void);

/* Parses an all-ASCII-digit badge string into `[0, 999999]` (clamping on overflow without
 * truncating mid-string; returns `0` if empty or if any character is non-digit). */
uint8_t nv_as_linux_parse_badge_count(const uint8_t* ptr, size_t len, int64_t* out_count);

void nv_as_linux_set_progress(const char* app_uri, uint8_t visible, uint8_t failed, uint8_t percent);

int32_t nv_as_linux_set_app_badge(
    const char* app_uri,
    const uint8_t* utf8_label,
    size_t label_len,
    uint8_t has_label);

#ifdef __cplusplus
}
#endif

#endif /* NV_APP_SCENE_LINUX_CORE_H */
