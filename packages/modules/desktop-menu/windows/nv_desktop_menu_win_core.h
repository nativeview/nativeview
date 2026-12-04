/* Canonical Win32 + portable C11 desktop-menu core (`HMENU`, `HACCEL`, `TrackPopupMenuEx`,
 * `Shell_NotifyIconW` v4 + `TaskbarCreated` + `Shell_NotifyIconGetRect`, dynamic `comctl32` subclassing).
 * Compiled identically by CMake (`nv_desktop_menu_win`) and Cargo (`nativeview-desktop-menu` `build.rs`). */
#ifndef NV_DESKTOP_MENU_WIN_CORE_H
#define NV_DESKTOP_MENU_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_DM_WIN_OK_NONE 1
#define NV_DM_WIN_OK 0
#define NV_DM_WIN_UNSUPPORTED -2
#define NV_DM_WIN_INVALID_ARG -4
#define NV_DM_WIN_NOT_FOUND -5
#define NV_DM_WIN_CANCELLED -6
#define NV_DM_WIN_INTERNAL_ERROR -8

/* Custom Win32 messages (`WM_APP + 0x4E1..=0x4E3`). */
#define NV_DM_WIN_WM_SHOW_CONTEXT_MENU 0x84E1u
#define NV_DM_WIN_WM_TRAY_CALLBACK 0x84E2u
#define NV_DM_WIN_WM_MENU_INVOKE 0x84E3u

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_DESKTOP_MENU_WIN_RUST_BUILD
#define nv_dm_win_host_create nv_dm_win_rs_host_create
#define nv_dm_win_host_set_callbacks nv_dm_win_rs_host_set_callbacks
#define nv_dm_win_host_shutdown nv_dm_win_rs_host_shutdown
#define nv_dm_win_host_destroy nv_dm_win_rs_host_destroy
#define nv_dm_win_capabilities nv_dm_win_rs_capabilities
#define nv_dm_win_taskbar_created_msg nv_dm_win_rs_taskbar_created_msg
#define nv_dm_win_bind_window_hwnd nv_dm_win_rs_bind_window_hwnd
#define nv_dm_win_unbind_window_hwnd nv_dm_win_rs_unbind_window_hwnd
#define nv_dm_win_handle_window_message nv_dm_win_rs_handle_window_message
#define nv_dm_win_accelerator_table nv_dm_win_rs_accelerator_table
#define nv_dm_win_accelerator_table_for_hwnd nv_dm_win_rs_accelerator_table_for_hwnd
#define nv_dm_win_set_app_menu nv_dm_win_rs_set_app_menu
#define nv_dm_win_set_window_menu nv_dm_win_rs_set_window_menu
#define nv_dm_win_update_item nv_dm_win_rs_update_item
#define nv_dm_win_show_context_menu nv_dm_win_rs_show_context_menu
#define nv_dm_win_set_tray_icon nv_dm_win_rs_set_tray_icon
#define nv_dm_win_update_tray_icon nv_dm_win_rs_update_tray_icon
#define nv_dm_win_remove_tray_icon nv_dm_win_rs_remove_tray_icon
#define nv_dm_win_get_tray_anchor_rect nv_dm_win_rs_get_tray_anchor_rect
#define nv_dm_win_dispatch_command nv_dm_win_rs_dispatch_command
#define nv_dm_win_resolve_window_command_id nv_dm_win_rs_resolve_window_command_id
#define nv_dm_win_command_id_for_item nv_dm_win_rs_command_id_for_item
#define nv_dm_win_dispatch_tray_event nv_dm_win_rs_dispatch_tray_event
#define nv_dm_win_notify_context_menu_closed nv_dm_win_rs_notify_context_menu_closed
#define nv_dm_win_pop_pending_context_menu nv_dm_win_rs_pop_pending_context_menu
#define nv_dm_win_take_pending_context_menu nv_dm_win_rs_take_pending_context_menu
#define nv_dm_win_find_item nv_dm_win_rs_find_item
#define nv_dm_win_accelerator_entries nv_dm_win_rs_accelerator_entries
#define nv_dm_win_tray_count nv_dm_win_rs_tray_count
#define nv_dm_win_inspect_tray nv_dm_win_rs_inspect_tray
#endif

typedef struct NvDmWinCapabilities {
  uint8_t has_app_menu_bar;
  uint8_t has_window_menu_bar;
  uint8_t has_native_context_menu;
  uint8_t has_system_tray;
  uint8_t has_tray_title;
  uint8_t has_tray_anchor_rect;
  uint8_t has_tray_split_clicks;
  uint8_t reserved;
} NvDmWinCapabilities;

typedef struct NvDmWinTrayAnchorRect {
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
} NvDmWinTrayAnchorRect;

typedef struct NvDmWinItem {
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
} NvDmWinItem;

typedef struct NvDmWinPatch {
  uint32_t item_id;
  uint8_t has_label;
  uint8_t has_enabled;
  uint8_t has_checked;
  uint8_t enabled;
  uint8_t checked;
  const uint8_t* label;
  size_t label_len;
} NvDmWinPatch;

typedef struct NvDmWinContextMenuReq {
  uint64_t request_id;
  uint32_t target_surface_id;
  uint32_t surface_id;
  uint32_t reload_gen;
  float x;
  float y;
  const NvDmWinItem* items;
  size_t item_count;
} NvDmWinContextMenuReq;

typedef struct NvDmWinTrayFrame {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  const uint8_t* rgba;
  size_t rgba_len;
} NvDmWinTrayFrame;

typedef struct NvDmWinTraySpec {
  uint32_t tray_id;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
  const uint8_t* accessible_label;
  size_t accessible_label_len;
  const NvDmWinTrayFrame* frames;
  size_t frame_count;
  uint8_t is_template;
  uint8_t visible;
  uint8_t menu_on_left_click;
  const NvDmWinItem* menu_items;
  size_t menu_item_count;
} NvDmWinTraySpec;

typedef struct NvDmWinTrayPatch {
  uint32_t tray_id;
  uint8_t has_title;
  uint8_t has_tooltip;
  uint8_t has_visible;
  uint8_t visible;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
} NvDmWinTrayPatch;

typedef struct NvDmWinAccel {
  uint8_t virt_flags;
  uint16_t vk_code;
  uint16_t cmd_id;
} NvDmWinAccel;

typedef void (*nv_dm_win_menu_action_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint8_t source,
    uint32_t target_surface_id,
    uint32_t item_id);

typedef void (*nv_dm_win_ctx_closed_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint64_t request_id);

typedef void (*nv_dm_win_tray_activated_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t tray_id,
    uint8_t trigger,
    const NvDmWinTrayAnchorRect* anchor);

typedef void (*nv_dm_win_tray_availability_cb)(void* ctx, uint8_t available);

typedef void (*nv_dm_win_item_cb)(void* ctx, const NvDmWinItem* item);
typedef void (*nv_dm_win_pending_ctx_cb)(void* ctx, const NvDmWinContextMenuReq* req);
typedef void (*nv_dm_win_accels_cb)(void* ctx, const NvDmWinAccel* entries, size_t count);
typedef void (*nv_dm_win_str_cb)(void* ctx, const uint8_t* ptr, size_t len);

typedef struct NvDmWinCallbacks {
  void* ctx;
  nv_dm_win_menu_action_cb on_menu_action;
  nv_dm_win_ctx_closed_cb on_context_menu_closed;
  nv_dm_win_tray_activated_cb on_tray_activated;
  nv_dm_win_tray_availability_cb on_tray_availability_changed;
} NvDmWinCallbacks;

typedef struct NvDmWinHost NvDmWinHost;

/* `own_message_window = 1` for standalone hosts (`skia-shell` / `winit`: creates hidden top-level
 * utility window receiving `TaskbarCreated` and installs dynamic `comctl32` subclass on bound
 * windows); `0` for `windows-shell` (which routes messages through `nv_dm_win_handle_window_message`). */
NvDmWinHost* nv_dm_win_host_create(uint8_t own_message_window, NvDmWinCallbacks callbacks);
void nv_dm_win_host_set_callbacks(NvDmWinHost* host, NvDmWinCallbacks callbacks);
void nv_dm_win_host_shutdown(NvDmWinHost* host);
void nv_dm_win_host_destroy(NvDmWinHost* host);

void nv_dm_win_capabilities(const NvDmWinHost* host, NvDmWinCapabilities* out);

/* Returns the registered `TaskbarCreated` message ID on Win32 (0 on non-Win32). */
uint32_t nv_dm_win_taskbar_created_msg(void);

void nv_dm_win_bind_window_hwnd(NvDmWinHost* host, uint32_t surface_id, void* hwnd);
void nv_dm_win_unbind_window_hwnd(NvDmWinHost* host, uint32_t surface_id);

uint8_t nv_dm_win_handle_window_message(
    NvDmWinHost* host,
    uint32_t surface_id,
    void* hwnd,
    uint32_t msg,
    uintptr_t wp,
    intptr_t lp);

void* nv_dm_win_accelerator_table(const NvDmWinHost* host, uint32_t surface_id);
void* nv_dm_win_accelerator_table_for_hwnd(const NvDmWinHost* host, void* hwnd);

int32_t nv_dm_win_set_app_menu(
    NvDmWinHost* host,
    const NvDmWinItem* items,
    size_t item_count);

int32_t nv_dm_win_set_window_menu(
    NvDmWinHost* host,
    uint32_t surface_id,
    const NvDmWinItem* items,
    size_t item_count);

int32_t nv_dm_win_update_item(NvDmWinHost* host, const NvDmWinPatch* patch);

int32_t nv_dm_win_show_context_menu(
    NvDmWinHost* host,
    const NvDmWinContextMenuReq* req);

int32_t nv_dm_win_set_tray_icon(NvDmWinHost* host, const NvDmWinTraySpec* spec);

int32_t nv_dm_win_update_tray_icon(NvDmWinHost* host, const NvDmWinTrayPatch* patch);

int32_t nv_dm_win_remove_tray_icon(NvDmWinHost* host, uint32_t tray_id);

int32_t nv_dm_win_get_tray_anchor_rect(
    const NvDmWinHost* host,
    uint32_t tray_id,
    NvDmWinTrayAnchorRect* out_rect);

/* Portable dispatch & inspection helpers. */
uint8_t nv_dm_win_dispatch_command(
    NvDmWinHost* host,
    uint32_t target_surface_id,
    uint32_t item_id,
    uint8_t source,
    uint32_t surface_id,
    uint32_t reload_gen);

uint8_t nv_dm_win_resolve_window_command_id(
    const NvDmWinHost* host,
    uint32_t surface_id,
    uint16_t cmd_id,
    uint32_t* out_item_id);

uint8_t nv_dm_win_command_id_for_item(
    const NvDmWinHost* host,
    uint32_t surface_id,
    uint32_t item_id,
    uint16_t* out_cmd_id);

uint8_t nv_dm_win_dispatch_tray_event(
    NvDmWinHost* host,
    uint32_t tray_id,
    uint8_t trigger,
    const NvDmWinTrayAnchorRect* anchor);

void nv_dm_win_notify_context_menu_closed(
    NvDmWinHost* host,
    uint64_t request_id,
    uint32_t surface_id,
    uint32_t reload_gen);

uint8_t nv_dm_win_pop_pending_context_menu(
    NvDmWinHost* host,
    nv_dm_win_pending_ctx_cb cb,
    void* ctx);

uint8_t nv_dm_win_take_pending_context_menu(
    NvDmWinHost* host,
    uint64_t request_id,
    nv_dm_win_pending_ctx_cb cb,
    void* ctx);

/* `scope_kind`: 0 = any (windows then trays), 1 = window `scope_id`, 2 = tray `scope_id`. */
uint8_t nv_dm_win_find_item(
    const NvDmWinHost* host,
    uint8_t scope_kind,
    uint32_t scope_id,
    uint32_t item_id,
    nv_dm_win_item_cb cb,
    void* ctx);

void nv_dm_win_accelerator_entries(
    const NvDmWinHost* host,
    uint32_t surface_id,
    nv_dm_win_accels_cb cb,
    void* ctx);

size_t nv_dm_win_tray_count(const NvDmWinHost* host);

uint8_t nv_dm_win_inspect_tray(
    const NvDmWinHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    nv_dm_win_str_cb on_tooltip,
    void* tooltip_ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_DESKTOP_MENU_WIN_CORE_H */
