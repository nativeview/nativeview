/* Canonical pure-GIO `org.kde.StatusNotifierItem` + `com.canonical.dbusmenu` D-Bus system tray
 * core for Linux (zero GTK3, zero GTK UI dependency, zero `libappindicator` — preserves
 * `[INV:desktop-zero-gtk3-muda-tray-icon]`).
 * Shared by both `gtk-shell` (`NvDesktopMenuGtk.cpp`, `own_main_loop = 0`) and `skia-shell`
 * on Linux (`nativeview-desktop-menu` `build.rs` `cfg(nv_linux_gio)`, `own_main_loop = 1`). */
#ifndef NV_DESKTOP_MENU_LINUX_SNI_CORE_H
#define NV_DESKTOP_MENU_LINUX_SNI_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_DM_LINUX_OK_NONE 1
#define NV_DM_LINUX_OK 0
#define NV_DM_LINUX_UNSUPPORTED -2
#define NV_DM_LINUX_INVALID_ARG -4
#define NV_DM_LINUX_NOT_FOUND -5
#define NV_DM_LINUX_CANCELLED -6
#define NV_DM_LINUX_INTERNAL_ERROR -8

#ifdef NV_DESKTOP_MENU_LINUX_RUST_BUILD
#define nv_dm_linux_sni_create nv_dm_linux_sni_rs_create
#define nv_dm_linux_sni_set_callbacks nv_dm_linux_sni_rs_set_callbacks
#define nv_dm_linux_sni_start_watch nv_dm_linux_sni_rs_start_watch
#define nv_dm_linux_sni_stop nv_dm_linux_sni_rs_stop
#define nv_dm_linux_sni_destroy nv_dm_linux_sni_rs_destroy
#define nv_dm_linux_sni_watcher_present nv_dm_linux_sni_rs_watcher_present
#define nv_dm_linux_sni_set_tray_icon nv_dm_linux_sni_rs_set_tray_icon
#define nv_dm_linux_sni_update_tray_icon nv_dm_linux_sni_rs_update_tray_icon
#define nv_dm_linux_sni_update_menu_item nv_dm_linux_sni_rs_update_menu_item
#define nv_dm_linux_sni_remove_tray_icon nv_dm_linux_sni_rs_remove_tray_icon
#define nv_dm_linux_sni_get_tray_anchor_rect nv_dm_linux_sni_rs_get_tray_anchor_rect
#endif

typedef struct NvDmLinuxSniTrayAnchorRect {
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
} NvDmLinuxSniTrayAnchorRect;

typedef struct NvDmLinuxSniTrayFrame {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  const uint8_t* rgba;
  size_t rgba_len;
} NvDmLinuxSniTrayFrame;

typedef struct NvDmLinuxSniItem {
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
} NvDmLinuxSniItem;

typedef struct NvDmLinuxSniItemPatch {
  uint32_t item_id;
  uint8_t has_label;
  uint8_t has_enabled;
  uint8_t has_checked;
  uint8_t enabled;
  uint8_t checked;
  const uint8_t* label;
  size_t label_len;
} NvDmLinuxSniItemPatch;

typedef struct NvDmLinuxSniTraySpec {
  uint32_t tray_id;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
  const uint8_t* accessible_label;
  size_t accessible_label_len;
  const NvDmLinuxSniTrayFrame* frames;
  size_t frame_count;
  uint8_t is_template;
  uint8_t visible;
  uint8_t menu_on_left_click;
  const NvDmLinuxSniItem* menu_items;
  size_t menu_item_count;
} NvDmLinuxSniTraySpec;

typedef struct NvDmLinuxSniTrayPatch {
  uint32_t tray_id;
  uint8_t has_title;
  uint8_t has_tooltip;
  uint8_t has_visible;
  uint8_t visible;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
} NvDmLinuxSniTrayPatch;

typedef void (*nv_dm_linux_sni_activated_cb)(
    void* ctx,
    uint32_t tray_id,
    uint8_t trigger,
    const NvDmLinuxSniTrayAnchorRect* anchor);

typedef void (*nv_dm_linux_sni_menu_action_cb)(
    void* ctx,
    uint8_t source,
    uint32_t surface_id,
    uint32_t item_id);

typedef void (*nv_dm_linux_sni_availability_cb)(void* ctx, uint8_t available);

typedef struct NvDmLinuxSniCallbacks {
  void* ctx;
  nv_dm_linux_sni_activated_cb on_activated;
  nv_dm_linux_sni_menu_action_cb on_menu_action;
  nv_dm_linux_sni_availability_cb on_availability_changed;
} NvDmLinuxSniCallbacks;

typedef struct NvDmLinuxSni NvDmLinuxSni;

/* `own_main_loop = 0`: attaches to caller's thread-default GLib `GMainContext` (e.g. GTK4 main).
 * `own_main_loop = 1`: runs a dedicated private `GMainContext`/`GMainLoop` thread (e.g. `skia-shell`). */
NvDmLinuxSni* nv_dm_linux_sni_create(uint8_t own_main_loop, NvDmLinuxSniCallbacks callbacks);
void nv_dm_linux_sni_set_callbacks(NvDmLinuxSni* sni, NvDmLinuxSniCallbacks callbacks);

void nv_dm_linux_sni_start_watch(NvDmLinuxSni* sni);
void nv_dm_linux_sni_stop(NvDmLinuxSni* sni);
void nv_dm_linux_sni_destroy(NvDmLinuxSni* sni);

/* Lock-free atomic check — never performs synchronous D-Bus IPC. */
uint8_t nv_dm_linux_sni_watcher_present(const NvDmLinuxSni* sni);

int32_t nv_dm_linux_sni_set_tray_icon(NvDmLinuxSni* sni, const NvDmLinuxSniTraySpec* spec);
int32_t nv_dm_linux_sni_update_tray_icon(NvDmLinuxSni* sni, const NvDmLinuxSniTrayPatch* patch);
int32_t nv_dm_linux_sni_update_menu_item(NvDmLinuxSni* sni, const NvDmLinuxSniItemPatch* patch);
int32_t nv_dm_linux_sni_remove_tray_icon(NvDmLinuxSni* sni, uint32_t tray_id);
int32_t nv_dm_linux_sni_get_tray_anchor_rect(
    const NvDmLinuxSni* sni,
    uint32_t tray_id,
    NvDmLinuxSniTrayAnchorRect* out_rect);

#ifdef __cplusplus
}
#endif

#endif /* NV_DESKTOP_MENU_LINUX_SNI_CORE_H */
