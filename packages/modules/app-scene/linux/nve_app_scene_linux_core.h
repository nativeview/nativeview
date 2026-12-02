/* Canonical pure-GIO / POSIX C11 Linux app-scene OS helpers (ZERO GTK3/GTK4 UI calls — preserves
 * `[INV:desktop-zero-gtk3-muda-tray-icon]` and `[INV:os-module-single-source]`).
 *
 * Provides:
 * - Launcher badge emission via `com.canonical.Unity.LauncherEntry` D-Bus signal when session bus
 *   is available (honest `NVE_AS_LINUX_UNSUPPORTED` when absent).
 * - Wayland display-server detection (`WAYLAND_DISPLAY` / `XDG_SESSION_TYPE`).
 * - Optional runtime probe for `libgtk4-layer-shell.so.0` without hard link coupling. */
#ifndef NVE_APP_SCENE_LINUX_CORE_H
#define NVE_APP_SCENE_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NVE_AS_LINUX_OK_NONE 1
#define NVE_AS_LINUX_OK 0
#define NVE_AS_LINUX_UNSUPPORTED -2
#define NVE_AS_LINUX_INVALID_ARG -4
#define NVE_AS_LINUX_NOT_FOUND -5
#define NVE_AS_LINUX_CANCELLED -6
#define NVE_AS_LINUX_INTERNAL_ERROR -8

#ifdef NVE_APP_SCENE_LINUX_RUST_BUILD
#define nve_as_linux_is_wayland nve_as_linux_rs_is_wayland
#define nve_as_linux_has_session_bus nve_as_linux_rs_has_session_bus
#define nve_as_linux_has_layer_shell_runtime nve_as_linux_rs_has_layer_shell_runtime
#define nve_as_linux_set_app_badge nve_as_linux_rs_set_app_badge
#endif

uint8_t nve_as_linux_is_wayland(void);
uint8_t nve_as_linux_has_session_bus(void);
uint8_t nve_as_linux_has_layer_shell_runtime(void);

int32_t nve_as_linux_set_app_badge(
    const char* app_uri,
    const uint8_t* utf8_label,
    size_t label_len,
    uint8_t has_label);

#ifdef __cplusplus
}
#endif

#endif /* NVE_APP_SCENE_LINUX_CORE_H */
