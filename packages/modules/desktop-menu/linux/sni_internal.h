/* Private header shared across Linux SNI / DBusMenu C translation units. */
#ifndef NV_DESKTOP_MENU_LINUX_SNI_INTERNAL_H
#define NV_DESKTOP_MENU_LINUX_SNI_INTERNAL_H

#include <nv/desktop_menu/linux/sni_core.h>
#include "../cxx/include/nv/desktop_menu/helpers_c.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef NV_DESKTOP_MENU_LINUX_HAS_GIO

#include <gio/gio.h>

#ifdef NV_DESKTOP_MENU_LINUX_RUST_BUILD
#define nv_dm_sni_is_wayland_session nv_dm_sni_rs_is_wayland_session
#define nv_dm_sni_dup_cstr nv_dm_sni_rs_dup_cstr
#define nv_dm_sni_free_frames nv_dm_sni_rs_free_frames
#define nv_dm_sni_free_menu_items nv_dm_sni_rs_free_menu_items
#define nv_dm_sni_free_tray_payload nv_dm_sni_rs_free_tray_payload
#define nv_dm_sni_clone_menu_items nv_dm_sni_rs_clone_menu_items
#define nv_dm_sni_ref nv_dm_sni_rs_ref
#define nv_dm_sni_unref nv_dm_sni_rs_unref
#define nv_dm_sni_current_tid nv_dm_sni_rs_current_tid
#define nv_dm_sni_find_tray_locked nv_dm_sni_rs_find_tray_locked
#define nv_dm_sni_emit_menu_action nv_dm_sni_rs_emit_menu_action
#define nv_dm_sni_register_with_watcher nv_dm_sni_rs_register_with_watcher
#define nv_dm_sni_start_watch_on_ctx nv_dm_sni_rs_start_watch_on_ctx
#define nv_dm_sni_free_obj_ctx nv_dm_sni_rs_free_obj_ctx
#define nv_dm_sni_dbusmenu_xml nv_dm_sni_rs_dbusmenu_xml
#define nv_dm_sni_dbusmenu_vtable nv_dm_sni_rs_dbusmenu_vtable
#define nv_dm_sni_set_tray_on_ctx nv_dm_sni_rs_set_tray_on_ctx
#define nv_dm_sni_update_tray_on_ctx nv_dm_sni_rs_update_tray_on_ctx
#define nv_dm_sni_update_menu_item_on_ctx nv_dm_sni_rs_update_menu_item_on_ctx
#define nv_dm_sni_remove_tray_on_ctx nv_dm_sni_rs_remove_tray_on_ctx
#endif

typedef struct SniFrameOwned {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  uint8_t* rgba;
  size_t rgba_len;
} SniFrameOwned;

typedef struct SniMenuItemOwned {
  uint32_t id;
  uint32_t parent_id;
  uint8_t kind;
  uint8_t role;
  uint8_t enabled;
  uint8_t checked;
  uint16_t radio_group;
  char* label;
} SniMenuItemOwned;

typedef struct SniTrayEntry {
  uint32_t tray_id;
  guint reg_id;
  guint menu_reg_id;
  char object_path[64];
  char menu_path[80];
  char* title;
  char* tooltip;
  char* accessible_label;
  uint8_t visible;
  uint8_t menu_on_left_click;
  SniFrameOwned frames[NV_DM_MAX_TRAY_ICON_FRAMES];
  size_t frame_count;
  SniMenuItemOwned* menu_items;
  size_t menu_item_count;
  uint32_t menu_revision;
  uint8_t has_last_pos;
  float last_x;
  float last_y;
} SniTrayEntry;

struct NvDmLinuxSni {
  GMutex mu;
  GCond cv;
  volatile gint refcount;
  volatile gint watcher_present;
  uint8_t own_main_loop;
  uint8_t alive;
  uint8_t loop_ready;
  NvDmCCbTracker cb_tracker;
  NvDmLinuxSniCallbacks callbacks;

  guint watch_id;
  GDBusConnection* dbus_conn;
  GDBusNodeInfo* sni_node_info;
  GDBusNodeInfo* menu_node_info;

  GMainContext* loop_ctx;
  GMainLoop* loop;
  GThread* loop_thread;

  SniTrayEntry* trays;
  size_t tray_count;
  size_t tray_cap;
};

typedef struct SniObjCtx {
  NvDmLinuxSni* sni;
  uint32_t tray_id;
} SniObjCtx;

uint8_t nv_dm_sni_is_wayland_session(void);
char* nv_dm_sni_dup_cstr(const uint8_t* ptr, size_t len);
void nv_dm_sni_free_frames(SniTrayEntry* e);
void nv_dm_sni_free_menu_items(SniMenuItemOwned* items, size_t count);
void nv_dm_sni_free_tray_payload(SniTrayEntry* e);
uint8_t nv_dm_sni_clone_menu_items(
    const NvDmLinuxSniItem* src,
    size_t count,
    SniMenuItemOwned** out_items);
NvDmLinuxSni* nv_dm_sni_ref(NvDmLinuxSni* sni);
void nv_dm_sni_unref(NvDmLinuxSni* sni);
uint64_t nv_dm_sni_current_tid(void);
SniTrayEntry* nv_dm_sni_find_tray_locked(const NvDmLinuxSni* sni, uint32_t tray_id);
void nv_dm_sni_emit_menu_action(NvDmLinuxSni* sni, uint32_t item_id);
void nv_dm_sni_register_with_watcher(GDBusConnection* conn, const char* obj_path);
void nv_dm_sni_start_watch_on_ctx(NvDmLinuxSni* sni);
void nv_dm_sni_free_obj_ctx(gpointer p);

const char* nv_dm_sni_dbusmenu_xml(void);
const GDBusInterfaceVTable* nv_dm_sni_dbusmenu_vtable(void);

int32_t nv_dm_sni_set_tray_on_ctx(NvDmLinuxSni* sni, const NvDmLinuxSniTraySpec* spec);
int32_t nv_dm_sni_update_tray_on_ctx(NvDmLinuxSni* sni, const NvDmLinuxSniTrayPatch* patch);
int32_t nv_dm_sni_update_menu_item_on_ctx(NvDmLinuxSni* sni, const NvDmLinuxSniItemPatch* patch);
int32_t nv_dm_sni_remove_tray_on_ctx(NvDmLinuxSni* sni, uint32_t tray_id);

#endif /* NV_DESKTOP_MENU_LINUX_HAS_GIO */

#endif /* NV_DESKTOP_MENU_LINUX_SNI_INTERNAL_H */
