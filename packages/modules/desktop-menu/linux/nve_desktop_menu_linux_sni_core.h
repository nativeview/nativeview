/* Canonical pure-GIO `org.kde.StatusNotifierItem` D-Bus system tray core for Linux
 * (zero GTK3, zero GTK UI dependency, zero `libappindicator` — preserves
 * `[INV:desktop-zero-gtk3-muda-tray-icon]`).
 * Shared by both `gtk-shell` (`NveDesktopMenuGtk.cpp`, `own_main_loop = 0`) and `skia-shell`
 * on Linux (`nve-desktop-menu` `build.rs` `cfg(nve_linux_gio)`, `own_main_loop = 1`). */
#ifndef NVE_DESKTOP_MENU_LINUX_SNI_CORE_H
#define NVE_DESKTOP_MENU_LINUX_SNI_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NVE_DM_LINUX_OK 0
#define NVE_DM_LINUX_UNSUPPORTED -2
#define NVE_DM_LINUX_INVALID_ARG -4
#define NVE_DM_LINUX_NOT_FOUND -5
#define NVE_DM_LINUX_CANCELLED -6
#define NVE_DM_LINUX_INTERNAL_ERROR -8

#ifdef NVE_DESKTOP_MENU_LINUX_RUST_BUILD
#define nve_dm_linux_sni_create nve_dm_linux_sni_rs_create
#define nve_dm_linux_sni_start_watch nve_dm_linux_sni_rs_start_watch
#define nve_dm_linux_sni_stop nve_dm_linux_sni_rs_stop
#define nve_dm_linux_sni_destroy nve_dm_linux_sni_rs_destroy
#define nve_dm_linux_sni_watcher_present nve_dm_linux_sni_rs_watcher_present
#define nve_dm_linux_sni_set_tray_icon nve_dm_linux_sni_rs_set_tray_icon
#define nve_dm_linux_sni_remove_tray_icon nve_dm_linux_sni_rs_remove_tray_icon
#endif

typedef void (*nve_dm_linux_sni_activated_cb)(
    void* ctx,
    uint32_t tray_id,
    uint8_t trigger,
    float x,
    float y);

typedef struct NveDmLinuxSniTraySpec {
  uint32_t tray_id;
  const uint8_t* tooltip;
  size_t tooltip_len;
  uint32_t icon_width;
  uint32_t icon_height;
  const uint8_t* icon_rgba;
  size_t icon_rgba_len;
} NveDmLinuxSniTraySpec;

typedef struct NveDmLinuxSni NveDmLinuxSni;

/* `own_main_loop = 0`: attaches to caller's thread-default GLib `GMainContext` (e.g. GTK4 main).
 * `own_main_loop = 1`: runs a dedicated private `GMainContext`/`GMainLoop` thread (e.g. `skia-shell`). */
NveDmLinuxSni* nve_dm_linux_sni_create(
    uint8_t own_main_loop,
    nve_dm_linux_sni_activated_cb on_activated,
    void* ctx);

void nve_dm_linux_sni_start_watch(NveDmLinuxSni* sni);
void nve_dm_linux_sni_stop(NveDmLinuxSni* sni);
void nve_dm_linux_sni_destroy(NveDmLinuxSni* sni);

/* Lock-free atomic check — never performs synchronous D-Bus IPC. */
uint8_t nve_dm_linux_sni_watcher_present(const NveDmLinuxSni* sni);

int32_t nve_dm_linux_sni_set_tray_icon(NveDmLinuxSni* sni, const NveDmLinuxSniTraySpec* spec);
int32_t nve_dm_linux_sni_remove_tray_icon(NveDmLinuxSni* sni, uint32_t tray_id);

#ifdef __cplusplus
}
#endif

#endif /* NVE_DESKTOP_MENU_LINUX_SNI_CORE_H */
