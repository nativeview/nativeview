#include "nve_desktop_menu_win_core.h"
#include "../cxx/include/nve/desktop_menu/desktop_menu_helpers_c.h"
#include <nve/os_modules/win_display_layout.h>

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

_Static_assert(sizeof(NveDmWinCapabilities) == sizeof(NveDmCCapabilities),
               "NveDmWinCapabilities must match NveDmCCapabilities");
_Static_assert(sizeof(NveDmWinTrayAnchorRect) == sizeof(NveDmCTrayAnchorRect),
               "NveDmWinTrayAnchorRect must match NveDmCTrayAnchorRect");
_Static_assert(sizeof(NveDmWinItem) == sizeof(NveDmCItemView),
               "NveDmWinItem must match NveDmCItemView");
_Static_assert(offsetof(NveDmWinItem, id) == offsetof(NveDmCItemView, id), "id offset");
_Static_assert(offsetof(NveDmWinItem, accelerator_len) ==
                   offsetof(NveDmCItemView, accelerator_len),
               "accelerator_len offset");
_Static_assert(sizeof(NveDmWinTrayFrame) == sizeof(NveDmCTrayFrameView),
               "NveDmWinTrayFrame must match NveDmCTrayFrameView");
_Static_assert(sizeof(NveDmWinTrayPatch) == sizeof(NveDmCTrayPatchView),
               "NveDmWinTrayPatch must match NveDmCTrayPatchView");

enum {
  NVE_WIN_VIRT_KEY = 0x01u,
  NVE_WIN_VIRT_SHIFT = 0x04u,
  NVE_WIN_VIRT_CONTROL = 0x08u,
  NVE_WIN_VIRT_ALT = 0x10u,
};

#define NVE_WIN_SUBCLASS_ID ((uintptr_t)0x4E56454Du)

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
  NveDmWinAccel* accels;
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

struct NveDmWinHost {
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
  NveDmCCbTracker cb_tracker;
  NveDmWinCallbacks callbacks;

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

/* --- Cross-platform lock & refcount helpers --- */

static uint64_t dm_current_tid(void) {
#ifdef _WIN32
  return (uint64_t)GetCurrentThreadId();
#else
  return (uint64_t)(uintptr_t)pthread_self();
#endif
}

static void dm_lock(const NveDmWinHost* h) {
#ifdef _WIN32
  EnterCriticalSection(&((NveDmWinHost*)h)->mu);
#else
  pthread_mutex_lock(&((NveDmWinHost*)h)->mu);
#endif
}

static void dm_unlock(const NveDmWinHost* h) {
#ifdef _WIN32
  LeaveCriticalSection(&((NveDmWinHost*)h)->mu);
#else
  pthread_mutex_unlock(&((NveDmWinHost*)h)->mu);
#endif
}

static void dm_wait_callbacks_locked(NveDmWinHost* h) {
  uint64_t self = dm_current_tid();
  while (h->cb_tracker.in_flight > nve_dm_c_cb_self_depth(&h->cb_tracker, self)) {
#ifdef _WIN32
    SleepConditionVariableCS(&h->cv, &h->mu, INFINITE);
#else
    pthread_cond_wait(&h->cv, &h->mu);
#endif
  }
}

static void dm_wake_waiters_locked(NveDmWinHost* h) {
#ifdef _WIN32
  WakeAllConditionVariable(&h->cv);
#else
  pthread_cond_broadcast(&h->cv);
#endif
}

static void dm_mark_cb_enter_locked(NveDmWinHost* h) {
  nve_dm_c_cb_enter(&h->cb_tracker, dm_current_tid());
}

static void dm_mark_cb_exit(NveDmWinHost* h) {
  dm_lock(h);
  nve_dm_c_cb_leave(&h->cb_tracker, dm_current_tid());
  dm_wake_waiters_locked(h);
  dm_unlock(h);
}

static void dm_emit_menu_action(
    NveDmWinHost* h,
    uint32_t sid,
    uint32_t rgen,
    uint8_t source,
    uint32_t target_sid,
    uint32_t iid) {
  dm_lock(h);
  if (!h->alive || h->callbacks.on_menu_action == NULL) {
    dm_unlock(h);
    return;
  }
  nve_dm_win_menu_action_cb fn = h->callbacks.on_menu_action;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  fn(ctx, sid, rgen, source, target_sid, iid);
  dm_mark_cb_exit(h);
}

static void dm_emit_ctx_closed(NveDmWinHost* h, uint32_t sid, uint32_t rgen, uint64_t req_id) {
  dm_lock(h);
  if (!h->alive || h->callbacks.on_context_menu_closed == NULL) {
    dm_unlock(h);
    return;
  }
  nve_dm_win_ctx_closed_cb fn = h->callbacks.on_context_menu_closed;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  fn(ctx, sid, rgen, req_id);
  dm_mark_cb_exit(h);
}

static void dm_emit_tray_activated(
    NveDmWinHost* h,
    uint32_t sid,
    uint32_t rgen,
    uint32_t tray_id,
    uint8_t trigger,
    const NveDmWinTrayAnchorRect* anchor) {
  dm_lock(h);
  if (!h->alive || h->callbacks.on_tray_activated == NULL) {
    dm_unlock(h);
    return;
  }
  nve_dm_win_tray_activated_cb fn = h->callbacks.on_tray_activated;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  NveDmWinTrayAnchorRect zero_anchor;
  memset(&zero_anchor, 0, sizeof(zero_anchor));
  fn(ctx, sid, rgen, tray_id, trigger, anchor != NULL ? anchor : &zero_anchor);
  dm_mark_cb_exit(h);
}

static void dm_emit_tray_availability(NveDmWinHost* h, uint8_t available) {
  dm_lock(h);
  if (!h->alive || h->callbacks.on_tray_availability_changed == NULL) {
    dm_unlock(h);
    return;
  }
  nve_dm_win_tray_availability_cb fn = h->callbacks.on_tray_availability_changed;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  fn(ctx, available);
  dm_mark_cb_exit(h);
}

/* --- Owned item / vector utilities --- */

static uint8_t* dm_dup_bytes(const uint8_t* src, size_t len) {
  if (src == NULL || len == 0u) return NULL;
  uint8_t* p = (uint8_t*)malloc(len + 1u);
  if (p == NULL) return NULL;
  memcpy(p, src, len);
  p[len] = 0u;
  return p;
}

static void dm_free_item(OwnedItem* it) {
  free(it->label);
  free(it->accelerator);
  it->label = NULL;
  it->accelerator = NULL;
  it->label_len = 0u;
  it->accelerator_len = 0u;
}

static void dm_free_item_list(OwnedItemList* list) {
  if (list->items != NULL) {
    for (size_t i = 0u; i < list->count; ++i) {
      dm_free_item(&list->items[i]);
    }
    free(list->items);
  }
  list->items = NULL;
  list->count = 0u;
}

static void dm_free_tray_strings(TrayEntry* t) {
  free(t->title);
  free(t->tooltip);
  free(t->accessible_label);
  t->title = NULL;
  t->title_len = 0u;
  t->tooltip = NULL;
  t->tooltip_len = 0u;
  t->accessible_label = NULL;
  t->accessible_label_len = 0u;
}

static uint8_t dm_clone_raw_items(const NveDmWinItem* src, size_t count, OwnedItemList* out) {
  out->items = NULL;
  out->count = 0u;
  if (count == 0u) return 1u;
  OwnedItem* arr = (OwnedItem*)calloc(count, sizeof(OwnedItem));
  if (arr == NULL) return 0u;
  uint16_t next_cmd = 1u;
  for (size_t i = 0u; i < count; ++i) {
    arr[i].id = src[i].id;
    arr[i].parent_id = src[i].parent_id;
    arr[i].kind = src[i].kind;
    arr[i].role = src[i].role;
    arr[i].enabled = src[i].enabled != 0u ? 1u : 0u;
    arr[i].checked = src[i].checked != 0u ? 1u : 0u;
    arr[i].radio_group = src[i].radio_group;
    if (src[i].kind != NVE_DM_KIND_SEPARATOR && src[i].kind != NVE_DM_KIND_SUBMENU) {
      arr[i].cmd_id = next_cmd++;
    }
    if (src[i].label_len > 0u) {
      arr[i].label = dm_dup_bytes(src[i].label, src[i].label_len);
      if (arr[i].label == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
      arr[i].label_len = src[i].label_len;
    }
    if (src[i].accelerator_len > 0u) {
      arr[i].accelerator = dm_dup_bytes(src[i].accelerator, src[i].accelerator_len);
      if (arr[i].accelerator == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
      arr[i].accelerator_len = src[i].accelerator_len;
    }
  }
  out->items = arr;
  out->count = count;
  return 1u;
}

#ifdef _WIN32
static uint8_t dm_clone_owned_items(const OwnedItemList* src, OwnedItemList* out) {
  out->items = NULL;
  out->count = 0u;
  if (src->count == 0u) return 1u;
  OwnedItem* arr = (OwnedItem*)calloc(src->count, sizeof(OwnedItem));
  if (arr == NULL) return 0u;
  for (size_t i = 0u; i < src->count; ++i) {
    arr[i] = src->items[i];
    arr[i].label = NULL;
    arr[i].accelerator = NULL;
    arr[i].sub_parent = NULL;
    arr[i].sub_position = 0u;
    if (src->items[i].label_len > 0u) {
      arr[i].label = dm_dup_bytes(src->items[i].label, src->items[i].label_len);
      if (arr[i].label == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
    }
    if (src->items[i].accelerator_len > 0u) {
      arr[i].accelerator = dm_dup_bytes(src->items[i].accelerator, src->items[i].accelerator_len);
      if (arr[i].accelerator == NULL) {
        out->items = arr;
        out->count = i + 1u;
        dm_free_item_list(out);
        return 0u;
      }
    }
  }
  out->items = arr;
  out->count = src->count;
  return 1u;
}
#endif

static NveDmWinItem dm_item_view(const OwnedItem* it) {
  NveDmWinItem v;
  v.id = it->id;
  v.parent_id = it->parent_id;
  v.kind = it->kind;
  v.role = it->role;
  v.enabled = it->enabled;
  v.checked = it->checked;
  v.radio_group = it->radio_group;
  v.label = it->label;
  v.label_len = it->label_len;
  v.accelerator = it->accelerator;
  v.accelerator_len = it->accelerator_len;
  return v;
}

static void dm_build_accels(const OwnedItemList* list, NveDmWinAccel** out_arr, size_t* out_count) {
  *out_arr = NULL;
  *out_count = 0u;
  if (list->count == 0u) return;
  NveDmWinAccel* arr = (NveDmWinAccel*)malloc(list->count * sizeof(NveDmWinAccel));
  if (arr == NULL) return;
  size_t n = 0u;
  for (size_t i = 0u; i < list->count; ++i) {
    const OwnedItem* it = &list->items[i];
    if (it->cmd_id == 0u || it->accelerator_len == 0u) continue;
    NveDmCParsedAccel parsed;
    if (!nve_dm_c_parse_accelerator(it->accelerator, it->accelerator_len, &parsed)) continue;
    uint16_t vk = nve_dm_c_accel_win_vk(&parsed);
    if (vk == 0u) continue;
    uint8_t flags = NVE_WIN_VIRT_KEY;
    if (parsed.ctrl || parsed.cmd_or_ctrl) flags |= NVE_WIN_VIRT_CONTROL;
    if (parsed.shift) flags |= NVE_WIN_VIRT_SHIFT;
    if (parsed.alt) flags |= NVE_WIN_VIRT_ALT;
    arr[n].virt_flags = flags;
    arr[n].vk_code = vk;
    arr[n].cmd_id = it->cmd_id;
    n += 1u;
  }
  if (n == 0u) {
    free(arr);
    return;
  }
  *out_arr = arr;
  *out_count = n;
}

static WindowEntry* dm_find_window_locked(const NveDmWinHost* h, uint32_t sid) {
  return (WindowEntry*)nve_dm_c_find_u32_entry(
      h->windows, h->window_count, sizeof(WindowEntry), offsetof(WindowEntry, surface_id), sid);
}

static WindowEntry* dm_get_or_add_window_locked(NveDmWinHost* h, uint32_t sid) {
  WindowEntry* e = dm_find_window_locked(h, sid);
  if (e != NULL) return e;
  if (h->window_count == h->window_cap) {
    size_t ncap = h->window_cap == 0u ? 4u : h->window_cap * 2u;
    WindowEntry* next = (WindowEntry*)realloc(h->windows, ncap * sizeof(WindowEntry));
    if (next == NULL) return NULL;
    h->windows = next;
    h->window_cap = ncap;
  }
  e = &h->windows[h->window_count++];
  memset(e, 0, sizeof(*e));
  e->surface_id = sid;
  return e;
}

static TrayEntry* dm_find_tray_locked(const NveDmWinHost* h, uint32_t tid) {
  return (TrayEntry*)nve_dm_c_find_u32_entry(
      h->trays, h->tray_count, sizeof(TrayEntry), offsetof(TrayEntry, tray_id), tid);
}

static TrayEntry* dm_find_tray_by_os_uid_locked(const NveDmWinHost* h, uint16_t os_uid) {
  if (os_uid == 0u) return NULL;
  for (size_t i = 0u; i < h->tray_count; ++i) {
    if (h->trays[i].os_uid == os_uid) return &h->trays[i];
  }
  return NULL;
}

static uint16_t dm_alloc_os_uid_locked(NveDmWinHost* h) {
  uint32_t cand = h->next_os_uid != 0u ? (uint32_t)h->next_os_uid : 1u;
  for (uint32_t attempts = 0u; attempts < 65535u; ++attempts) {
    uint16_t uid = (uint16_t)cand;
    cand = (cand >= 65535u) ? 1u : (cand + 1u);
    if (dm_find_tray_by_os_uid_locked(h, uid) == NULL) {
      h->next_os_uid = (uint16_t)cand;
      return uid;
    }
  }
  return 0u;
}

#ifndef _WIN32
static TrayEntry* dm_get_or_add_tray_locked(NveDmWinHost* h, uint32_t tid) {
  TrayEntry* e = dm_find_tray_locked(h, tid);
  if (e != NULL) return e;
  uint16_t os_uid = dm_alloc_os_uid_locked(h);
  if (os_uid == 0u) return NULL;
  if (h->tray_count == h->tray_cap) {
    size_t ncap = h->tray_cap == 0u ? 4u : h->tray_cap * 2u;
    TrayEntry* next = (TrayEntry*)realloc(h->trays, ncap * sizeof(TrayEntry));
    if (next == NULL) return NULL;
    h->trays = next;
    h->tray_cap = ncap;
  }
  e = &h->trays[h->tray_count++];
  memset(e, 0, sizeof(*e));
  e->tray_id = tid;
  e->os_uid = os_uid;
  e->visible = 1u;
  return e;
}
#endif

static uint8_t dm_push_pending_ctx_locked(NveDmWinHost* h, const NveDmWinContextMenuReq* req) {
  if (h->pending_ctx_count == h->pending_ctx_cap) {
    size_t ncap = h->pending_ctx_cap == 0u ? 4u : h->pending_ctx_cap * 2u;
    PendingCtxEntry* next =
        (PendingCtxEntry*)realloc(h->pending_ctx, ncap * sizeof(PendingCtxEntry));
    if (next == NULL) return 0u;
    h->pending_ctx = next;
    h->pending_ctx_cap = ncap;
  }
  PendingCtxEntry* e = &h->pending_ctx[h->pending_ctx_count];
  memset(e, 0, sizeof(*e));
  e->request_id = req->request_id;
  e->target_surface_id = req->target_surface_id;
  e->surface_id = req->surface_id;
  e->reload_gen = req->reload_gen;
  e->x = req->x;
  e->y = req->y;
  if (!dm_clone_raw_items(req->items, req->item_count, &e->items)) return 0u;
  h->pending_ctx_count += 1u;
  return 1u;
}

static uint8_t dm_take_pending_ctx_locked(
    NveDmWinHost* h,
    uint8_t match_id,
    uint64_t request_id,
    PendingCtxEntry* out) {
  for (size_t i = 0u; i < h->pending_ctx_count; ++i) {
    if (!match_id || h->pending_ctx[i].request_id == request_id) {
      *out = h->pending_ctx[i];
      if (i + 1u < h->pending_ctx_count) {
        memmove(&h->pending_ctx[i], &h->pending_ctx[i + 1u],
                (h->pending_ctx_count - i - 1u) * sizeof(PendingCtxEntry));
      }
      h->pending_ctx_count -= 1u;
      return 1u;
    }
  }
  return 0u;
}

static void dm_free_pending_ctx(PendingCtxEntry* e) {
  dm_free_item_list(&e->items);
}

static void dm_apply_patch_to_owned(OwnedItem* it, const NveDmWinPatch* patch) {
  if (patch->has_label != 0u) {
    free(it->label);
    it->label = dm_dup_bytes(patch->label, patch->label_len);
    it->label_len = it->label != NULL ? patch->label_len : 0u;
  }
  if (patch->has_enabled != 0u) it->enabled = patch->enabled != 0u ? 1u : 0u;
  if (patch->has_checked != 0u) it->checked = patch->checked != 0u ? 1u : 0u;
}

static uint8_t dm_toggle_item_list(
    OwnedItemList* list,
    uint32_t item_id,
#ifdef _WIN32
    HMENU hmenu
#else
    void* hmenu
#endif
) {
#ifndef _WIN32
  (void)hmenu;
#endif
  for (size_t i = 0u; i < list->count; ++i) {
    OwnedItem* it = &list->items[i];
    if (it->id != item_id) continue;
    if (it->kind == NVE_DM_KIND_CHECKBOX) {
      it->checked = it->checked ? 0u : 1u;
#ifdef _WIN32
      if (hmenu != NULL && it->cmd_id != 0u) {
        (void)CheckMenuItem(hmenu, it->cmd_id,
                            MF_BYCOMMAND | (it->checked ? MF_CHECKED : MF_UNCHECKED));
      }
#endif
    } else if (it->kind == NVE_DM_KIND_RADIO) {
      uint32_t parent_id = it->parent_id;
      uint16_t group = it->radio_group;
      for (size_t j = 0u; j < list->count; ++j) {
        OwnedItem* sib = &list->items[j];
        if (sib->kind == NVE_DM_KIND_RADIO && sib->parent_id == parent_id &&
            (group == 0u ? sib->id == item_id : sib->radio_group == group)) {
          sib->checked = (sib->id == item_id) ? 1u : 0u;
#ifdef _WIN32
          if (hmenu != NULL && sib->cmd_id != 0u) {
            (void)CheckMenuItem(hmenu, sib->cmd_id,
                                MF_BYCOMMAND | (sib->checked ? MF_CHECKED : MF_UNCHECKED));
          }
#endif
        }
      }
    }
    return 1u;
  }
  return 0u;
}

static void dm_free_host_storage(NveDmWinHost* h) {
  for (size_t i = 0u; i < h->window_count; ++i) {
    dm_free_item_list(&h->windows[i].menu);
    free(h->windows[i].accels);
  }
  free(h->windows);
  for (size_t i = 0u; i < h->tray_count; ++i) {
    dm_free_tray_strings(&h->trays[i]);
    dm_free_item_list(&h->trays[i].menu);
  }
  free(h->trays);
  for (size_t i = 0u; i < h->pending_ctx_count; ++i) {
    dm_free_pending_ctx(&h->pending_ctx[i]);
  }
  free(h->pending_ctx);
  nve_dm_c_cb_tracker_destroy(&h->cb_tracker);
#ifdef _WIN32
  DeleteCriticalSection(&h->mu);
#else
  pthread_cond_destroy(&h->cv);
  pthread_mutex_destroy(&h->mu);
#endif
  free(h);
}

#ifdef _WIN32

static void dm_retain(NveDmWinHost* h) {
  InterlockedIncrement(&h->refcount);
}

static void dm_release(NveDmWinHost* h) {
  if (h != NULL && InterlockedDecrement(&h->refcount) == 0) {
    dm_free_host_storage(h);
  }
}

/* --- TaskbarCreated registered message --- */

static INIT_ONCE g_taskbar_msg_once = INIT_ONCE_STATIC_INIT;
static UINT g_taskbar_created_msg = 0u;

static BOOL CALLBACK dm_init_taskbar_msg_once(PINIT_ONCE once, PVOID param, PVOID* ctx) {
  (void)once;
  (void)param;
  (void)ctx;
  g_taskbar_created_msg = RegisterWindowMessageW(L"TaskbarCreated");
  return TRUE;
}

static UINT dm_taskbar_created_msg(void) {
  InitOnceExecuteOnce(&g_taskbar_msg_once, dm_init_taskbar_msg_once, NULL, NULL);
  return g_taskbar_created_msg;
}

/* --- Dynamic comctl32 & DPI proc loaders (MSVC /W4 /WX clean union casts) --- */

typedef LRESULT(CALLBACK* NveSubclassProc)(
    HWND, UINT, WPARAM, LPARAM, UINT_PTR, DWORD_PTR);
typedef BOOL(WINAPI* NveSetWindowSubclassFn)(HWND, NveSubclassProc, UINT_PTR, DWORD_PTR);
typedef BOOL(WINAPI* NveRemoveWindowSubclassFn)(HWND, NveSubclassProc, UINT_PTR);
typedef LRESULT(WINAPI* NveDefSubclassProcFn)(HWND, UINT, WPARAM, LPARAM);
typedef int(WINAPI* NveGetSystemMetricsForDpiFn)(int, UINT);
typedef HRESULT(WINAPI* NveGetDpiForMonitorFn)(HMONITOR, int, UINT*, UINT*);

typedef struct ComctlFns {
  NveSetWindowSubclassFn set_fn;
  NveRemoveWindowSubclassFn remove_fn;
  NveDefSubclassProcFn def_fn;
} ComctlFns;

static INIT_ONCE g_comctl_once = INIT_ONCE_STATIC_INIT;
static ComctlFns g_comctl = {NULL, NULL, NULL};

static INIT_ONCE g_dpi_once = INIT_ONCE_STATIC_INIT;
static NveGetSystemMetricsForDpiFn g_get_metrics_for_dpi = NULL;
static NveGetDpiForMonitorFn g_get_dpi_for_monitor = NULL;

static FARPROC dm_resolve_proc(HMODULE mod, const char* name, WORD ordinal) {
  FARPROC p = GetProcAddress(mod, name);
  if (p == NULL && ordinal != 0u) {
    p = GetProcAddress(mod, MAKEINTRESOURCEA(ordinal));
  }
  return p;
}

static BOOL CALLBACK dm_init_comctl_once(PINIT_ONCE once, PVOID param, PVOID* ctx) {
  (void)once;
  (void)param;
  (void)ctx;
  HMODULE mod = LoadLibraryW(L"comctl32.dll");
  if (mod == NULL) return TRUE;
  FARPROC s = dm_resolve_proc(mod, "SetWindowSubclass", 410u);
  FARPROC r = dm_resolve_proc(mod, "RemoveWindowSubclass", 412u);
  FARPROC d = dm_resolve_proc(mod, "DefSubclassProc", 413u);
  if (s != NULL && r != NULL && d != NULL) {
    union { FARPROC raw; NveSetWindowSubclassFn fn; } su;
    union { FARPROC raw; NveRemoveWindowSubclassFn fn; } ru;
    union { FARPROC raw; NveDefSubclassProcFn fn; } du;
    su.raw = s;
    ru.raw = r;
    du.raw = d;
    g_comctl.set_fn = su.fn;
    g_comctl.remove_fn = ru.fn;
    g_comctl.def_fn = du.fn;
  } else {
    FreeLibrary(mod);
  }
  return TRUE;
}

static const ComctlFns* dm_comctl_fns(void) {
  InitOnceExecuteOnce(&g_comctl_once, dm_init_comctl_once, NULL, NULL);
  return g_comctl.set_fn != NULL ? &g_comctl : NULL;
}

static BOOL CALLBACK dm_init_dpi_once(PINIT_ONCE once, PVOID param, PVOID* ctx) {
  (void)once;
  (void)param;
  (void)ctx;
  HMODULE user32 = GetModuleHandleW(L"user32.dll");
  if (user32 != NULL) {
    FARPROC p = dm_resolve_proc(user32, "GetSystemMetricsForDpi", 0u);
    if (p != NULL) {
      union { FARPROC raw; NveGetSystemMetricsForDpiFn fn; } u;
      u.raw = p;
      g_get_metrics_for_dpi = u.fn;
    }
  }
  HMODULE shcore = LoadLibraryW(L"shcore.dll");
  if (shcore != NULL) {
    FARPROC p = dm_resolve_proc(shcore, "GetDpiForMonitor", 0u);
    if (p != NULL) {
      union { FARPROC raw; NveGetDpiForMonitorFn fn; } u;
      u.raw = p;
      g_get_dpi_for_monitor = u.fn;
    } else {
      FreeLibrary(shcore);
    }
  }
  return TRUE;
}

static UINT dm_get_monitor_dpi(HMONITOR mon) {
  InitOnceExecuteOnce(&g_dpi_once, dm_init_dpi_once, NULL, NULL);
  if (mon != NULL && g_get_dpi_for_monitor != NULL) {
    UINT dx = 96u;
    UINT dy = 96u;
    if (SUCCEEDED(g_get_dpi_for_monitor(mon, 0 /* MDT_EFFECTIVE_DPI */, &dx, &dy)) && dx > 0u) {
      return dx;
    }
  }
  return 96u;
}

static int dm_get_sm_cxsmicon_for_dpi(UINT dpi) {
  InitOnceExecuteOnce(&g_dpi_once, dm_init_dpi_once, NULL, NULL);
  int sz = 0;
  if (g_get_metrics_for_dpi != NULL && dpi > 0u) {
    sz = g_get_metrics_for_dpi(SM_CXSMICON, dpi);
  }
  if (sz <= 0) sz = GetSystemMetrics(SM_CXSMICON);
  return sz > 0 ? sz : 16;
}

/* --- Win32 UTF-16, HMENU, HACCEL, HICON, Tray anchor helpers --- */

static wchar_t* dm_utf8_to_wide(const char* utf8, size_t len) {
  if (utf8 == NULL || len == 0u) {
    return (wchar_t*)calloc(1u, sizeof(wchar_t));
  }
  int needed = MultiByteToWideChar(CP_UTF8, 0, utf8, (int)len, NULL, 0);
  if (needed <= 0) {
    return (wchar_t*)calloc(1u, sizeof(wchar_t));
  }
  wchar_t* out = (wchar_t*)malloc(((size_t)needed + 1u) * sizeof(wchar_t));
  if (out == NULL) return NULL;
  MultiByteToWideChar(CP_UTF8, 0, utf8, (int)len, out, needed);
  out[needed] = L'\0';
  return out;
}

static void dm_fill_nid_tip(
    NOTIFYICONDATAW* nid,
    const uint8_t* tooltip,
    size_t tooltip_len,
    const uint8_t* accessible_label,
    size_t accessible_label_len) {
  const uint8_t* src = tooltip_len > 0u ? tooltip : accessible_label;
  size_t src_len = tooltip_len > 0u ? tooltip_len : accessible_label_len;
  nid->szTip[0] = L'\0';
  if (src == NULL || src_len == 0u) return;
  wchar_t* wtip = dm_utf8_to_wide((const char*)src, src_len);
  if (wtip != NULL) {
    size_t wlen = wcslen(wtip);
    size_t copy_n = wlen < 127u ? wlen : 127u;
    memcpy(nid->szTip, wtip, copy_n * sizeof(wchar_t));
    nid->szTip[copy_n] = L'\0';
    free(wtip);
  }
}

static wchar_t* dm_format_win_label(const OwnedItem* it, uint8_t with_accel) {
  const char* raw = (const char*)it->label;
  size_t raw_len = it->label_len;
  if (raw_len == 0u && it->kind == NVE_DM_KIND_PREDEFINED) {
    raw = nve_dm_c_predefined_default_label(it->role);
    raw_len = strlen(raw);
  }
  char accel_buf[64];
  size_t accel_len = 0u;
  if (with_accel && it->accelerator_len > 0u) {
    NveDmCParsedAccel parsed;
    if (nve_dm_c_parse_accelerator(it->accelerator, it->accelerator_len, &parsed)) {
      accel_len = nve_dm_c_format_accel_non_macos(&parsed, accel_buf, sizeof(accel_buf));
    }
  }
  size_t amp_count = 0u;
  for (size_t i = 0u; i < raw_len; ++i) {
    if (raw[i] == '&') amp_count += 1u;
  }
  size_t utf8_len = raw_len + amp_count + (accel_len > 0u ? (1u + accel_len) : 0u);
  char* utf8 = (char*)malloc(utf8_len + 1u);
  if (utf8 == NULL) return NULL;
  size_t pos = 0u;
  for (size_t i = 0u; i < raw_len; ++i) {
    if (raw[i] == '&') utf8[pos++] = '&';
    utf8[pos++] = raw[i];
  }
  if (accel_len > 0u) {
    utf8[pos++] = '\t';
    memcpy(utf8 + pos, accel_buf, accel_len);
    pos += accel_len;
  }
  utf8[pos] = '\0';
  wchar_t* wide = dm_utf8_to_wide(utf8, pos);
  free(utf8);
  return wide;
}

static HMENU dm_build_hmenu(OwnedItemList* list, uint8_t popup) {
  HMENU root = popup ? CreatePopupMenu() : CreateMenu();
  if (root == NULL) return NULL;

  typedef struct ParentMap {
    uint32_t id;
    HMENU hmenu;
  } ParentMap;
  ParentMap* parents = (ParentMap*)malloc((list->count + 1u) * sizeof(ParentMap));
  if (parents == NULL) {
    DestroyMenu(root);
    return NULL;
  }
  size_t parent_n = 1u;
  parents[0].id = 0u;
  parents[0].hmenu = root;

  for (size_t i = 0u; i < list->count; ++i) {
    OwnedItem* it = &list->items[i];
    HMENU parent = NULL;
    for (size_t p = 0u; p < parent_n; ++p) {
      if (parents[p].id == it->parent_id) {
        parent = parents[p].hmenu;
        break;
      }
    }
    if (parent == NULL) {
      free(parents);
      DestroyMenu(root);
      return NULL;
    }
    if (it->kind == NVE_DM_KIND_SEPARATOR) {
      AppendMenuW(parent, MF_SEPARATOR, 0u, NULL);
    } else if (it->kind == NVE_DM_KIND_SUBMENU) {
      HMENU sub = CreatePopupMenu();
      if (sub == NULL) {
        free(parents);
        DestroyMenu(root);
        return NULL;
      }
      int raw_cnt = GetMenuItemCount(parent);
      UINT pos = raw_cnt > 0 ? (UINT)raw_cnt : 0u;
      wchar_t* wlbl = dm_format_win_label(it, 0u);
      UINT flags = MF_POPUP | MF_STRING | (it->enabled ? MF_ENABLED : MF_GRAYED);
      AppendMenuW(parent, flags, (UINT_PTR)sub, wlbl != NULL ? wlbl : L"");
      free(wlbl);
      it->sub_parent = parent;
      it->sub_position = pos;
      parents[parent_n].id = it->id;
      parents[parent_n].hmenu = sub;
      parent_n += 1u;
    } else {
      if (it->cmd_id == 0u) continue;
      wchar_t* wlbl = dm_format_win_label(it, 1u);
      UINT flags = MF_STRING | (it->enabled ? MF_ENABLED : MF_GRAYED);
      if ((it->kind == NVE_DM_KIND_CHECKBOX || it->kind == NVE_DM_KIND_RADIO) && it->checked) {
        flags |= MF_CHECKED;
      }
      AppendMenuW(parent, flags, (UINT_PTR)it->cmd_id, wlbl != NULL ? wlbl : L"");
      free(wlbl);
    }
  }
  free(parents);
  return root;
}

static void dm_patch_hmenu_item(HMENU root, const OwnedItem* it, const NveDmWinPatch* patch) {
  MENUITEMINFOW mii;
  memset(&mii, 0, sizeof(mii));
  mii.cbSize = sizeof(MENUITEMINFOW);
  wchar_t* wlbl = NULL;
  if (it->kind == NVE_DM_KIND_SUBMENU) {
    if (it->sub_parent == NULL) return;
    if (patch->has_label != 0u) {
      wlbl = dm_format_win_label(it, 0u);
      mii.fMask |= MIIM_STRING;
      mii.dwTypeData = wlbl;
    }
    if (patch->has_enabled != 0u) {
      mii.fMask |= MIIM_STATE;
      mii.fState = it->enabled ? MFS_ENABLED : MFS_GRAYED;
    }
    if (mii.fMask != 0u) {
      (void)SetMenuItemInfoW(it->sub_parent, it->sub_position, TRUE, &mii);
    }
    free(wlbl);
    return;
  }
  if (root == NULL || it->cmd_id == 0u) return;
  if (patch->has_label != 0u) {
    wlbl = dm_format_win_label(it, 1u);
    mii.fMask |= MIIM_STRING;
    mii.dwTypeData = wlbl;
  }
  if (patch->has_enabled != 0u || patch->has_checked != 0u) {
    mii.fMask |= MIIM_STATE;
    mii.fState = (it->enabled ? MFS_ENABLED : MFS_GRAYED) |
                 (it->checked ? MFS_CHECKED : MFS_UNCHECKED);
  }
  if (mii.fMask != 0u) {
    (void)SetMenuItemInfoW(root, it->cmd_id, FALSE, &mii);
  }
  free(wlbl);
}

static HACCEL dm_build_haccel(const NveDmWinAccel* entries, size_t count) {
  if (entries == NULL || count == 0u) return NULL;
  ACCEL* native = (ACCEL*)malloc(count * sizeof(ACCEL));
  if (native == NULL) return NULL;
  for (size_t i = 0u; i < count; ++i) {
    native[i].fVirt = entries[i].virt_flags;
    native[i].key = entries[i].vk_code;
    native[i].cmd = entries[i].cmd_id;
  }
  HACCEL h = CreateAcceleratorTableW(native, (int)count);
  free(native);
  return h;
}

static HICON dm_create_hicon_rgba(uint32_t w, uint32_t h, const uint8_t* rgba, size_t rgba_len) {
  if (rgba == NULL || rgba_len == 0u || w == 0u || h == 0u) return NULL;
  BITMAPINFOHEADER bmi;
  memset(&bmi, 0, sizeof(bmi));
  bmi.biSize = sizeof(BITMAPINFOHEADER);
  bmi.biWidth = (LONG)w;
  bmi.biHeight = -(LONG)h;
  bmi.biPlanes = 1;
  bmi.biBitCount = 32;
  bmi.biCompression = BI_RGB;
  void* bits = NULL;
  HBITMAP color =
      CreateDIBSection(NULL, (const BITMAPINFO*)&bmi, DIB_RGB_COLORS, &bits, NULL, 0u);
  if (color == NULL || bits == NULL) {
    if (color != NULL) DeleteObject(color);
    return NULL;
  }
  uint8_t* dst = (uint8_t*)bits;
  for (size_t i = 0u; i + 3u < rgba_len; i += 4u) {
    dst[i + 0u] = rgba[i + 2u];
    dst[i + 1u] = rgba[i + 1u];
    dst[i + 2u] = rgba[i + 0u];
    dst[i + 3u] = rgba[i + 3u];
  }
  size_t mask_stride = (((size_t)w + 15u) / 16u) * 2u;
  uint8_t* mask_bits = (uint8_t*)calloc((size_t)h, mask_stride);
  if (mask_bits == NULL) {
    DeleteObject(color);
    return NULL;
  }
  HBITMAP mask = CreateBitmap((int)w, (int)h, 1u, 1u, mask_bits);
  free(mask_bits);
  if (mask == NULL) {
    DeleteObject(color);
    return NULL;
  }
  ICONINFO info;
  memset(&info, 0, sizeof(info));
  info.fIcon = TRUE;
  info.hbmMask = mask;
  info.hbmColor = color;
  HICON icon = CreateIconIndirect(&info);
  DeleteObject(color);
  DeleteObject(mask);
  return icon;
}

static HICON dm_pick_and_create_tray_icon(
    const NveDmWinTrayFrame* frames,
    size_t frame_count,
    HWND hwnd) {
  if (frames == NULL || frame_count == 0u) return NULL;
  UINT dpi = (hwnd != NULL) ? GetDpiForWindow(hwnd) : 0u;
  if (dpi == 0u) {
    POINT origin;
    origin.x = 0;
    origin.y = 0;
    HMONITOR primary = MonitorFromPoint(origin, MONITOR_DEFAULTTOPRIMARY);
    dpi = dm_get_monitor_dpi(primary);
  }
  int target = dm_get_sm_cxsmicon_for_dpi(dpi);
  const NveDmWinTrayFrame* best = &frames[0];
  int best_diff = 0x7FFFFFFF;
  uint8_t best_ge = 0u;
  for (size_t i = 0u; i < frame_count; ++i) {
    int dim = (int)(frames[i].width >= frames[i].height ? frames[i].width : frames[i].height);
    int diff = dim >= target ? (dim - target) : (target - dim);
    uint8_t ge = dim >= target ? 1u : 0u;
    if (diff < best_diff || (diff == best_diff && ge > best_ge)) {
      best = &frames[i];
      best_diff = diff;
      best_ge = ge;
    }
  }
  return dm_create_hicon_rgba(best->width, best->height, best->rgba, best->rgba_len);
}

static uint8_t dm_taskbar_edge(void) {
  APPBARDATA abd;
  memset(&abd, 0, sizeof(abd));
  abd.cbSize = sizeof(APPBARDATA);
  if (SHAppBarMessage(ABM_GETTASKBARPOS, &abd)) {
    switch (abd.uEdge) {
      case ABE_TOP: return NVE_DM_BAR_EDGE_TOP;
      case ABE_BOTTOM: return NVE_DM_BAR_EDGE_BOTTOM;
      case ABE_LEFT: return NVE_DM_BAR_EDGE_LEFT;
      case ABE_RIGHT: return NVE_DM_BAR_EDGE_RIGHT;
      default: break;
    }
  }
  return NVE_DM_BAR_EDGE_BOTTOM;
}

typedef struct DmRawMonitorEnumCtx {
  NveWinRawMonitor* out;
  size_t cap;
  size_t count;
} DmRawMonitorEnumCtx;

static BOOL CALLBACK dm_enum_raw_monitor_proc(
    HMONITOR hmon, HDC hdc, LPRECT lprc, LPARAM data) {
  DmRawMonitorEnumCtx* ctx = (DmRawMonitorEnumCtx*)data;
  MONITORINFO mi;
  (void)hdc;
  (void)lprc;
  if (ctx == NULL) return FALSE;
  memset(&mi, 0, sizeof(mi));
  mi.cbSize = (DWORD)sizeof(mi);
  if (!GetMonitorInfoW(hmon, &mi)) return TRUE;
  if (ctx->out != NULL && ctx->count < ctx->cap) {
    NveWinRawMonitor* dst = &ctx->out[ctx->count];
    memset(dst, 0, sizeof(*dst));
    dst->mon_left = (int32_t)mi.rcMonitor.left;
    dst->mon_top = (int32_t)mi.rcMonitor.top;
    dst->mon_right = (int32_t)mi.rcMonitor.right;
    dst->mon_bottom = (int32_t)mi.rcMonitor.bottom;
    dst->work_left = (int32_t)mi.rcWork.left;
    dst->work_top = (int32_t)mi.rcWork.top;
    dst->work_right = (int32_t)mi.rcWork.right;
    dst->work_bottom = (int32_t)mi.rcWork.bottom;
    dst->dpi = (uint32_t)dm_get_monitor_dpi(hmon);
    dst->display_id = (uint32_t)(ctx->count + 1u);
    dst->is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0 ? 1u : 0u;
  }
  ctx->count += 1u;
  return TRUE;
}

static uint8_t dm_compute_tray_anchor(
    HWND hwnd,
    uint16_t os_uid,
    uint8_t visible,
    const POINT* click_fallback_pt,
    NveDmWinTrayAnchorRect* out) {
  if (!visible || hwnd == NULL || os_uid == 0u || out == NULL) return 0u;
  memset(out, 0, sizeof(*out));
  NOTIFYICONIDENTIFIER nii;
  memset(&nii, 0, sizeof(nii));
  nii.cbSize = sizeof(NOTIFYICONIDENTIFIER);
  nii.hWnd = hwnd;
  nii.uID = (UINT)os_uid;
  RECT rc;
  memset(&rc, 0, sizeof(rc));
  uint8_t is_exact = 0u;
  if (SUCCEEDED(Shell_NotifyIconGetRect(&nii, &rc)) && rc.right > rc.left && rc.bottom > rc.top) {
    is_exact = 1u;
  } else if (click_fallback_pt != NULL) {
    rc.left = click_fallback_pt->x;
    rc.top = click_fallback_pt->y;
    rc.right = click_fallback_pt->x + 1;
    rc.bottom = click_fallback_pt->y + 1;
  } else {
    /* Non-click `get_tray_anchor_rect`: never fabricate a rect from the current cursor. */
    return 0u;
  }
  {
    NveWinRawMonitor raw[NVE_WIN_LAYOUT_MAX_MONITORS];
    NveWinLogicalMonitor logical[NVE_WIN_LAYOUT_MAX_MONITORS];
    DmRawMonitorEnumCtx ctx;
    size_t n;
    memset(&ctx, 0, sizeof(ctx));
    ctx.out = raw;
    ctx.cap = NVE_WIN_LAYOUT_MAX_MONITORS;
    (void)EnumDisplayMonitors(NULL, NULL, dm_enum_raw_monitor_proc, (LPARAM)&ctx);
    n = ctx.count < ctx.cap ? ctx.count : ctx.cap;
    if (n > 0u) {
      nve_win_layout_monitors(raw, n, logical);
      nve_win_phys_rect_to_logical(
          logical, n,
          (int32_t)rc.left, (int32_t)rc.top, (int32_t)rc.right, (int32_t)rc.bottom,
          &out->x, &out->y, &out->width, &out->height, &out->scale_factor, &out->display_id);
    } else {
      POINT center;
      HMONITOR mon;
      UINT dpi;
      float scale;
      center.x = (rc.left + rc.right) / 2;
      center.y = (rc.top + rc.bottom) / 2;
      mon = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
      dpi = dm_get_monitor_dpi(mon);
      scale = dpi > 0u ? ((float)dpi / 96.0f) : 1.0f;
      out->x = (float)rc.left / scale;
      out->y = (float)rc.top / scale;
      out->width = (float)(rc.right - rc.left) / scale;
      out->height = (float)(rc.bottom - rc.top) / scale;
      out->scale_factor = scale;
      out->display_id = 1u;
    }
  }
  out->bar_edge = dm_taskbar_edge();
  out->is_exact = is_exact;
  return 1u;
}

static uint8_t dm_set_notify_version_v4(HWND hwnd, uint16_t os_uid) {
  NOTIFYICONDATAW ver;
  memset(&ver, 0, sizeof(ver));
  ver.cbSize = sizeof(NOTIFYICONDATAW);
  ver.hWnd = hwnd;
  ver.uID = (UINT)os_uid;
  ver.uVersion = NOTIFYICON_VERSION_4;
  return Shell_NotifyIconW(NIM_SETVERSION, &ver) != FALSE ? 1u : 0u;
}

static void dm_reregister_all_trays(NveDmWinHost* h, HWND fallback_hwnd) {
  typedef struct TraySnap {
    uint32_t tray_id;
    uint16_t os_uid;
    HWND hwnd;
    HICON hicon;
    uint8_t visible;
    uint8_t* tip;
    size_t tip_len;
    uint8_t* a11y;
    size_t a11y_len;
  } TraySnap;

  TraySnap* snaps = NULL;
  size_t count = 0u;
  ULONGLONG now = GetTickCount64();
  dm_lock(h);
  if (h->last_taskbar_rereg_tick != 0u && (now - h->last_taskbar_rereg_tick) < 250u) {
    dm_unlock(h);
    return;
  }
  h->last_taskbar_rereg_tick = now;
  if (h->alive && h->tray_count > 0u) {
    snaps = (TraySnap*)calloc(h->tray_count, sizeof(TraySnap));
    if (snaps != NULL) {
      count = h->tray_count;
      for (size_t i = 0u; i < count; ++i) {
        snaps[i].tray_id = h->trays[i].tray_id;
        snaps[i].os_uid = h->trays[i].os_uid;
        snaps[i].hwnd = h->trays[i].hwnd != NULL ? h->trays[i].hwnd : fallback_hwnd;
        snaps[i].hicon = h->trays[i].hicon != NULL ? CopyIcon(h->trays[i].hicon) : NULL;
        snaps[i].visible = h->trays[i].visible;
        snaps[i].tip = dm_dup_bytes(h->trays[i].tooltip, h->trays[i].tooltip_len);
        snaps[i].tip_len = snaps[i].tip != NULL ? h->trays[i].tooltip_len : 0u;
        snaps[i].a11y =
            dm_dup_bytes(h->trays[i].accessible_label, h->trays[i].accessible_label_len);
        snaps[i].a11y_len = snaps[i].a11y != NULL ? h->trays[i].accessible_label_len : 0u;
      }
    }
  }
  dm_unlock(h);

  for (size_t i = 0u; i < count; ++i) {
    if (snaps[i].hwnd != NULL && snaps[i].os_uid != 0u) {
      NOTIFYICONDATAW nid;
      memset(&nid, 0, sizeof(nid));
      nid.cbSize = sizeof(NOTIFYICONDATAW);
      nid.hWnd = snaps[i].hwnd;
      nid.uID = (UINT)snaps[i].os_uid;
      nid.uFlags = NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP | NIF_STATE;
      nid.uCallbackMessage = NVE_DM_WIN_WM_TRAY_CALLBACK;
      nid.dwState = snaps[i].visible ? 0u : NIS_HIDDEN;
      nid.dwStateMask = NIS_HIDDEN;
      if (snaps[i].hicon != NULL) {
        nid.uFlags |= NIF_ICON;
        nid.hIcon = snaps[i].hicon;
      }
      dm_fill_nid_tip(&nid, snaps[i].tip, snaps[i].tip_len, snaps[i].a11y, snaps[i].a11y_len);
      if (Shell_NotifyIconW(NIM_ADD, &nid)) {
        uint8_t v4 = dm_set_notify_version_v4(snaps[i].hwnd, snaps[i].os_uid);
        dm_lock(h);
        TrayEntry* live = dm_find_tray_locked(h, snaps[i].tray_id);
        if (live != NULL && live->os_uid == snaps[i].os_uid) {
          live->v4_active = v4;
        }
        dm_unlock(h);
      }
    }
    if (snaps[i].hicon != NULL) DestroyIcon(snaps[i].hicon);
    free(snaps[i].tip);
    free(snaps[i].a11y);
  }
  free(snaps);
}

static uint8_t dm_track_ephemeral_popup(
    HWND hwnd,
    OwnedItemList* items,
    POINT pt,
    uint32_t* out_item_id,
    uint8_t* out_opened) {
  if (out_opened != NULL) *out_opened = 0u;
  if (out_item_id != NULL) *out_item_id = 0u;
  HMENU popup = dm_build_hmenu(items, 1u);
  if (popup == NULL) return 0u;
  if (out_opened != NULL) *out_opened = 1u;
  SetForegroundWindow(hwnd);
  BOOL cmd = TrackPopupMenuEx(popup, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                              pt.x, pt.y, hwnd, NULL);
  PostMessageW(hwnd, WM_NULL, 0u, 0);
  DestroyMenu(popup);
  if (cmd > 0) {
    uint16_t cmd16 = (uint16_t)cmd;
    for (size_t i = 0u; i < items->count; ++i) {
      if (items->items[i].cmd_id == cmd16) {
        if (out_item_id != NULL) *out_item_id = items->items[i].id;
        return 1u;
      }
    }
  }
  return 0u;
}

static uint8_t dm_handle_tray_callback(NveDmWinHost* h, HWND hwnd, WPARAM wp, LPARAM lp) {
  uint16_t v4_uid = (uint16_t)HIWORD(lp);
  UINT v4_msg = (UINT)LOWORD(lp);
  uint16_t legacy_uid = (uint16_t)wp;
  UINT legacy_msg = (UINT)lp;

  uint8_t exists = 0u;
  uint8_t v4_active = 0u;
  uint32_t tray_id = 0u;
  uint16_t os_uid = 0u;
  uint8_t trigger = 0u;
  uint8_t open_menu = 0u;
  HWND tray_hwnd = hwnd;
  OwnedItemList items_copy = {NULL, 0u};

  dm_lock(h);
  TrayEntry* t = NULL;
  UINT ev_msg = 0u;
  if (v4_uid != 0u) {
    TrayEntry* cand = dm_find_tray_by_os_uid_locked(h, v4_uid);
    if (cand != NULL && cand->v4_active != 0u) {
      t = cand;
      ev_msg = v4_msg;
    }
  }
  if (t == NULL && legacy_uid != 0u) {
    TrayEntry* cand = dm_find_tray_by_os_uid_locked(h, legacy_uid);
    if (cand != NULL && cand->v4_active == 0u) {
      t = cand;
      ev_msg = legacy_msg;
    }
  }
  if (t != NULL) {
    v4_active = t->v4_active;
    trigger = nve_dm_c_win_classify_tray_msg(v4_active, (uint32_t)ev_msg);
    if (trigger != 0u) {
      exists = 1u;
      tray_id = t->tray_id;
      os_uid = t->os_uid;
      if (t->hwnd != NULL) tray_hwnd = t->hwnd;
      if (t->menu.count > 0u &&
          (trigger == NVE_DM_TRAY_RIGHT_CLICK ||
           (trigger == NVE_DM_TRAY_LEFT_CLICK && t->menu_on_left_click != 0u))) {
        open_menu = dm_clone_owned_items(&t->menu, &items_copy);
      }
    }
  }
  dm_unlock(h);
  if (!exists) return 0u;

  POINT click_pt = {0, 0};
  if (v4_active != 0u && wp != 0u) {
    click_pt.x = (LONG)(short)LOWORD(wp);
    click_pt.y = (LONG)(short)HIWORD(wp);
  } else {
    GetCursorPos(&click_pt);
  }

  NveDmWinTrayAnchorRect anchor;
  memset(&anchor, 0, sizeof(anchor));
  (void)dm_compute_tray_anchor(tray_hwnd, os_uid, 1u, &click_pt, &anchor);

  if (open_menu && items_copy.count > 0u) {
    uint8_t opened = 0u;
    uint32_t chosen = 0u;
    if (dm_track_ephemeral_popup(tray_hwnd, &items_copy, click_pt, &chosen, &opened)) {
      dm_lock(h);
      TrayEntry* live = dm_find_tray_locked(h, tray_id);
      if (live != NULL) (void)dm_toggle_item_list(&live->menu, chosen, NULL);
      dm_unlock(h);
      dm_emit_menu_action(h, 0u, 0u, NVE_DM_SOURCE_TRAY_MENU, 0u, chosen);
    }
    dm_free_item_list(&items_copy);
    if (opened) return 1u;
  } else {
    dm_free_item_list(&items_copy);
  }

  dm_emit_tray_activated(h, 0u, 0u, tray_id, trigger, &anchor);
  return 1u;
}

typedef struct DmInvokeTask {
  void (*fn)(void*);
  void* arg;
  uint8_t executed;
} DmInvokeTask;

static HWND dm_find_ui_hwnd_locked(const NveDmWinHost* h, uint32_t preferred_sid) {
  if (preferred_sid != 0u) {
    WindowEntry* e = dm_find_window_locked(h, preferred_sid);
    if (e != NULL && e->hwnd != NULL) return e->hwnd;
  }
  if (h->msg_hwnd != NULL) return h->msg_hwnd;
  for (size_t i = 0u; i < h->window_count; ++i) {
    if (h->windows[i].hwnd != NULL) return h->windows[i].hwnd;
  }
  return NULL;
}

static int32_t dm_run_on_ui_thread(HWND ui_hwnd, void (*fn)(void*), void* arg) {
  if (ui_hwnd != NULL && IsWindow(ui_hwnd)) {
    DWORD ui_tid = GetWindowThreadProcessId(ui_hwnd, NULL);
    if (ui_tid != 0u && ui_tid != GetCurrentThreadId()) {
      DmInvokeTask task;
      task.fn = fn;
      task.arg = arg;
      task.executed = 0u;
      (void)SendMessageW(ui_hwnd, NVE_DM_WIN_WM_MENU_INVOKE, 0u, (LPARAM)&task);
      return task.executed != 0u ? NVE_DM_WIN_OK : NVE_DM_WIN_CANCELLED;
    }
  }
  fn(arg);
  return NVE_DM_WIN_OK;
}

static LRESULT CALLBACK dm_msg_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
  if (msg == WM_NCDESTROY) {
    LONG_PTR prev = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    if (prev != 0) {
      dm_release((NveDmWinHost*)prev);
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
  }
  LONG_PTR raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
  if (raw == 0) return DefWindowProcW(hwnd, msg, wp, lp);
  NveDmWinHost* h = (NveDmWinHost*)raw;
  dm_retain(h);
  LRESULT res = 0;
  UINT tb_msg = dm_taskbar_created_msg();
  if (tb_msg != 0u && msg == tb_msg) {
    dm_reregister_all_trays(h, hwnd);
  } else if (msg == NVE_DM_WIN_WM_MENU_INVOKE) {
    DmInvokeTask* task = (DmInvokeTask*)lp;
    if (task != NULL && task->fn != NULL) {
      task->executed = 1u;
      task->fn(task->arg);
    }
  } else if (msg == NVE_DM_WIN_WM_SHOW_CONTEXT_MENU) {
    PendingCtxEntry pending;
    HWND target_hwnd = NULL;
    dm_lock(h);
    uint8_t got = dm_take_pending_ctx_locked(h, wp != 0u ? 1u : 0u, (uint64_t)wp, &pending);
    if (got && pending.target_surface_id != 0u) {
      WindowEntry* w = dm_find_window_locked(h, pending.target_surface_id);
      if (w != NULL) target_hwnd = w->hwnd;
    }
    dm_unlock(h);
    if (got) {
      POINT pt;
      pt.x = (LONG)lroundf(pending.x);
      pt.y = (LONG)lroundf(pending.y);
      if (pending.target_surface_id != 0u && target_hwnd != NULL) {
        UINT dpi = GetDpiForWindow(target_hwnd);
        if (dpi > 0u) {
          pt.x = (LONG)lroundf((pending.x * (float)dpi) / 96.0f);
          pt.y = (LONG)lroundf((pending.y * (float)dpi) / 96.0f);
        }
        ClientToScreen(target_hwnd, &pt);
      } else {
        GetCursorPos(&pt);
      }
      uint32_t chosen = 0u;
      if (dm_track_ephemeral_popup(hwnd, &pending.items, pt, &chosen, NULL)) {
        dm_emit_menu_action(h, pending.surface_id, pending.reload_gen,
                            NVE_DM_SOURCE_CONTEXT_MENU, pending.target_surface_id, chosen);
      }
      dm_emit_ctx_closed(h, pending.surface_id, pending.reload_gen, pending.request_id);
      dm_free_pending_ctx(&pending);
    }
  } else if (msg == NVE_DM_WIN_WM_TRAY_CALLBACK) {
    (void)dm_handle_tray_callback(h, hwnd, wp, lp);
  } else {
    res = DefWindowProcW(hwnd, msg, wp, lp);
  }
  dm_release(h);
  return res;
}

static LRESULT CALLBACK dm_bound_subclass_proc(
    HWND hwnd,
    UINT msg,
    WPARAM wp,
    LPARAM lp,
    UINT_PTR id_subclass,
    DWORD_PTR ref_data) {
  (void)id_subclass;
  const ComctlFns* cf = dm_comctl_fns();
  if (ref_data == 0u) {
    return cf != NULL ? cf->def_fn(hwnd, msg, wp, lp) : DefWindowProcW(hwnd, msg, wp, lp);
  }
  NveDmWinHost* h = (NveDmWinHost*)ref_data;
  dm_retain(h);

  if (msg == WM_DESTROY) {
    HMENU detached_menu = NULL;
    HACCEL detached_accel = NULL;
    dm_lock(h);
    for (size_t i = 0u; i < h->window_count; ++i) {
      if (h->windows[i].hwnd == hwnd) {
        detached_menu = h->windows[i].hmenu;
        detached_accel = h->windows[i].haccel;
        h->windows[i].hmenu = NULL;
        h->windows[i].haccel = NULL;
        break;
      }
    }
    dm_unlock(h);
    if (detached_menu != NULL) {
      SetMenu(hwnd, NULL);
      DestroyMenu(detached_menu);
    }
    if (detached_accel != NULL) DestroyAcceleratorTable(detached_accel);
    LRESULT r = cf != NULL ? cf->def_fn(hwnd, msg, wp, lp) : DefWindowProcW(hwnd, msg, wp, lp);
    dm_release(h);
    return r;
  }
  if (msg == WM_NCDESTROY) {
    dm_lock(h);
    for (size_t i = 0u; i < h->window_count; ++i) {
      if (h->windows[i].hwnd == hwnd) {
        h->windows[i].hwnd = NULL;
        h->windows[i].hwnd_tid = 0u;
        h->windows[i].subclassed = 0u;
        h->windows[i].hmenu = NULL;
        if (h->windows[i].haccel != NULL) {
          DestroyAcceleratorTable(h->windows[i].haccel);
          h->windows[i].haccel = NULL;
        }
        break;
      }
    }
    dm_unlock(h);
    if (cf != NULL && cf->remove_fn(hwnd, dm_bound_subclass_proc, NVE_WIN_SUBCLASS_ID)) {
      dm_release(h);
    }
    LRESULT r = cf != NULL ? cf->def_fn(hwnd, msg, wp, lp) : DefWindowProcW(hwnd, msg, wp, lp);
    dm_release(h);
    return r;
  }
  if (msg == NVE_DM_WIN_WM_MENU_INVOKE) {
    DmInvokeTask* task = (DmInvokeTask*)lp;
    if (task != NULL && task->fn != NULL) {
      task->executed = 1u;
      task->fn(task->arg);
    }
    dm_release(h);
    return 0;
  }
  if (msg == WM_COMMAND && lp == 0) {
    uint16_t cmd_id = (uint16_t)(LOWORD(wp));
    if (cmd_id != 0u) {
      uint32_t sid = 0u;
      uint32_t item_id = 0u;
      uint8_t hit = 0u;
      dm_lock(h);
      for (size_t i = 0u; i < h->window_count; ++i) {
        if (h->windows[i].hwnd != hwnd) continue;
        for (size_t j = 0u; j < h->windows[i].menu.count; ++j) {
          if (h->windows[i].menu.items[j].cmd_id == cmd_id) {
            sid = h->windows[i].surface_id;
            item_id = h->windows[i].menu.items[j].id;
            (void)dm_toggle_item_list(&h->windows[i].menu, item_id, h->windows[i].hmenu);
            hit = 1u;
            break;
          }
        }
        break;
      }
      dm_unlock(h);
      if (hit) {
        dm_emit_menu_action(h, 0u, 0u, NVE_DM_SOURCE_WINDOW_MENU_BAR, sid, item_id);
        dm_release(h);
        return 0;
      }
    }
  }
  LRESULT r = cf != NULL ? cf->def_fn(hwnd, msg, wp, lp) : DefWindowProcW(hwnd, msg, wp, lp);
  dm_release(h);
  return r;
}

static HWND dm_ensure_message_window(NveDmWinHost* h, int32_t* out_err) {
  dm_lock(h);
  if (!h->alive) {
    dm_unlock(h);
    *out_err = NVE_DM_WIN_CANCELLED;
    return NULL;
  }
  if (h->msg_hwnd != NULL) {
    HWND existing = h->msg_hwnd;
    dm_unlock(h);
    *out_err = NVE_DM_WIN_OK;
    return existing;
  }
  dm_unlock(h);

#ifdef NVE_DESKTOP_MENU_WIN_RUST_BUILD
  static const wchar_t kClassName[] = L"NveDesktopMenuCoreMsgWinRust";
#else
  static const wchar_t kClassName[] = L"NveDesktopMenuCoreMsgWin";
#endif
  HINSTANCE hinst = GetModuleHandleW(NULL);
  WNDCLASSEXW wc;
  memset(&wc, 0, sizeof(wc));
  wc.cbSize = sizeof(WNDCLASSEXW);
  wc.lpfnWndProc = dm_msg_wnd_proc;
  wc.hInstance = hinst;
  wc.lpszClassName = kClassName;
  (void)RegisterClassExW(&wc);

  /* Hidden top-level WS_POPUP (parent NULL, NOT HWND_MESSAGE) so explorer.exe
   * `TaskbarCreated` broadcasts reach this window. Never shown. */
  HWND w = CreateWindowExW(
      WS_EX_TOOLWINDOW, kClassName, NULL, WS_POPUP, 0, 0, 0, 0, NULL, NULL, hinst, NULL);
  if (w == NULL) {
    *out_err = NVE_DM_WIN_UNSUPPORTED;
    return NULL;
  }
  (void)dm_taskbar_created_msg();
  dm_retain(h);
  SetWindowLongPtrW(w, GWLP_USERDATA, (LONG_PTR)h);
  DWORD tid = GetCurrentThreadId();

  HWND winner = NULL;
  uint8_t alive = 1u;
  dm_lock(h);
  alive = h->alive;
  if (alive) {
    if (h->msg_hwnd != NULL) {
      winner = h->msg_hwnd;
    } else {
      h->msg_hwnd = w;
      h->msg_hwnd_tid = tid;
    }
  }
  dm_unlock(h);

  if (!alive || winner != NULL) {
    DestroyWindow(w);
    if (!alive) {
      *out_err = NVE_DM_WIN_CANCELLED;
      return NULL;
    }
    *out_err = NVE_DM_WIN_OK;
    return winner;
  }
  *out_err = NVE_DM_WIN_OK;
  return w;
}

#endif /* _WIN32 */

/* --- Public C API --- */

NveDmWinHost* nve_dm_win_host_create(uint8_t own_message_window, NveDmWinCallbacks callbacks) {
  NveDmWinHost* h = (NveDmWinHost*)calloc(1u, sizeof(NveDmWinHost));
  if (h == NULL) return NULL;
#ifdef _WIN32
  h->refcount = 1;
  InitializeCriticalSection(&h->mu);
  InitializeConditionVariable(&h->cv);
#else
  pthread_mutex_init(&h->mu, NULL);
  pthread_cond_init(&h->cv, NULL);
#endif
  h->own_message_window = own_message_window != 0u ? 1u : 0u;
  h->alive = 1u;
  h->callbacks = callbacks;
  dm_emit_tray_availability(h, 1u);
  return h;
}

void nve_dm_win_host_set_callbacks(NveDmWinHost* host, NveDmWinCallbacks callbacks) {
  if (host == NULL) return;
  uint8_t alive = 0u;
  dm_lock(host);
  if (host->alive) {
    host->callbacks = callbacks;
    alive = 1u;
  }
  dm_unlock(host);
  if (alive) {
    dm_emit_tray_availability(host, 1u);
  }
}

void nve_dm_win_host_shutdown(NveDmWinHost* host) {
  if (host == NULL) return;
#ifdef _WIN32
  typedef struct MenuTear {
    HWND hwnd;
    DWORD tid;
    uint8_t subclassed;
    HMENU hmenu;
    HACCEL haccel;
  } MenuTear;
  typedef struct TrayTear {
    uint16_t os_uid;
    HWND hwnd;
    HICON hicon;
  } TrayTear;

  MenuTear* mtears = NULL;
  size_t mcount = 0u;
  TrayTear* ttears = NULL;
  size_t tcount = 0u;
  HWND msg_hwnd = NULL;
  DWORD msg_tid = 0u;

  dm_lock(host);
  host->alive = 0u;
  memset(&host->callbacks, 0, sizeof(host->callbacks));
  dm_wait_callbacks_locked(host);

  for (size_t i = 0u; i < host->pending_ctx_count; ++i) {
    dm_free_pending_ctx(&host->pending_ctx[i]);
  }
  host->pending_ctx_count = 0u;

  if (host->window_count > 0u) {
    mtears = (MenuTear*)calloc(host->window_count, sizeof(MenuTear));
    if (mtears != NULL) {
      mcount = host->window_count;
      for (size_t i = 0u; i < mcount; ++i) {
        mtears[i].hwnd = host->windows[i].hwnd;
        mtears[i].tid = host->windows[i].hwnd_tid;
        mtears[i].subclassed = host->windows[i].subclassed;
        mtears[i].hmenu = host->windows[i].hmenu;
        mtears[i].haccel = host->windows[i].haccel;
        host->windows[i].hwnd = NULL;
        host->windows[i].hwnd_tid = 0u;
        host->windows[i].subclassed = 0u;
        host->windows[i].hmenu = NULL;
        host->windows[i].haccel = NULL;
      }
    }
  }
  if (host->tray_count > 0u) {
    ttears = (TrayTear*)calloc(host->tray_count, sizeof(TrayTear));
    if (ttears != NULL) {
      tcount = host->tray_count;
      for (size_t i = 0u; i < tcount; ++i) {
        ttears[i].os_uid = host->trays[i].os_uid;
        ttears[i].hwnd = host->trays[i].hwnd;
        ttears[i].hicon = host->trays[i].hicon;
        dm_free_tray_strings(&host->trays[i]);
        dm_free_item_list(&host->trays[i].menu);
      }
      host->tray_count = 0u;
    }
  }
  msg_hwnd = host->msg_hwnd;
  msg_tid = host->msg_hwnd_tid;
  host->msg_hwnd = NULL;
  host->msg_hwnd_tid = 0u;
  dm_unlock(host);

  DWORD cur_tid = GetCurrentThreadId();
  const ComctlFns* cf = dm_comctl_fns();
  for (size_t i = 0u; i < mcount; ++i) {
    if (mtears[i].hmenu != NULL) {
      if (mtears[i].hwnd != NULL) {
        SetMenu(mtears[i].hwnd, NULL);
        DrawMenuBar(mtears[i].hwnd);
      }
      DestroyMenu(mtears[i].hmenu);
    }
    if (mtears[i].haccel != NULL) DestroyAcceleratorTable(mtears[i].haccel);
    if (mtears[i].subclassed && mtears[i].hwnd != NULL && mtears[i].tid == cur_tid && cf != NULL) {
      if (cf->remove_fn(mtears[i].hwnd, dm_bound_subclass_proc, NVE_WIN_SUBCLASS_ID)) {
        dm_release(host);
      }
    }
  }
  free(mtears);

  for (size_t i = 0u; i < tcount; ++i) {
    if (ttears[i].hwnd != NULL && ttears[i].os_uid != 0u) {
      NOTIFYICONDATAW nid;
      memset(&nid, 0, sizeof(nid));
      nid.cbSize = sizeof(NOTIFYICONDATAW);
      nid.hWnd = ttears[i].hwnd;
      nid.uID = (UINT)ttears[i].os_uid;
      (void)Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    if (ttears[i].hicon != NULL) DestroyIcon(ttears[i].hicon);
  }
  free(ttears);

  if (msg_hwnd != NULL) {
    if (cur_tid == msg_tid) {
      DestroyWindow(msg_hwnd);
    } else {
      PostMessageW(msg_hwnd, WM_CLOSE, 0u, 0);
    }
  }
#else
  dm_lock(host);
  host->alive = 0u;
  memset(&host->callbacks, 0, sizeof(host->callbacks));
  dm_wait_callbacks_locked(host);
  for (size_t i = 0u; i < host->pending_ctx_count; ++i) {
    dm_free_pending_ctx(&host->pending_ctx[i]);
  }
  host->pending_ctx_count = 0u;
  for (size_t i = 0u; i < host->tray_count; ++i) {
    dm_free_tray_strings(&host->trays[i]);
    dm_free_item_list(&host->trays[i].menu);
  }
  host->tray_count = 0u;
  dm_unlock(host);
#endif
}

void nve_dm_win_host_destroy(NveDmWinHost* host) {
  if (host == NULL) return;
  nve_dm_win_host_shutdown(host);
#ifdef _WIN32
  dm_release(host);
#else
  dm_free_host_storage(host);
#endif
}

void nve_dm_win_capabilities(const NveDmWinHost* host, NveDmWinCapabilities* out) {
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
  out->has_app_menu_bar = 0u;
  out->has_native_context_menu = 1u;
  out->has_system_tray = 1u;
  out->has_tray_title = 0u;
  out->has_tray_anchor_rect = 1u;
  out->has_tray_split_clicks = 1u;
  if (host != NULL && host->own_message_window != 0u) {
    uint8_t any = 0u;
#ifdef _WIN32
    dm_lock(host);
    for (size_t i = 0u; i < host->window_count; ++i) {
      if (host->windows[i].hwnd != NULL) {
        any = 1u;
        break;
      }
    }
    dm_unlock(host);
#endif
    out->has_window_menu_bar = any;
  } else {
    out->has_window_menu_bar = 1u;
  }
}

uint32_t nve_dm_win_taskbar_created_msg(void) {
#ifdef _WIN32
  return (uint32_t)dm_taskbar_created_msg();
#else
  return 0u;
#endif
}

void nve_dm_win_bind_window_hwnd(NveDmWinHost* host, uint32_t surface_id, void* raw_hwnd) {
#ifdef _WIN32
  if (host == NULL || surface_id == 0u || raw_hwnd == NULL) return;
  HWND hwnd = (HWND)raw_hwnd;
  if (host->own_message_window != 0u) {
    DWORD owner_tid = GetWindowThreadProcessId(hwnd, NULL);
    DWORD cur_tid = GetCurrentThreadId();
    if (owner_tid == 0u || owner_tid != cur_tid) return;

    uint32_t stale[16];
    size_t stale_n = 0u;
    dm_lock(host);
    if (!host->alive) {
      dm_unlock(host);
      return;
    }
    for (size_t i = 0u; i < host->window_count && stale_n < 16u; ++i) {
      if (host->windows[i].surface_id == surface_id || host->windows[i].hwnd == hwnd) {
        stale[stale_n++] = host->windows[i].surface_id;
      }
    }
    dm_unlock(host);
    for (size_t i = 0u; i < stale_n; ++i) {
      nve_dm_win_unbind_window_hwnd(host, stale[i]);
    }

    const ComctlFns* cf = dm_comctl_fns();
    if (cf == NULL) return;
    dm_retain(host);
    if (!cf->set_fn(hwnd, dm_bound_subclass_proc, NVE_WIN_SUBCLASS_ID, (DWORD_PTR)host)) {
      dm_release(host);
      return;
    }
    uint8_t inserted = 0u;
    dm_lock(host);
    if (host->alive) {
      WindowEntry* w = dm_get_or_add_window_locked(host, surface_id);
      if (w != NULL) {
        w->hwnd = hwnd;
        w->hwnd_tid = cur_tid;
        w->subclassed = 1u;
        inserted = 1u;
      }
    }
    dm_unlock(host);
    if (!inserted) {
      if (cf->remove_fn(hwnd, dm_bound_subclass_proc, NVE_WIN_SUBCLASS_ID)) {
        dm_release(host);
      }
    }
    return;
  }

  HMENU attach_menu = NULL;
  dm_lock(host);
  WindowEntry* w = dm_get_or_add_window_locked(host, surface_id);
  if (w != NULL) {
    w->hwnd = hwnd;
    w->hwnd_tid = GetWindowThreadProcessId(hwnd, NULL);
    attach_menu = w->hmenu;
  }
  dm_unlock(host);
  if (attach_menu != NULL) {
    SetMenu(hwnd, attach_menu);
    DrawMenuBar(hwnd);
  }
#else
  (void)host;
  (void)surface_id;
  (void)raw_hwnd;
#endif
}

void nve_dm_win_unbind_window_hwnd(NveDmWinHost* host, uint32_t surface_id) {
#ifdef _WIN32
  if (host == NULL) return;
  HWND detach_hwnd = NULL;
  DWORD detach_tid = 0u;
  uint8_t subclassed = 0u;
  HMENU destroy_menu = NULL;
  HACCEL destroy_accel = NULL;
  uint8_t had_menu = 0u;

  dm_lock(host);
  WindowEntry* w = dm_find_window_locked(host, surface_id);
  if (w != NULL) {
    detach_hwnd = w->hwnd;
    detach_tid = w->hwnd_tid;
    subclassed = w->subclassed;
    had_menu = w->hmenu != NULL ? 1u : 0u;
    w->hwnd = NULL;
    w->hwnd_tid = 0u;
    w->subclassed = 0u;
    if (host->own_message_window != 0u) {
      destroy_menu = w->hmenu;
      destroy_accel = w->haccel;
      w->hmenu = NULL;
      w->haccel = NULL;
      dm_free_item_list(&w->menu);
      free(w->accels);
      w->accels = NULL;
      w->accel_count = 0u;
    }
  }
  dm_unlock(host);

  if (detach_hwnd != NULL) {
    if (had_menu) {
      SetMenu(detach_hwnd, NULL);
      DrawMenuBar(detach_hwnd);
    }
    if (subclassed && GetCurrentThreadId() == detach_tid) {
      const ComctlFns* cf = dm_comctl_fns();
      if (cf != NULL && cf->remove_fn(detach_hwnd, dm_bound_subclass_proc, NVE_WIN_SUBCLASS_ID)) {
        dm_release(host);
      }
    }
  }
  if (destroy_menu != NULL) DestroyMenu(destroy_menu);
  if (destroy_accel != NULL) DestroyAcceleratorTable(destroy_accel);
#else
  (void)host;
  (void)surface_id;
#endif
}

uint8_t nve_dm_win_handle_window_message(
    NveDmWinHost* host,
    uint32_t surface_id,
    void* raw_hwnd,
    uint32_t msg,
    uintptr_t wp,
    intptr_t lp) {
#ifdef _WIN32
  if (host == NULL) return 0u;
  HWND hwnd = (HWND)raw_hwnd;
  UINT tb_msg = dm_taskbar_created_msg();
  if (tb_msg != 0u && msg == tb_msg) {
    dm_reregister_all_trays(host, hwnd);
    return 0u;
  }
  if (msg == NVE_DM_WIN_WM_MENU_INVOKE) {
    DmInvokeTask* task = (DmInvokeTask*)lp;
    if (task != NULL && task->fn != NULL) {
      task->executed = 1u;
      task->fn(task->arg);
    }
    return 1u;
  }
  if (msg == WM_COMMAND) {
    if (lp != 0) return 0u;
    uint16_t cmd_id = (uint16_t)(LOWORD(wp));
    if (cmd_id == 0u) return 0u;
    uint32_t item_id = 0u;
    if (!nve_dm_win_resolve_window_command_id(host, surface_id, cmd_id, &item_id)) return 0u;
    return nve_dm_win_dispatch_command(host, surface_id, item_id, NVE_DM_SOURCE_WINDOW_MENU_BAR,
                                       0u, 0u);
  }
  if (msg == NVE_DM_WIN_WM_SHOW_CONTEXT_MENU) {
    PendingCtxEntry pending;
    dm_lock(host);
    uint8_t got = dm_take_pending_ctx_locked(host, 1u, (uint64_t)wp, &pending);
    dm_unlock(host);
    if (!got) return 1u;
    POINT pt;
    pt.x = 0;
    pt.y = 0;
    if (pending.target_surface_id != 0u && hwnd != NULL) {
      UINT dpi = GetDpiForWindow(hwnd);
      float scale = dpi > 0u ? ((float)dpi / 96.0f) : 1.0f;
      pt.x = (LONG)lroundf(pending.x * scale);
      pt.y = (LONG)lroundf(pending.y * scale);
      ClientToScreen(hwnd, &pt);
    } else {
      GetCursorPos(&pt);
    }
    uint32_t chosen = 0u;
    if (dm_track_ephemeral_popup(hwnd, &pending.items, pt, &chosen, NULL)) {
      (void)nve_dm_win_dispatch_command(host, pending.target_surface_id, chosen,
                                        NVE_DM_SOURCE_CONTEXT_MENU, pending.surface_id,
                                        pending.reload_gen);
    }
    dm_emit_ctx_closed(host, pending.surface_id, pending.reload_gen, pending.request_id);
    dm_free_pending_ctx(&pending);
    return 1u;
  }
  if (msg == NVE_DM_WIN_WM_TRAY_CALLBACK) {
    return dm_handle_tray_callback(host, hwnd, (WPARAM)wp, (LPARAM)lp);
  }
  return 0u;
#else
  (void)host;
  (void)surface_id;
  (void)raw_hwnd;
  (void)msg;
  (void)wp;
  (void)lp;
  return 0u;
#endif
}

void* nve_dm_win_accelerator_table(const NveDmWinHost* host, uint32_t surface_id) {
#ifdef _WIN32
  if (host == NULL) return NULL;
  dm_lock(host);
  WindowEntry* w = dm_find_window_locked(host, surface_id);
  void* res = w != NULL ? (void*)w->haccel : NULL;
  dm_unlock(host);
  return res;
#else
  (void)host;
  (void)surface_id;
  return NULL;
#endif
}

void* nve_dm_win_accelerator_table_for_hwnd(const NveDmWinHost* host, void* raw_hwnd) {
#ifdef _WIN32
  if (host == NULL || raw_hwnd == NULL) return NULL;
  HWND hwnd = (HWND)raw_hwnd;
  dm_lock(host);
  void* res = NULL;
  for (size_t i = 0u; i < host->window_count; ++i) {
    if (host->windows[i].hwnd == hwnd) {
      res = (void*)host->windows[i].haccel;
      break;
    }
  }
  dm_unlock(host);
  return res;
#else
  (void)host;
  (void)raw_hwnd;
  return NULL;
#endif
}

int32_t nve_dm_win_set_app_menu(
    NveDmWinHost* host,
    const NveDmWinItem* items,
    size_t item_count) {
  (void)host;
  int32_t v = nve_dm_c_validate_items((const NveDmCItemView*)items, item_count);
  return v != NVE_DM_OK ? v : NVE_DM_WIN_UNSUPPORTED;
}

typedef struct SetWinMenuArgs {
  NveDmWinHost* host;
  uint32_t surface_id;
  const NveDmWinItem* items;
  size_t item_count;
  int32_t rc;
} SetWinMenuArgs;

static void dm_set_window_menu_work(void* raw) {
  SetWinMenuArgs* a = (SetWinMenuArgs*)raw;
  NveDmWinHost* h = a->host;

  OwnedItemList cloned = {NULL, 0u};
  if (!dm_clone_raw_items(a->items, a->item_count, &cloned)) {
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }
  NveDmWinAccel* accels = NULL;
  size_t accel_count = 0u;
  dm_build_accels(&cloned, &accels, &accel_count);

#ifdef _WIN32
  if (h->own_message_window != 0u) {
    dm_lock(h);
    WindowEntry* chk = dm_find_window_locked(h, a->surface_id);
    uint8_t ok = (h->alive && chk != NULL && chk->hwnd != NULL) ? 1u : 0u;
    dm_unlock(h);
    if (!ok) {
      dm_free_item_list(&cloned);
      free(accels);
      a->rc = NVE_DM_WIN_UNSUPPORTED;
      return;
    }
  }

  HMENU new_hmenu = dm_build_hmenu(&cloned, 0u);
  if (new_hmenu == NULL) {
    dm_free_item_list(&cloned);
    free(accels);
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }
  HACCEL new_haccel = dm_build_haccel(accels, accel_count);
  HWND target_hwnd = NULL;
  HMENU prev_hmenu = NULL;
  HACCEL prev_haccel = NULL;
  HMENU install_menu = new_hmenu;

  dm_lock(h);
  if (!h->alive) {
    prev_hmenu = new_hmenu;
    prev_haccel = new_haccel;
    install_menu = NULL;
    dm_free_item_list(&cloned);
    free(accels);
    a->rc = NVE_DM_WIN_CANCELLED;
  } else {
    WindowEntry* w = dm_get_or_add_window_locked(h, a->surface_id);
    if (w == NULL || (h->own_message_window != 0u && w->hwnd == NULL)) {
      prev_hmenu = new_hmenu;
      prev_haccel = new_haccel;
      install_menu = NULL;
      dm_free_item_list(&cloned);
      free(accels);
      a->rc = (w == NULL) ? NVE_DM_WIN_INTERNAL_ERROR : NVE_DM_WIN_UNSUPPORTED;
    } else {
      dm_free_item_list(&w->menu);
      free(w->accels);
      w->menu = cloned;
      w->accels = accels;
      w->accel_count = accel_count;
      prev_hmenu = w->hmenu;
      prev_haccel = w->haccel;
      w->hmenu = new_hmenu;
      w->haccel = new_haccel;
      target_hwnd = w->hwnd;
      a->rc = NVE_DM_WIN_OK;
    }
  }
  dm_unlock(h);

  if (target_hwnd != NULL && install_menu != NULL) {
    SetMenu(target_hwnd, install_menu);
    DrawMenuBar(target_hwnd);
  }
  if (prev_hmenu != NULL) DestroyMenu(prev_hmenu);
  if (prev_haccel != NULL) DestroyAcceleratorTable(prev_haccel);
#else
  dm_lock(h);
  WindowEntry* w = dm_get_or_add_window_locked(h, a->surface_id);
  if (w == NULL) {
    dm_unlock(h);
    dm_free_item_list(&cloned);
    free(accels);
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }
  dm_free_item_list(&w->menu);
  free(w->accels);
  w->menu = cloned;
  w->accels = accels;
  w->accel_count = accel_count;
  dm_unlock(h);
  a->rc = NVE_DM_WIN_OK;
#endif
}

int32_t nve_dm_win_set_window_menu(
    NveDmWinHost* host,
    uint32_t surface_id,
    const NveDmWinItem* items,
    size_t item_count) {
  int32_t v = nve_dm_c_validate_items((const NveDmCItemView*)items, item_count);
  if (v != NVE_DM_OK) return v;
  if (host == NULL) return NVE_DM_WIN_INVALID_ARG;

  SetWinMenuArgs args;
  args.host = host;
  args.surface_id = surface_id;
  args.items = items;
  args.item_count = item_count;
  args.rc = NVE_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, surface_id);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_set_window_menu_work, &args);
  if (dispatch_rc != NVE_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_set_window_menu_work(&args);
  return args.rc;
#endif
}

typedef struct UpdateItemArgs {
  NveDmWinHost* host;
  const NveDmWinPatch* patch;
  int32_t rc;
} UpdateItemArgs;

static void dm_update_item_work(void* raw) {
  UpdateItemArgs* a = (UpdateItemArgs*)raw;
  NveDmWinHost* h = a->host;
  const NveDmWinPatch* patch = a->patch;
  uint8_t found = 0u;
#ifdef _WIN32
  HWND redraw[32];
  size_t redraw_n = 0u;
#endif
  dm_lock(h);
  for (size_t i = 0u; i < h->window_count; ++i) {
    WindowEntry* w = &h->windows[i];
    uint8_t mutated = 0u;
    for (size_t j = 0u; j < w->menu.count; ++j) {
      OwnedItem* it = &w->menu.items[j];
      if (it->id != patch->item_id) continue;
      dm_apply_patch_to_owned(it, patch);
#ifdef _WIN32
      if (w->hmenu != NULL) {
        dm_patch_hmenu_item(w->hmenu, it, patch);
        mutated = 1u;
      }
#else
      (void)mutated;
#endif
      found = 1u;
    }
#ifdef _WIN32
    if (mutated && w->hwnd != NULL && redraw_n < 32u) {
      redraw[redraw_n++] = w->hwnd;
    }
#endif
  }
  for (size_t i = 0u; i < h->tray_count; ++i) {
    TrayEntry* t = &h->trays[i];
    for (size_t j = 0u; j < t->menu.count; ++j) {
      if (t->menu.items[j].id != patch->item_id) continue;
      dm_apply_patch_to_owned(&t->menu.items[j], patch);
      found = 1u;
    }
  }
  dm_unlock(h);
#ifdef _WIN32
  for (size_t i = 0u; i < redraw_n; ++i) {
    DrawMenuBar(redraw[i]);
  }
#endif
  a->rc = found ? NVE_DM_WIN_OK : NVE_DM_WIN_NOT_FOUND;
}

int32_t nve_dm_win_update_item(NveDmWinHost* host, const NveDmWinPatch* patch) {
  if (patch == NULL) return NVE_DM_WIN_INVALID_ARG;
  int32_t v =
      nve_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  if (v != NVE_DM_OK) return v;
  if (host == NULL) return NVE_DM_WIN_INVALID_ARG;

  UpdateItemArgs args;
  args.host = host;
  args.patch = patch;
  args.rc = NVE_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_update_item_work, &args);
  if (dispatch_rc != NVE_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_update_item_work(&args);
  return args.rc;
#endif
}

int32_t nve_dm_win_show_context_menu(
    NveDmWinHost* host,
    const NveDmWinContextMenuReq* req) {
  if (req == NULL) return NVE_DM_WIN_INVALID_ARG;
  int32_t v = nve_dm_c_validate_context_menu(
      req->request_id, req->x, req->y, (const NveDmCItemView*)req->items, req->item_count);
  if (v != NVE_DM_OK) return v;
  if (host == NULL) return NVE_DM_WIN_INVALID_ARG;

#ifdef _WIN32
  HWND target_hwnd = NULL;
  if (host->own_message_window != 0u || req->target_surface_id == 0u) {
    /* When `target_surface_id == 0` (pointer / status-window anchor) or running with our own
     * hidden message window, route through `msg_hwnd` so we never anchor inside an arbitrary
     * background window's client rect. */
    int32_t err = NVE_DM_WIN_OK;
    target_hwnd = dm_ensure_message_window(host, &err);
    if (target_hwnd == NULL) return err;
    dm_lock(host);
    uint8_t pushed = dm_push_pending_ctx_locked(host, req);
    dm_unlock(host);
    if (!pushed) return NVE_DM_WIN_INTERNAL_ERROR;
  } else {
    dm_lock(host);
    WindowEntry* w = dm_find_window_locked(host, req->target_surface_id);
    target_hwnd = w != NULL ? w->hwnd : NULL;
    uint8_t pushed = (target_hwnd != NULL) ? dm_push_pending_ctx_locked(host, req) : 0u;
    dm_unlock(host);
    if (target_hwnd == NULL) {
      dm_emit_ctx_closed(host, req->surface_id, req->reload_gen, req->request_id);
      return NVE_DM_WIN_UNSUPPORTED;
    }
    if (!pushed) return NVE_DM_WIN_INTERNAL_ERROR;
  }
  if (!PostMessageW(target_hwnd, NVE_DM_WIN_WM_SHOW_CONTEXT_MENU, (WPARAM)req->request_id, 0)) {
    PendingCtxEntry removed;
    dm_lock(host);
    uint8_t got = dm_take_pending_ctx_locked(host, 1u, req->request_id, &removed);
    dm_unlock(host);
    if (got) dm_free_pending_ctx(&removed);
    dm_emit_ctx_closed(host, req->surface_id, req->reload_gen, req->request_id);
    return NVE_DM_WIN_INTERNAL_ERROR;
  }
  return NVE_DM_WIN_OK;
#else
  dm_lock(host);
  uint8_t pushed = dm_push_pending_ctx_locked(host, req);
  dm_unlock(host);
  return pushed ? NVE_DM_WIN_OK : NVE_DM_WIN_INTERNAL_ERROR;
#endif
}

typedef struct SetTrayArgs {
  NveDmWinHost* host;
  const NveDmWinTraySpec* spec;
  int32_t rc;
} SetTrayArgs;

static void dm_set_tray_work(void* raw) {
  SetTrayArgs* a = (SetTrayArgs*)raw;
  NveDmWinHost* h = a->host;
  const NveDmWinTraySpec* spec = a->spec;

  OwnedItemList cloned_menu = {NULL, 0u};
  if (!dm_clone_raw_items(spec->menu_items, spec->menu_item_count, &cloned_menu)) {
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }
  uint8_t* cloned_title = dm_dup_bytes(spec->title, spec->title_len);
  uint8_t* cloned_tip = dm_dup_bytes(spec->tooltip, spec->tooltip_len);
  uint8_t* cloned_a11y = dm_dup_bytes(spec->accessible_label, spec->accessible_label_len);
  if ((spec->title_len > 0u && cloned_title == NULL) ||
      (spec->tooltip_len > 0u && cloned_tip == NULL) ||
      (spec->accessible_label_len > 0u && cloned_a11y == NULL)) {
    free(cloned_title);
    free(cloned_tip);
    free(cloned_a11y);
    dm_free_item_list(&cloned_menu);
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }

#ifdef _WIN32
  /* Always own tray icons on the host's dedicated hidden top-level `WS_POPUP` window so
   * 0-window accessory mode works and closing an app window never destroys live tray icons. */
  int32_t err = NVE_DM_WIN_OK;
  HWND hwnd = dm_ensure_message_window(h, &err);
  if (hwnd == NULL) {
    free(cloned_title);
    free(cloned_tip);
    free(cloned_a11y);
    dm_free_item_list(&cloned_menu);
    a->rc = err;
    return;
  }

  uint8_t existed = 0u;
  uint16_t os_uid = 0u;
  uint8_t prev_v4 = 0u;
  dm_lock(h);
  if (!h->alive) {
    dm_unlock(h);
    free(cloned_title);
    free(cloned_tip);
    free(cloned_a11y);
    dm_free_item_list(&cloned_menu);
    a->rc = NVE_DM_WIN_CANCELLED;
    return;
  }
  TrayEntry* existing = dm_find_tray_locked(h, spec->tray_id);
  if (existing != NULL) {
    existed = 1u;
    os_uid = existing->os_uid;
    prev_v4 = existing->v4_active;
    if (existing->hwnd != NULL) hwnd = existing->hwnd;
  } else {
    os_uid = dm_alloc_os_uid_locked(h);
  }
  dm_unlock(h);
  if (os_uid == 0u) {
    free(cloned_title);
    free(cloned_tip);
    free(cloned_a11y);
    dm_free_item_list(&cloned_menu);
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }

  HICON next_icon = dm_pick_and_create_tray_icon(spec->frames, spec->frame_count, hwnd);
  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(NOTIFYICONDATAW);
  nid.hWnd = hwnd;
  nid.uID = (UINT)os_uid;
  nid.uFlags = NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP | NIF_STATE;
  nid.uCallbackMessage = NVE_DM_WIN_WM_TRAY_CALLBACK;
  nid.dwState = spec->visible != 0u ? 0u : NIS_HIDDEN;
  nid.dwStateMask = NIS_HIDDEN;
  if (next_icon != NULL || existed) {
    nid.uFlags |= NIF_ICON;
    nid.hIcon = next_icon;
  }
  dm_fill_nid_tip(&nid, spec->tooltip, spec->tooltip_len,
                  spec->accessible_label, spec->accessible_label_len);

  uint8_t added_fresh = 0u;
  BOOL shell_ok = FALSE;
  if (existed) {
    shell_ok = Shell_NotifyIconW(NIM_MODIFY, &nid);
    if (!shell_ok) {
      shell_ok = Shell_NotifyIconW(NIM_ADD, &nid);
      if (shell_ok) added_fresh = 1u;
    }
  } else {
    shell_ok = Shell_NotifyIconW(NIM_ADD, &nid);
    if (shell_ok) added_fresh = 1u;
  }
  if (!shell_ok) {
    if (next_icon != NULL) DestroyIcon(next_icon);
    free(cloned_title);
    free(cloned_tip);
    free(cloned_a11y);
    dm_free_item_list(&cloned_menu);
    a->rc = NVE_DM_WIN_UNSUPPORTED;
    return;
  }
  uint8_t v4_active = added_fresh ? dm_set_notify_version_v4(hwnd, os_uid) : prev_v4;

  HICON old_icon = NULL;
  uint8_t rollback = 0u;
  dm_lock(h);
  if (!h->alive) {
    rollback = 1u;
  } else {
    TrayEntry* t = dm_find_tray_locked(h, spec->tray_id);
    if (t == NULL) {
      if (h->tray_count == h->tray_cap) {
        size_t ncap = h->tray_cap == 0u ? 4u : h->tray_cap * 2u;
        TrayEntry* next = (TrayEntry*)realloc(h->trays, ncap * sizeof(TrayEntry));
        if (next != NULL) {
          h->trays = next;
          h->tray_cap = ncap;
        }
      }
      if (h->tray_count < h->tray_cap) {
        t = &h->trays[h->tray_count++];
        memset(t, 0, sizeof(*t));
        t->tray_id = spec->tray_id;
        t->os_uid = os_uid;
      }
    }
    if (t == NULL) {
      rollback = 1u;
      a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    } else {
      dm_free_tray_strings(t);
      dm_free_item_list(&t->menu);
      t->os_uid = os_uid;
      t->v4_active = v4_active;
      t->title = cloned_title;
      t->title_len = spec->title_len;
      t->tooltip = cloned_tip;
      t->tooltip_len = spec->tooltip_len;
      t->accessible_label = cloned_a11y;
      t->accessible_label_len = spec->accessible_label_len;
      t->is_template = spec->is_template != 0u ? 1u : 0u;
      t->visible = spec->visible != 0u ? 1u : 0u;
      t->menu_on_left_click = spec->menu_on_left_click != 0u ? 1u : 0u;
      t->menu = cloned_menu;
      t->hwnd = hwnd;
      old_icon = t->hicon;
      t->hicon = next_icon;
      cloned_title = NULL;
      cloned_tip = NULL;
      cloned_a11y = NULL;
      cloned_menu.items = NULL;
      cloned_menu.count = 0u;
      a->rc = NVE_DM_WIN_OK;
    }
  }
  dm_unlock(h);

  if (rollback) {
    NOTIFYICONDATAW del;
    memset(&del, 0, sizeof(del));
    del.cbSize = sizeof(NOTIFYICONDATAW);
    del.hWnd = hwnd;
    del.uID = (UINT)os_uid;
    (void)Shell_NotifyIconW(NIM_DELETE, &del);
    if (next_icon != NULL) DestroyIcon(next_icon);
    free(cloned_title);
    free(cloned_tip);
    free(cloned_a11y);
    dm_free_item_list(&cloned_menu);
    if (a->rc == NVE_DM_WIN_OK) a->rc = NVE_DM_WIN_CANCELLED;
  } else if (old_icon != NULL) {
    DestroyIcon(old_icon);
  }
#else
  dm_lock(h);
  TrayEntry* t = dm_get_or_add_tray_locked(h, spec->tray_id);
  if (t == NULL) {
    dm_unlock(h);
    free(cloned_title);
    free(cloned_tip);
    free(cloned_a11y);
    dm_free_item_list(&cloned_menu);
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }
  dm_free_tray_strings(t);
  dm_free_item_list(&t->menu);
  t->title = cloned_title;
  t->title_len = spec->title_len;
  t->tooltip = cloned_tip;
  t->tooltip_len = spec->tooltip_len;
  t->accessible_label = cloned_a11y;
  t->accessible_label_len = spec->accessible_label_len;
  t->is_template = spec->is_template != 0u ? 1u : 0u;
  t->visible = spec->visible != 0u ? 1u : 0u;
  t->menu_on_left_click = spec->menu_on_left_click != 0u ? 1u : 0u;
  t->menu = cloned_menu;
  dm_unlock(h);
  a->rc = NVE_DM_WIN_OK;
#endif
}

int32_t nve_dm_win_set_tray_icon(NveDmWinHost* host, const NveDmWinTraySpec* spec) {
  if (spec == NULL) return NVE_DM_WIN_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NveDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NveDmCItemView*)spec->menu_items, spec->menu_item_count);
  if (v != NVE_DM_OK) return v;
  if (host == NULL) return NVE_DM_WIN_INVALID_ARG;

  SetTrayArgs args;
  args.host = host;
  args.spec = spec;
  args.rc = NVE_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_set_tray_work, &args);
  if (dispatch_rc != NVE_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_set_tray_work(&args);
  return args.rc;
#endif
}

typedef struct UpdateTrayArgs {
  NveDmWinHost* host;
  const NveDmWinTrayPatch* patch;
  int32_t rc;
} UpdateTrayArgs;

static void dm_update_tray_work(void* raw) {
  UpdateTrayArgs* a = (UpdateTrayArgs*)raw;
  NveDmWinHost* h = a->host;
  const NveDmWinTrayPatch* patch = a->patch;

#ifdef _WIN32
  HWND hwnd = NULL;
  uint16_t os_uid = 0u;
  uint8_t visible = 1u;
  uint8_t* tip_snap = NULL;
  size_t tip_len = 0u;
  uint8_t* a11y_snap = NULL;
  size_t a11y_len = 0u;
#endif

  uint8_t* next_title =
      patch->has_title != 0u ? dm_dup_bytes(patch->title, patch->title_len) : NULL;
  uint8_t* next_tip =
      patch->has_tooltip != 0u ? dm_dup_bytes(patch->tooltip, patch->tooltip_len) : NULL;
  if ((patch->has_title != 0u && patch->title_len > 0u && next_title == NULL) ||
      (patch->has_tooltip != 0u && patch->tooltip_len > 0u && next_tip == NULL)) {
    free(next_title);
    free(next_tip);
    a->rc = NVE_DM_WIN_INTERNAL_ERROR;
    return;
  }

  dm_lock(h);
  TrayEntry* t = dm_find_tray_locked(h, patch->tray_id);
  if (t == NULL) {
    dm_unlock(h);
    free(next_title);
    free(next_tip);
    a->rc = NVE_DM_WIN_NOT_FOUND;
    return;
  }
  if (patch->has_title != 0u) {
    free(t->title);
    t->title = next_title;
    t->title_len = patch->title_len;
    next_title = NULL;
  }
  if (patch->has_tooltip != 0u) {
    free(t->tooltip);
    t->tooltip = next_tip;
    t->tooltip_len = patch->tooltip_len;
    next_tip = NULL;
  }
  if (patch->has_visible != 0u) {
    t->visible = patch->visible != 0u ? 1u : 0u;
  }
#ifdef _WIN32
  hwnd = t->hwnd;
  os_uid = t->os_uid;
  visible = t->visible;
  if (patch->has_tooltip != 0u) {
    tip_snap = dm_dup_bytes(t->tooltip, t->tooltip_len);
    tip_len = tip_snap != NULL ? t->tooltip_len : 0u;
    a11y_snap = dm_dup_bytes(t->accessible_label, t->accessible_label_len);
    a11y_len = a11y_snap != NULL ? t->accessible_label_len : 0u;
  }
#endif
  dm_unlock(h);
  free(next_title);
  free(next_tip);

#ifdef _WIN32
  if (hwnd != NULL && os_uid != 0u && (patch->has_tooltip != 0u || patch->has_visible != 0u)) {
    NOTIFYICONDATAW nid;
    memset(&nid, 0, sizeof(nid));
    nid.cbSize = sizeof(NOTIFYICONDATAW);
    nid.hWnd = hwnd;
    nid.uID = (UINT)os_uid;
    if (patch->has_tooltip != 0u) {
      nid.uFlags |= NIF_TIP | NIF_SHOWTIP;
      dm_fill_nid_tip(&nid, tip_snap, tip_len, a11y_snap, a11y_len);
    }
    if (patch->has_visible != 0u) {
      nid.uFlags |= NIF_STATE;
      nid.dwState = visible ? 0u : NIS_HIDDEN;
      nid.dwStateMask = NIS_HIDDEN;
    }
    (void)Shell_NotifyIconW(NIM_MODIFY, &nid);
  }
  free(tip_snap);
  free(a11y_snap);
#endif
  a->rc = NVE_DM_WIN_OK;
}

int32_t nve_dm_win_update_tray_icon(NveDmWinHost* host, const NveDmWinTrayPatch* patch) {
  if (patch == NULL) return NVE_DM_WIN_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_patch((const NveDmCTrayPatchView*)patch);
  if (v != NVE_DM_OK) return v;
  if (host == NULL) return NVE_DM_WIN_INVALID_ARG;

  UpdateTrayArgs args;
  args.host = host;
  args.patch = patch;
  args.rc = NVE_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_update_tray_work, &args);
  if (dispatch_rc != NVE_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_update_tray_work(&args);
  return args.rc;
#endif
}

typedef struct RemoveTrayArgs {
  NveDmWinHost* host;
  uint32_t tray_id;
  int32_t rc;
} RemoveTrayArgs;

static void dm_remove_tray_work(void* raw) {
  RemoveTrayArgs* a = (RemoveTrayArgs*)raw;
  NveDmWinHost* h = a->host;
#ifdef _WIN32
  HWND hwnd = NULL;
  uint16_t os_uid = 0u;
  HICON hicon = NULL;
#endif
  uint8_t found = 0u;
  dm_lock(h);
  for (size_t i = 0u; i < h->tray_count; ++i) {
    if (h->trays[i].tray_id != a->tray_id) continue;
#ifdef _WIN32
    hwnd = h->trays[i].hwnd;
    os_uid = h->trays[i].os_uid;
    hicon = h->trays[i].hicon;
#endif
    dm_free_tray_strings(&h->trays[i]);
    dm_free_item_list(&h->trays[i].menu);
    if (i + 1u < h->tray_count) {
      memmove(&h->trays[i], &h->trays[i + 1u], (h->tray_count - i - 1u) * sizeof(TrayEntry));
    }
    h->tray_count -= 1u;
    found = 1u;
    break;
  }
  dm_unlock(h);

  if (!found) {
    a->rc = NVE_DM_WIN_NOT_FOUND;
    return;
  }
#ifdef _WIN32
  if (hwnd != NULL && os_uid != 0u) {
    NOTIFYICONDATAW nid;
    memset(&nid, 0, sizeof(nid));
    nid.cbSize = sizeof(NOTIFYICONDATAW);
    nid.hWnd = hwnd;
    nid.uID = (UINT)os_uid;
    (void)Shell_NotifyIconW(NIM_DELETE, &nid);
  }
  if (hicon != NULL) DestroyIcon(hicon);
#endif
  a->rc = NVE_DM_WIN_OK;
}

int32_t nve_dm_win_remove_tray_icon(NveDmWinHost* host, uint32_t tray_id) {
  if (tray_id == 0u || host == NULL) return NVE_DM_WIN_INVALID_ARG;
  RemoveTrayArgs args;
  args.host = host;
  args.tray_id = tray_id;
  args.rc = NVE_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_remove_tray_work, &args);
  if (dispatch_rc != NVE_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_remove_tray_work(&args);
  return args.rc;
#endif
}

int32_t nve_dm_win_get_tray_anchor_rect(
    const NveDmWinHost* host,
    uint32_t tray_id,
    NveDmWinTrayAnchorRect* out_rect) {
  if (tray_id == 0u || host == NULL || out_rect == NULL) return NVE_DM_WIN_INVALID_ARG;
  memset(out_rect, 0, sizeof(*out_rect));
#ifdef _WIN32
  HWND hwnd = NULL;
  uint16_t os_uid = 0u;
  uint8_t visible = 0u;
  uint8_t found = 0u;
  dm_lock(host);
  TrayEntry* t = dm_find_tray_locked(host, tray_id);
  if (t != NULL) {
    found = 1u;
    hwnd = t->hwnd;
    os_uid = t->os_uid;
    visible = t->visible;
  }
  dm_unlock(host);
  if (!found) return NVE_DM_WIN_NOT_FOUND;
  if (!visible || hwnd == NULL || os_uid == 0u) return NVE_DM_WIN_OK_NONE;
  return dm_compute_tray_anchor(hwnd, os_uid, visible, NULL, out_rect) ? NVE_DM_WIN_OK
                                                                       : NVE_DM_WIN_OK_NONE;
#else
  dm_lock(host);
  TrayEntry* t = dm_find_tray_locked(host, tray_id);
  uint8_t found = t != NULL ? 1u : 0u;
  dm_unlock(host);
  return found ? NVE_DM_WIN_OK_NONE : NVE_DM_WIN_NOT_FOUND;
#endif
}

uint8_t nve_dm_win_dispatch_command(
    NveDmWinHost* host,
    uint32_t target_surface_id,
    uint32_t item_id,
    uint8_t source,
    uint32_t surface_id,
    uint32_t reload_gen) {
  if (host == NULL) return 0u;
  uint8_t matched = 0u;
  dm_lock(host);
  if (source == NVE_DM_SOURCE_WINDOW_MENU_BAR) {
    WindowEntry* w = dm_find_window_locked(host, target_surface_id);
    if (w != NULL) {
#ifdef _WIN32
      matched = dm_toggle_item_list(&w->menu, item_id, w->hmenu);
#else
      matched = dm_toggle_item_list(&w->menu, item_id, NULL);
#endif
    }
  } else if (source == NVE_DM_SOURCE_TRAY_MENU) {
    TrayEntry* t = dm_find_tray_locked(host, target_surface_id);
    if (t != NULL) {
      matched = dm_toggle_item_list(&t->menu, item_id, NULL);
    } else {
      for (size_t i = 0u; i < host->tray_count; ++i) {
        if (dm_toggle_item_list(&host->trays[i].menu, item_id, NULL)) {
          matched = 1u;
          break;
        }
      }
    }
  } else {
    matched = 1u;
  }
  dm_unlock(host);
  if (!matched) return 0u;
  uint32_t emit_sid = (source == NVE_DM_SOURCE_TRAY_MENU) ? 0u : target_surface_id;
  dm_emit_menu_action(host, surface_id, reload_gen, source, emit_sid, item_id);
  return 1u;
}

uint8_t nve_dm_win_resolve_window_command_id(
    const NveDmWinHost* host,
    uint32_t surface_id,
    uint16_t cmd_id,
    uint32_t* out_item_id) {
  if (host == NULL || cmd_id == 0u || out_item_id == NULL) return 0u;
  uint8_t found = 0u;
  dm_lock(host);
  WindowEntry* w = dm_find_window_locked(host, surface_id);
  if (w != NULL) {
    for (size_t i = 0u; i < w->menu.count; ++i) {
      if (w->menu.items[i].cmd_id == cmd_id) {
        *out_item_id = w->menu.items[i].id;
        found = 1u;
        break;
      }
    }
  }
  dm_unlock(host);
  return found;
}

uint8_t nve_dm_win_command_id_for_item(
    const NveDmWinHost* host,
    uint32_t surface_id,
    uint32_t item_id,
    uint16_t* out_cmd_id) {
  if (host == NULL || item_id == 0u || out_cmd_id == NULL) return 0u;
  uint8_t found = 0u;
  dm_lock(host);
  WindowEntry* w = dm_find_window_locked(host, surface_id);
  if (w != NULL) {
    for (size_t i = 0u; i < w->menu.count; ++i) {
      if (w->menu.items[i].id == item_id && w->menu.items[i].cmd_id != 0u) {
        *out_cmd_id = w->menu.items[i].cmd_id;
        found = 1u;
        break;
      }
    }
  }
  dm_unlock(host);
  return found;
}

uint8_t nve_dm_win_dispatch_tray_event(
    NveDmWinHost* host,
    uint32_t tray_id,
    uint8_t trigger,
    const NveDmWinTrayAnchorRect* anchor) {
  if (host == NULL) return 0u;
  dm_lock(host);
  uint8_t exists = dm_find_tray_locked(host, tray_id) != NULL ? 1u : 0u;
  dm_unlock(host);
  if (!exists) return 0u;
  dm_emit_tray_activated(host, 0u, 0u, tray_id, trigger, anchor);
  return 1u;
}

void nve_dm_win_notify_context_menu_closed(
    NveDmWinHost* host,
    uint64_t request_id,
    uint32_t surface_id,
    uint32_t reload_gen) {
  if (host == NULL) return;
  dm_emit_ctx_closed(host, surface_id, reload_gen, request_id);
}

static uint8_t dm_deliver_pending_ctx(
    PendingCtxEntry* pending,
    nve_dm_win_pending_ctx_cb cb,
    void* ctx) {
  if (cb != NULL) {
    NveDmWinItem* views = NULL;
    if (pending->items.count > 0u) {
      views = (NveDmWinItem*)malloc(pending->items.count * sizeof(NveDmWinItem));
      if (views != NULL) {
        for (size_t i = 0u; i < pending->items.count; ++i) {
          views[i] = dm_item_view(&pending->items.items[i]);
        }
      }
    }
    NveDmWinContextMenuReq req;
    req.request_id = pending->request_id;
    req.target_surface_id = pending->target_surface_id;
    req.surface_id = pending->surface_id;
    req.reload_gen = pending->reload_gen;
    req.x = pending->x;
    req.y = pending->y;
    req.items = views;
    req.item_count = views != NULL ? pending->items.count : 0u;
    cb(ctx, &req);
    free(views);
  }
  dm_free_pending_ctx(pending);
  return 1u;
}

uint8_t nve_dm_win_pop_pending_context_menu(
    NveDmWinHost* host,
    nve_dm_win_pending_ctx_cb cb,
    void* ctx) {
  if (host == NULL) return 0u;
  PendingCtxEntry pending;
  dm_lock(host);
  uint8_t got = dm_take_pending_ctx_locked(host, 0u, 0u, &pending);
  dm_unlock(host);
  return got ? dm_deliver_pending_ctx(&pending, cb, ctx) : 0u;
}

uint8_t nve_dm_win_take_pending_context_menu(
    NveDmWinHost* host,
    uint64_t request_id,
    nve_dm_win_pending_ctx_cb cb,
    void* ctx) {
  if (host == NULL) return 0u;
  PendingCtxEntry pending;
  dm_lock(host);
  uint8_t got = dm_take_pending_ctx_locked(host, 1u, request_id, &pending);
  dm_unlock(host);
  return got ? dm_deliver_pending_ctx(&pending, cb, ctx) : 0u;
}

uint8_t nve_dm_win_find_item(
    const NveDmWinHost* host,
    uint8_t scope_kind,
    uint32_t scope_id,
    uint32_t item_id,
    nve_dm_win_item_cb cb,
    void* ctx) {
  if (host == NULL) return 0u;
  uint8_t found = 0u;
  dm_lock(host);
  if (scope_kind == 0u || scope_kind == 1u) {
    for (size_t i = 0u; i < host->window_count && !found; ++i) {
      if (scope_kind == 1u && host->windows[i].surface_id != scope_id) continue;
      for (size_t j = 0u; j < host->windows[i].menu.count; ++j) {
        if (host->windows[i].menu.items[j].id == item_id) {
          NveDmWinItem v = dm_item_view(&host->windows[i].menu.items[j]);
          if (cb != NULL) cb(ctx, &v);
          found = 1u;
          break;
        }
      }
    }
  }
  if (!found && (scope_kind == 0u || scope_kind == 2u)) {
    for (size_t i = 0u; i < host->tray_count && !found; ++i) {
      if (scope_kind == 2u && host->trays[i].tray_id != scope_id) continue;
      for (size_t j = 0u; j < host->trays[i].menu.count; ++j) {
        if (host->trays[i].menu.items[j].id == item_id) {
          NveDmWinItem v = dm_item_view(&host->trays[i].menu.items[j]);
          if (cb != NULL) cb(ctx, &v);
          found = 1u;
          break;
        }
      }
    }
  }
  dm_unlock(host);
  return found;
}

void nve_dm_win_accelerator_entries(
    const NveDmWinHost* host,
    uint32_t surface_id,
    nve_dm_win_accels_cb cb,
    void* ctx) {
  if (host == NULL || cb == NULL) return;
  dm_lock(host);
  WindowEntry* w = dm_find_window_locked(host, surface_id);
  if (w != NULL && w->accel_count > 0u) {
    cb(ctx, w->accels, w->accel_count);
  }
  dm_unlock(host);
}

size_t nve_dm_win_tray_count(const NveDmWinHost* host) {
  if (host == NULL) return 0u;
  dm_lock(host);
  size_t n = host->tray_count;
  dm_unlock(host);
  return n;
}

uint8_t nve_dm_win_inspect_tray(
    const NveDmWinHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    nve_dm_win_str_cb on_tooltip,
    void* tooltip_ctx) {
  if (host == NULL || tray_id == 0u) return 0u;
  uint8_t found = 0u;
  dm_lock(host);
  TrayEntry* t = dm_find_tray_locked(host, tray_id);
  if (t != NULL) {
    found = 1u;
    if (out_visible != NULL) *out_visible = t->visible;
    if (out_menu_on_left_click != NULL) *out_menu_on_left_click = t->menu_on_left_click;
    if (on_tooltip != NULL) on_tooltip(tooltip_ctx, t->tooltip, t->tooltip_len);
  }
  dm_unlock(host);
  return found;
}
