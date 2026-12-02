/* Canonical Win32 + portable C11 desktop-menu core (`HMENU`, `HACCEL`, `TrackPopupMenuEx`,
 * `Shell_NotifyIconW` v4 + `TaskbarCreated` + `Shell_NotifyIconGetRect`, dynamic `comctl32` subclassing).
 * Compiled identically by CMake (`nve_desktop_menu_win`) and Cargo (`nve-desktop-menu` `build.rs`). */
#ifndef NVE_DESKTOP_MENU_WIN_CORE_H
#define NVE_DESKTOP_MENU_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_DM_WIN_OK_NONE 1
#define NVE_DM_WIN_OK 0
#define NVE_DM_WIN_UNSUPPORTED -2
#define NVE_DM_WIN_INVALID_ARG -4
#define NVE_DM_WIN_NOT_FOUND -5
#define NVE_DM_WIN_CANCELLED -6
#define NVE_DM_WIN_INTERNAL_ERROR -8

/* Custom Win32 messages (`WM_APP + 0x4E1..=0x4E3`). */
#define NVE_DM_WIN_WM_SHOW_CONTEXT_MENU 0x84E1u
#define NVE_DM_WIN_WM_TRAY_CALLBACK 0x84E2u
#define NVE_DM_WIN_WM_MENU_INVOKE 0x84E3u

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_DESKTOP_MENU_WIN_RUST_BUILD
#define nve_dm_win_host_create nve_dm_win_rs_host_create
#define nve_dm_win_host_set_callbacks nve_dm_win_rs_host_set_callbacks
#define nve_dm_win_host_shutdown nve_dm_win_rs_host_shutdown
#define nve_dm_win_host_destroy nve_dm_win_rs_host_destroy
#define nve_dm_win_capabilities nve_dm_win_rs_capabilities
#define nve_dm_win_taskbar_created_msg nve_dm_win_rs_taskbar_created_msg
#define nve_dm_win_bind_window_hwnd nve_dm_win_rs_bind_window_hwnd
#define nve_dm_win_unbind_window_hwnd nve_dm_win_rs_unbind_window_hwnd
#define nve_dm_win_handle_window_message nve_dm_win_rs_handle_window_message
#define nve_dm_win_accelerator_table nve_dm_win_rs_accelerator_table
#define nve_dm_win_accelerator_table_for_hwnd nve_dm_win_rs_accelerator_table_for_hwnd
#define nve_dm_win_set_app_menu nve_dm_win_rs_set_app_menu
#define nve_dm_win_set_window_menu nve_dm_win_rs_set_window_menu
#define nve_dm_win_update_item nve_dm_win_rs_update_item
#define nve_dm_win_show_context_menu nve_dm_win_rs_show_context_menu
#define nve_dm_win_set_tray_icon nve_dm_win_rs_set_tray_icon
#define nve_dm_win_update_tray_icon nve_dm_win_rs_update_tray_icon
#define nve_dm_win_remove_tray_icon nve_dm_win_rs_remove_tray_icon
#define nve_dm_win_get_tray_anchor_rect nve_dm_win_rs_get_tray_anchor_rect
#define nve_dm_win_dispatch_command nve_dm_win_rs_dispatch_command
#define nve_dm_win_resolve_window_command_id nve_dm_win_rs_resolve_window_command_id
#define nve_dm_win_command_id_for_item nve_dm_win_rs_command_id_for_item
#define nve_dm_win_dispatch_tray_event nve_dm_win_rs_dispatch_tray_event
#define nve_dm_win_notify_context_menu_closed nve_dm_win_rs_notify_context_menu_closed
#define nve_dm_win_pop_pending_context_menu nve_dm_win_rs_pop_pending_context_menu
#define nve_dm_win_take_pending_context_menu nve_dm_win_rs_take_pending_context_menu
#define nve_dm_win_find_item nve_dm_win_rs_find_item
#define nve_dm_win_accelerator_entries nve_dm_win_rs_accelerator_entries
#define nve_dm_win_tray_count nve_dm_win_rs_tray_count
#define nve_dm_win_inspect_tray nve_dm_win_rs_inspect_tray
#endif

typedef struct NveDmWinCapabilities {
  uint8_t has_app_menu_bar;
  uint8_t has_window_menu_bar;
  uint8_t has_native_context_menu;
  uint8_t has_system_tray;
  uint8_t has_tray_title;
  uint8_t has_tray_anchor_rect;
  uint8_t has_tray_split_clicks;
  uint8_t reserved;
} NveDmWinCapabilities;

typedef struct NveDmWinTrayAnchorRect {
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
} NveDmWinTrayAnchorRect;

typedef struct NveDmWinItem {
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
} NveDmWinItem;

typedef struct NveDmWinPatch {
  uint32_t item_id;
  uint8_t has_label;
  uint8_t has_enabled;
  uint8_t has_checked;
  uint8_t enabled;
  uint8_t checked;
  const uint8_t* label;
  size_t label_len;
} NveDmWinPatch;

typedef struct NveDmWinContextMenuReq {
  uint64_t request_id;
  uint32_t target_surface_id;
  uint32_t surface_id;
  uint32_t reload_gen;
  float x;
  float y;
  const NveDmWinItem* items;
  size_t item_count;
} NveDmWinContextMenuReq;

typedef struct NveDmWinTrayFrame {
  uint32_t width;
  uint32_t height;
  uint16_t scale_x100;
  const uint8_t* rgba;
  size_t rgba_len;
} NveDmWinTrayFrame;

typedef struct NveDmWinTraySpec {
  uint32_t tray_id;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
  const uint8_t* accessible_label;
  size_t accessible_label_len;
  const NveDmWinTrayFrame* frames;
  size_t frame_count;
  uint8_t is_template;
  uint8_t visible;
  uint8_t menu_on_left_click;
  const NveDmWinItem* menu_items;
  size_t menu_item_count;
} NveDmWinTraySpec;

typedef struct NveDmWinTrayPatch {
  uint32_t tray_id;
  uint8_t has_title;
  uint8_t has_tooltip;
  uint8_t has_visible;
  uint8_t visible;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* tooltip;
  size_t tooltip_len;
} NveDmWinTrayPatch;

typedef struct NveDmWinAccel {
  uint8_t virt_flags;
  uint16_t vk_code;
  uint16_t cmd_id;
} NveDmWinAccel;

typedef void (*nve_dm_win_menu_action_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint8_t source,
    uint32_t target_surface_id,
    uint32_t item_id);

typedef void (*nve_dm_win_ctx_closed_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint64_t request_id);

typedef void (*nve_dm_win_tray_activated_cb)(
    void* ctx,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t tray_id,
    uint8_t trigger,
    const NveDmWinTrayAnchorRect* anchor);

typedef void (*nve_dm_win_tray_availability_cb)(void* ctx, uint8_t available);

typedef void (*nve_dm_win_item_cb)(void* ctx, const NveDmWinItem* item);
typedef void (*nve_dm_win_pending_ctx_cb)(void* ctx, const NveDmWinContextMenuReq* req);
typedef void (*nve_dm_win_accels_cb)(void* ctx, const NveDmWinAccel* entries, size_t count);
typedef void (*nve_dm_win_str_cb)(void* ctx, const uint8_t* ptr, size_t len);

typedef struct NveDmWinCallbacks {
  void* ctx;
  nve_dm_win_menu_action_cb on_menu_action;
  nve_dm_win_ctx_closed_cb on_context_menu_closed;
  nve_dm_win_tray_activated_cb on_tray_activated;
  nve_dm_win_tray_availability_cb on_tray_availability_changed;
} NveDmWinCallbacks;

typedef struct NveDmWinHost NveDmWinHost;

/* `own_message_window = 1` for standalone hosts (`skia-shell` / `winit`: creates hidden top-level
 * utility window receiving `TaskbarCreated` and installs dynamic `comctl32` subclass on bound
 * windows); `0` for `windows-shell` (which routes messages through `nve_dm_win_handle_window_message`). */
NveDmWinHost* nve_dm_win_host_create(uint8_t own_message_window, NveDmWinCallbacks callbacks);
void nve_dm_win_host_set_callbacks(NveDmWinHost* host, NveDmWinCallbacks callbacks);
void nve_dm_win_host_shutdown(NveDmWinHost* host);
void nve_dm_win_host_destroy(NveDmWinHost* host);

void nve_dm_win_capabilities(const NveDmWinHost* host, NveDmWinCapabilities* out);

/* Returns the registered `TaskbarCreated` message ID on Win32 (0 on non-Win32). */
uint32_t nve_dm_win_taskbar_created_msg(void);

void nve_dm_win_bind_window_hwnd(NveDmWinHost* host, uint32_t surface_id, void* hwnd);
void nve_dm_win_unbind_window_hwnd(NveDmWinHost* host, uint32_t surface_id);

uint8_t nve_dm_win_handle_window_message(
    NveDmWinHost* host,
    uint32_t surface_id,
    void* hwnd,
    uint32_t msg,
    uintptr_t wp,
    intptr_t lp);

void* nve_dm_win_accelerator_table(const NveDmWinHost* host, uint32_t surface_id);
void* nve_dm_win_accelerator_table_for_hwnd(const NveDmWinHost* host, void* hwnd);

int32_t nve_dm_win_set_app_menu(
    NveDmWinHost* host,
    const NveDmWinItem* items,
    size_t item_count);

int32_t nve_dm_win_set_window_menu(
    NveDmWinHost* host,
    uint32_t surface_id,
    const NveDmWinItem* items,
    size_t item_count);

int32_t nve_dm_win_update_item(NveDmWinHost* host, const NveDmWinPatch* patch);

int32_t nve_dm_win_show_context_menu(
    NveDmWinHost* host,
    const NveDmWinContextMenuReq* req);

int32_t nve_dm_win_set_tray_icon(NveDmWinHost* host, const NveDmWinTraySpec* spec);

int32_t nve_dm_win_update_tray_icon(NveDmWinHost* host, const NveDmWinTrayPatch* patch);

int32_t nve_dm_win_remove_tray_icon(NveDmWinHost* host, uint32_t tray_id);

int32_t nve_dm_win_get_tray_anchor_rect(
    const NveDmWinHost* host,
    uint32_t tray_id,
    NveDmWinTrayAnchorRect* out_rect);

/* Portable dispatch & inspection helpers. */
uint8_t nve_dm_win_dispatch_command(
    NveDmWinHost* host,
    uint32_t target_surface_id,
    uint32_t item_id,
    uint8_t source,
    uint32_t surface_id,
    uint32_t reload_gen);

uint8_t nve_dm_win_resolve_window_command_id(
    const NveDmWinHost* host,
    uint32_t surface_id,
    uint16_t cmd_id,
    uint32_t* out_item_id);

uint8_t nve_dm_win_command_id_for_item(
    const NveDmWinHost* host,
    uint32_t surface_id,
    uint32_t item_id,
    uint16_t* out_cmd_id);

uint8_t nve_dm_win_dispatch_tray_event(
    NveDmWinHost* host,
    uint32_t tray_id,
    uint8_t trigger,
    const NveDmWinTrayAnchorRect* anchor);

void nve_dm_win_notify_context_menu_closed(
    NveDmWinHost* host,
    uint64_t request_id,
    uint32_t surface_id,
    uint32_t reload_gen);

uint8_t nve_dm_win_pop_pending_context_menu(
    NveDmWinHost* host,
    nve_dm_win_pending_ctx_cb cb,
    void* ctx);

uint8_t nve_dm_win_take_pending_context_menu(
    NveDmWinHost* host,
    uint64_t request_id,
    nve_dm_win_pending_ctx_cb cb,
    void* ctx);

/* `scope_kind`: 0 = any (windows then trays), 1 = window `scope_id`, 2 = tray `scope_id`. */
uint8_t nve_dm_win_find_item(
    const NveDmWinHost* host,
    uint8_t scope_kind,
    uint32_t scope_id,
    uint32_t item_id,
    nve_dm_win_item_cb cb,
    void* ctx);

void nve_dm_win_accelerator_entries(
    const NveDmWinHost* host,
    uint32_t surface_id,
    nve_dm_win_accels_cb cb,
    void* ctx);

size_t nve_dm_win_tray_count(const NveDmWinHost* host);

uint8_t nve_dm_win_inspect_tray(
    const NveDmWinHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    nve_dm_win_str_cb on_tooltip,
    void* tooltip_ctx);

#ifdef __cplusplus
}
#endif

#endif /* NVE_DESKTOP_MENU_WIN_CORE_H */
