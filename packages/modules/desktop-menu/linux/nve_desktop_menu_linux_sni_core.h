/* Canonical pure-GIO `org.kde.StatusNotifierItem` + `com.canonical.dbusmenu` D-Bus system tray
 * core for Linux (zero GTK3, zero GTK UI dependency, zero `libappindicator` — preserves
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

#define NVE_DM_LINUX_OK_NONE 1
#define NVE_DM_LINUX_OK 0
#define NVE_DM_LINUX_UNSUPPORTED -2
#define NVE_DM_LINUX_INVALID_ARG -4
#define NVE_DM_LINUX_NOT_FOUND -5
#define NVE_DM_LINUX_CANCELLED -6
#define NVE_DM_LINUX_INTERNAL_ERROR -8

#ifdef NVE_DESKTOP_MENU_LINUX_RUST_BUILD
#define nve_dm_linux_sni_create nve_dm_linux_sni_rs_create
#define nve_dm_linux_sni_set_callbacks nve_dm_linux_sni_rs_set_callbacks
#define nve_dm_linux_sni_start_watch nve_dm_linux_sni_rs_start_watch
#define nve_dm_linux_sni_stop nve_dm_linux_sni_rs_stop
#define nve_dm_linux_sni_destroy nve_dm_linux_sni_rs_destroy
#define nve_dm_linux_sni_watcher_present nve_dm_linux_sni_rs_watcher_present
#define nve_dm_linux_sni_set_tray_icon nve_dm_linux_sni_rs_set_tray_icon
#define nve_dm_linux_sni_update_tray_icon nve_dm_linux_sni_rs_update_tray_icon
#define nve_dm_linux_sni_update_menu_item nve_dm_linux_sni_rs_update_menu_item
#define nve_dm_linux_sni_remove_tray_icon nve_dm_linux_sni_rs_remove_tray_icon
#define nve_dm_linux_sni_get_tray_anchor_rect nve_dm_linux_sni_rs_get_tray_anchor_rect
#endif

typedef struct NveDmLinuxSniTrayAnchorRect {
  float x;
  float y;
  float width;
  float height;
  float scale_factor;
  uint32_t display_id;
  uint8_t bar_edge;
  uint8_t is_exact;
  uint8_t reserved0;
  uint8_t reserved1;
} NveDmLinuxSniTrayAnchorRect;

typedef struct NveDmLinuxSniTrayFrame {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  const uint8_t* rgba;
  size_t rgba_len;
} NveDmLinuxSniTrayFrame;

typedef struct NveDmLinuxSniItem {
  uint32_t id;
  uint32_t parent_id;
  uint8_t kind;
  uint8_t role;
  uint8_t enabled;
  uint8_t checked;
  uint16_t radio_group;
  const uint8_t* label;
  size_t label_len;
  const uint8_t* accelerator;
  size_t accelerator_len;
} NveDmLinuxSniItem;

typedef struct NveDmLinuxSniItemPatch {
  uint32_t item_id;
  uint8_t has_label;
  uint8_t has_enabled;
  uint8_t has_checked;
  uint8_t enabled;
  uint8_t checked;
  const uint8_t* label;
  size_t label_len;
} NveDmLinuxSniItemPatch;

typedef struct NveDmLinuxSniTraySpec {
  uint32_t tray_id;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
  const uint8_t* accessible_label;
  size_t accessible_label_len;
  const NveDmLinuxSniTrayFrame* frames;
  size_t frame_count;
  uint8_t is_template;
  uint8_t visible;
  uint8_t menu_on_left_click;
  const NveDmLinuxSniItem* menu_items;
  size_t menu_item_count;
} NveDmLinuxSniTraySpec;

typedef struct NveDmLinuxSniTrayPatch {
  uint32_t tray_id;
  uint8_t has_title;
  uint8_t has_tooltip;
  uint8_t has_visible;
  uint8_t visible;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
} NveDmLinuxSniTrayPatch;

typedef void (*nve_dm_linux_sni_activated_cb)(
    void* ctx,
    uint32_t tray_id,
    uint8_t trigger,
    const NveDmLinuxSniTrayAnchorRect* anchor);

typedef void (*nve_dm_linux_sni_menu_action_cb)(
    void* ctx,
    uint8_t source,
    uint32_t surface_id,
    uint32_t item_id);

typedef void (*nve_dm_linux_sni_availability_cb)(void* ctx, uint8_t available);

typedef struct NveDmLinuxSniCallbacks {
  void* ctx;
  nve_dm_linux_sni_activated_cb on_activated;
  nve_dm_linux_sni_menu_action_cb on_menu_action;
  nve_dm_linux_sni_availability_cb on_availability_changed;
} NveDmLinuxSniCallbacks;

typedef struct NveDmLinuxSni NveDmLinuxSni;

/* `own_main_loop = 0`: attaches to caller's thread-default GLib `GMainContext` (e.g. GTK4 main).
 * `own_main_loop = 1`: runs a dedicated private `GMainContext`/`GMainLoop` thread (e.g. `skia-shell`). */
NveDmLinuxSni* nve_dm_linux_sni_create(uint8_t own_main_loop, NveDmLinuxSniCallbacks callbacks);
void nve_dm_linux_sni_set_callbacks(NveDmLinuxSni* sni, NveDmLinuxSniCallbacks callbacks);

void nve_dm_linux_sni_start_watch(NveDmLinuxSni* sni);
void nve_dm_linux_sni_stop(NveDmLinuxSni* sni);
void nve_dm_linux_sni_destroy(NveDmLinuxSni* sni);

/* Lock-free atomic check — never performs synchronous D-Bus IPC. */
uint8_t nve_dm_linux_sni_watcher_present(const NveDmLinuxSni* sni);

int32_t nve_dm_linux_sni_set_tray_icon(NveDmLinuxSni* sni, const NveDmLinuxSniTraySpec* spec);
int32_t nve_dm_linux_sni_update_tray_icon(NveDmLinuxSni* sni, const NveDmLinuxSniTrayPatch* patch);
int32_t nve_dm_linux_sni_update_menu_item(NveDmLinuxSni* sni, const NveDmLinuxSniItemPatch* patch);
int32_t nve_dm_linux_sni_remove_tray_icon(NveDmLinuxSni* sni, uint32_t tray_id);
int32_t nve_dm_linux_sni_get_tray_anchor_rect(
    const NveDmLinuxSni* sni,
    uint32_t tray_id,
    NveDmLinuxSniTrayAnchorRect* out_rect);

#ifdef __cplusplus
}
#endif

#endif /* NVE_DESKTOP_MENU_LINUX_SNI_CORE_H */
