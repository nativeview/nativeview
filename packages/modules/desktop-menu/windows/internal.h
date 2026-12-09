/* Private header shared across Win32 desktop-menu C11 translation units. */
#ifndef NV_DESKTOP_MENU_WIN_INTERNAL_H
#define NV_DESKTOP_MENU_WIN_INTERNAL_H

#include "core.h"
#include "../cxx/include/nv/desktop_menu/helpers_c.h"
#include <nv/os_modules/win_display_layout.h>

#include <math.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <shellapi.h>
#else
#include <pthread.h>
#endif

#ifdef NV_DESKTOP_MENU_WIN_RUST_BUILD
#define dm_lock dm_rs_lock
#define dm_unlock dm_rs_unlock
#define dm_wait_callbacks_locked dm_rs_wait_callbacks_locked
#define dm_emit_menu_action dm_rs_emit_menu_action
#define dm_emit_ctx_closed dm_rs_emit_ctx_closed
#define dm_emit_tray_activated dm_rs_emit_tray_activated
#define dm_emit_tray_availability dm_rs_emit_tray_availability
#define dm_free_host_storage dm_rs_free_host_storage
#define dm_dup_bytes dm_rs_dup_bytes
#define dm_free_item_list dm_rs_free_item_list
#define dm_free_tray_strings dm_rs_free_tray_strings
#define dm_clone_raw_items dm_rs_clone_raw_items
#define dm_clone_owned_items dm_rs_clone_owned_items
#define dm_item_view dm_rs_item_view
#define dm_build_accels dm_rs_build_accels
#define dm_find_window_locked dm_rs_find_window_locked
#define dm_get_or_add_window_locked dm_rs_get_or_add_window_locked
#define dm_find_tray_locked dm_rs_find_tray_locked
#define dm_find_tray_by_os_uid_locked dm_rs_find_tray_by_os_uid_locked
#define dm_alloc_os_uid_locked dm_rs_alloc_os_uid_locked
#define dm_get_or_add_tray_locked dm_rs_get_or_add_tray_locked
#define dm_push_pending_ctx_locked dm_rs_push_pending_ctx_locked
#define dm_take_pending_ctx_locked dm_rs_take_pending_ctx_locked
#define dm_free_pending_ctx dm_rs_free_pending_ctx
#define dm_apply_patch_to_owned dm_rs_apply_patch_to_owned
#define dm_toggle_item_list dm_rs_toggle_item_list
#define dm_retain dm_rs_retain
#define dm_release dm_rs_release
#define dm_taskbar_created_msg dm_rs_taskbar_created_msg
#define dm_comctl_fns dm_rs_comctl_fns
#define dm_get_monitor_dpi dm_rs_get_monitor_dpi
#define dm_get_sm_cxsmicon_for_dpi dm_rs_get_sm_cxsmicon_for_dpi
#define dm_utf8_to_wide dm_rs_utf8_to_wide
#define dm_fill_nid_tip dm_rs_fill_nid_tip
#define dm_build_hmenu dm_rs_build_hmenu
#define dm_patch_hmenu_item dm_rs_patch_hmenu_item
#define dm_build_haccel dm_rs_build_haccel
#define dm_track_ephemeral_popup dm_rs_track_ephemeral_popup
#define dm_find_ui_hwnd_locked dm_rs_find_ui_hwnd_locked
#define dm_run_on_ui_thread dm_rs_run_on_ui_thread
#define dm_pick_and_create_tray_icon dm_rs_pick_and_create_tray_icon
#define dm_compute_tray_anchor dm_rs_compute_tray_anchor
#define dm_set_notify_version_v4 dm_rs_set_notify_version_v4
#define dm_reregister_all_trays dm_rs_reregister_all_trays
#define dm_handle_tray_callback dm_rs_handle_tray_callback
#define dm_bound_subclass_proc dm_rs_bound_subclass_proc
#define dm_ensure_message_window dm_rs_ensure_message_window
#endif

enum {
  NV_WIN_VIRT_KEY = 0x01u,
  NV_WIN_VIRT_SHIFT = 0x04u,
  NV_WIN_VIRT_CONTROL = 0x08u,
  NV_WIN_VIRT_ALT = 0x10u,
};

#define NV_WIN_SUBCLASS_ID ((uintptr_t)0x4E56454Du)

typedef struct OwnedItem {
  uint32_t id;
  uint32_t parent_id;
  uint8_t kind;
  uint8_t role;
  uint8_t enabled;
  uint8_t checked;
  uint16_t radio_group;
  uint16_t cmd_id; /* 1..=2048 for leaf items, 0 for separator/submenu */
  uint8_t* label;
  size_t label_len;
  uint8_t* accelerator;
  size_t accelerator_len;
#ifdef _WIN32
  HMENU sub_parent;
  UINT sub_position;
#endif
} OwnedItem;

typedef struct OwnedItemList {
  OwnedItem* items;
  size_t count;
} OwnedItemList;

typedef struct WindowEntry {
  uint32_t surface_id;
  OwnedItemList menu;
  NvDmWinAccel* accels;
  size_t accel_count;
#ifdef _WIN32
  HWND hwnd;
  DWORD hwnd_tid;
  uint8_t subclassed;
  HMENU hmenu;
  HACCEL haccel;
#endif
} WindowEntry;

typedef struct TrayEntry {
  uint32_t tray_id;
  uint16_t os_uid;
  uint8_t v4_active;
  uint8_t* title;
  size_t title_len;
  uint8_t* tooltip;
  size_t tooltip_len;
  uint8_t* accessible_label;
  size_t accessible_label_len;
  uint8_t is_template;
  uint8_t visible;
  uint8_t menu_on_left_click;
  OwnedItemList menu;
#ifdef _WIN32
  HWND hwnd;
  HICON hicon;
#endif
} TrayEntry;

typedef struct PendingCtxEntry {
  uint64_t request_id;
  uint32_t target_surface_id;
  uint32_t surface_id;
  uint32_t reload_gen;
  float x;
  float y;
  OwnedItemList items;
} PendingCtxEntry;

struct NvDmWinHost {
#ifdef _WIN32
  LONG refcount;
  CRITICAL_SECTION mu;
  CONDITION_VARIABLE cv;
  HWND msg_hwnd;
  DWORD msg_hwnd_tid;
  ULONGLONG last_taskbar_rereg_tick;
#else
  pthread_mutex_t mu;
  pthread_cond_t cv;
#endif
  uint8_t own_message_window;
  uint8_t alive;
  uint16_t next_os_uid;
  NvDmCCbTracker cb_tracker;
  NvDmWinCallbacks callbacks;

  WindowEntry* windows;
  size_t window_count;
  size_t window_cap;

  TrayEntry* trays;
  size_t tray_count;
  size_t tray_cap;

  PendingCtxEntry* pending_ctx;
  size_t pending_ctx_count;
  size_t pending_ctx_cap;
};

/* --- Cross-platform lock, callback, and storage helpers --- */
void dm_lock(const NvDmWinHost* h);
void dm_unlock(const NvDmWinHost* h);
void dm_wait_callbacks_locked(NvDmWinHost* h);
void dm_emit_menu_action(
    NvDmWinHost* h,
    uint32_t sid,
    uint32_t rgen,
    uint8_t source,
    uint32_t target_sid,
    uint32_t iid);
void dm_emit_ctx_closed(NvDmWinHost* h, uint32_t sid, uint32_t rgen, uint64_t req_id);
void dm_emit_tray_activated(
    NvDmWinHost* h,
    uint32_t sid,
    uint32_t rgen,
    uint32_t tray_id,
    uint8_t trigger,
    const NvDmCTrayAnchorRect* anchor);
void dm_emit_tray_availability(NvDmWinHost* h, uint8_t available);
void dm_free_host_storage(NvDmWinHost* h);

uint8_t* dm_dup_bytes(const uint8_t* src, size_t len);
void dm_free_item_list(OwnedItemList* list);
void dm_free_tray_strings(TrayEntry* t);
uint8_t dm_clone_raw_items(const NvDmCItemView* src, size_t count, OwnedItemList* out);
NvDmCItemView dm_item_view(const OwnedItem* it);
void dm_build_accels(const OwnedItemList* list, NvDmWinAccel** out_arr, size_t* out_count);
WindowEntry* dm_find_window_locked(const NvDmWinHost* h, uint32_t sid);
WindowEntry* dm_get_or_add_window_locked(NvDmWinHost* h, uint32_t sid);
TrayEntry* dm_find_tray_locked(const NvDmWinHost* h, uint32_t tid);
TrayEntry* dm_find_tray_by_os_uid_locked(const NvDmWinHost* h, uint16_t os_uid);
uint16_t dm_alloc_os_uid_locked(NvDmWinHost* h);
#ifndef _WIN32
TrayEntry* dm_get_or_add_tray_locked(NvDmWinHost* h, uint32_t tid);
#endif
uint8_t dm_push_pending_ctx_locked(NvDmWinHost* h, const NvDmWinContextMenuReq* req);
uint8_t dm_take_pending_ctx_locked(
    NvDmWinHost* h,
    uint8_t match_id,
    uint64_t request_id,
    PendingCtxEntry* out);
void dm_free_pending_ctx(PendingCtxEntry* e);
void dm_apply_patch_to_owned(OwnedItem* it, const NvDmWinPatch* patch);
uint8_t dm_toggle_item_list(
    OwnedItemList* list,
    uint32_t item_id,
#ifdef _WIN32
    HMENU hmenu
#else
    void* hmenu
#endif
);

#ifdef _WIN32
typedef LRESULT(CALLBACK* NvSubclassProc)(
    HWND, UINT, WPARAM, LPARAM, UINT_PTR, DWORD_PTR);
typedef BOOL(WINAPI* NvSetWindowSubclassFn)(HWND, NvSubclassProc, UINT_PTR, DWORD_PTR);
typedef BOOL(WINAPI* NvRemoveWindowSubclassFn)(HWND, NvSubclassProc, UINT_PTR);
typedef LRESULT(WINAPI* NvDefSubclassProcFn)(HWND, UINT, WPARAM, LPARAM);

typedef struct ComctlFns {
  NvSetWindowSubclassFn set_fn;
  NvRemoveWindowSubclassFn remove_fn;
  NvDefSubclassProcFn def_fn;
} ComctlFns;

typedef struct DmInvokeTask {
  void (*fn)(void*);
  void* arg;
  uint8_t executed;
} DmInvokeTask;

uint8_t dm_clone_owned_items(const OwnedItemList* src, OwnedItemList* out);
void dm_retain(NvDmWinHost* h);
void dm_release(NvDmWinHost* h);
UINT dm_taskbar_created_msg(void);
const ComctlFns* dm_comctl_fns(void);
UINT dm_get_monitor_dpi(HMONITOR mon);
int dm_get_sm_cxsmicon_for_dpi(UINT dpi);
wchar_t* dm_utf8_to_wide(const char* utf8, size_t len);
void dm_fill_nid_tip(
    NOTIFYICONDATAW* nid,
    const uint8_t* tooltip,
    size_t tooltip_len,
    const uint8_t* accessible_label,
    size_t accessible_label_len);
HMENU dm_build_hmenu(OwnedItemList* list, uint8_t popup);
void dm_patch_hmenu_item(HMENU root, const OwnedItem* it, const NvDmWinPatch* patch);
HACCEL dm_build_haccel(const NvDmWinAccel* entries, size_t count);
uint8_t dm_track_ephemeral_popup(
    HWND hwnd,
    OwnedItemList* items,
    POINT pt,
    uint32_t* out_item_id,
    uint8_t* out_opened);
HWND dm_find_ui_hwnd_locked(const NvDmWinHost* h, uint32_t preferred_sid);
int32_t dm_run_on_ui_thread(HWND ui_hwnd, void (*fn)(void*), void* arg);
HICON dm_pick_and_create_tray_icon(
    const NvDmCTrayFrameView* frames,
    size_t frame_count,
    HWND hwnd);
uint8_t dm_compute_tray_anchor(
    HWND hwnd,
    uint16_t os_uid,
    uint8_t visible,
    const POINT* click_fallback_pt,
    NvDmCTrayAnchorRect* out);
uint8_t dm_set_notify_version_v4(HWND hwnd, uint16_t os_uid);
void dm_reregister_all_trays(NvDmWinHost* h, HWND fallback_hwnd);
uint8_t dm_handle_tray_callback(NvDmWinHost* h, HWND hwnd, WPARAM wp, LPARAM lp);
LRESULT CALLBACK dm_bound_subclass_proc(
    HWND hwnd,
    UINT msg,
    WPARAM wp,
    LPARAM lp,
    UINT_PTR id_subclass,
    DWORD_PTR ref_data);
HWND dm_ensure_message_window(NvDmWinHost* h, int32_t* out_err);
#endif /* _WIN32 */

#endif /* NV_DESKTOP_MENU_WIN_INTERNAL_H */
