#include "internal.h"

_Static_assert(sizeof(NvDmWinCapabilities) == sizeof(NvDmCCapabilities),
               "NvDmWinCapabilities must match NvDmCCapabilities");
_Static_assert(sizeof(NvDmWinTrayAnchorRect) == sizeof(NvDmCTrayAnchorRect),
               "NvDmWinTrayAnchorRect must match NvDmCTrayAnchorRect");
_Static_assert(sizeof(NvDmWinItem) == sizeof(NvDmCItemView),
               "NvDmWinItem must match NvDmCItemView");
_Static_assert(offsetof(NvDmWinItem, id) == offsetof(NvDmCItemView, id), "id offset");
_Static_assert(offsetof(NvDmWinItem, accelerator_len) ==
                   offsetof(NvDmCItemView, accelerator_len),
               "accelerator_len offset");
_Static_assert(sizeof(NvDmWinTrayFrame) == sizeof(NvDmCTrayFrameView),
               "NvDmWinTrayFrame must match NvDmCTrayFrameView");
_Static_assert(sizeof(NvDmWinTrayPatch) == sizeof(NvDmCTrayPatchView),
               "NvDmWinTrayPatch must match NvDmCTrayPatchView");

/* --- Cross-platform lock & refcount helpers --- */

static uint64_t dm_current_tid(void) {
#ifdef _WIN32
  return (uint64_t)GetCurrentThreadId();
#else
  return (uint64_t)(uintptr_t)pthread_self();
#endif
}

void dm_lock(const NvDmWinHost* h) {
#ifdef _WIN32
  EnterCriticalSection(&((NvDmWinHost*)h)->mu);
#else
  pthread_mutex_lock(&((NvDmWinHost*)h)->mu);
#endif
}

void dm_unlock(const NvDmWinHost* h) {
#ifdef _WIN32
  LeaveCriticalSection(&((NvDmWinHost*)h)->mu);
#else
  pthread_mutex_unlock(&((NvDmWinHost*)h)->mu);
#endif
}

void dm_wait_callbacks_locked(NvDmWinHost* h) {
  uint64_t self = dm_current_tid();
  while (h->cb_tracker.in_flight > nv_dm_c_cb_self_depth(&h->cb_tracker, self)) {
#ifdef _WIN32
    SleepConditionVariableCS(&h->cv, &h->mu, INFINITE);
#else
    pthread_cond_wait(&h->cv, &h->mu);
#endif
  }
}

static void dm_wake_waiters_locked(NvDmWinHost* h) {
#ifdef _WIN32
  WakeAllConditionVariable(&h->cv);
#else
  pthread_cond_broadcast(&h->cv);
#endif
}

static void dm_mark_cb_enter_locked(NvDmWinHost* h) {
  nv_dm_c_cb_enter(&h->cb_tracker, dm_current_tid());
}

static void dm_mark_cb_exit(NvDmWinHost* h) {
  dm_lock(h);
  nv_dm_c_cb_leave(&h->cb_tracker, dm_current_tid());
  dm_wake_waiters_locked(h);
  dm_unlock(h);
}

void dm_emit_menu_action(
    NvDmWinHost* h,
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
  nv_dm_win_menu_action_cb fn = h->callbacks.on_menu_action;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  fn(ctx, sid, rgen, source, target_sid, iid);
  dm_mark_cb_exit(h);
}

void dm_emit_ctx_closed(NvDmWinHost* h, uint32_t sid, uint32_t rgen, uint64_t req_id) {
  dm_lock(h);
  if (!h->alive || h->callbacks.on_context_menu_closed == NULL) {
    dm_unlock(h);
    return;
  }
  nv_dm_win_ctx_closed_cb fn = h->callbacks.on_context_menu_closed;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  fn(ctx, sid, rgen, req_id);
  dm_mark_cb_exit(h);
}

void dm_emit_tray_activated(
    NvDmWinHost* h,
    uint32_t sid,
    uint32_t rgen,
    uint32_t tray_id,
    uint8_t trigger,
    const NvDmWinTrayAnchorRect* anchor) {
  dm_lock(h);
  if (!h->alive || h->callbacks.on_tray_activated == NULL) {
    dm_unlock(h);
    return;
  }
  nv_dm_win_tray_activated_cb fn = h->callbacks.on_tray_activated;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  NvDmWinTrayAnchorRect zero_anchor;
  memset(&zero_anchor, 0, sizeof(zero_anchor));
  fn(ctx, sid, rgen, tray_id, trigger, anchor != NULL ? anchor : &zero_anchor);
  dm_mark_cb_exit(h);
}

void dm_emit_tray_availability(NvDmWinHost* h, uint8_t available) {
  dm_lock(h);
  if (!h->alive || h->callbacks.on_tray_availability_changed == NULL) {
    dm_unlock(h);
    return;
  }
  nv_dm_win_tray_availability_cb fn = h->callbacks.on_tray_availability_changed;
  void* ctx = h->callbacks.ctx;
  dm_mark_cb_enter_locked(h);
  dm_unlock(h);

  fn(ctx, available);
  dm_mark_cb_exit(h);
}

void dm_free_host_storage(NvDmWinHost* h) {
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
  nv_dm_c_cb_tracker_destroy(&h->cb_tracker);
#ifdef _WIN32
  DeleteCriticalSection(&h->mu);
#else
  pthread_cond_destroy(&h->cv);
  pthread_mutex_destroy(&h->mu);
#endif
  free(h);
}

#ifdef _WIN32
void dm_retain(NvDmWinHost* h) {
  InterlockedIncrement(&h->refcount);
}

void dm_release(NvDmWinHost* h) {
  if (h != NULL && InterlockedDecrement(&h->refcount) == 0) {
    dm_free_host_storage(h);
  }
}
#endif

/* --- Public Host Lifecycle & Capabilities API --- */

NvDmWinHost* nv_dm_win_host_create(uint8_t own_message_window, NvDmWinCallbacks callbacks) {
  NvDmWinHost* h = (NvDmWinHost*)calloc(1u, sizeof(NvDmWinHost));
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

void nv_dm_win_host_set_callbacks(NvDmWinHost* host, NvDmWinCallbacks callbacks) {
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

void nv_dm_win_host_shutdown(NvDmWinHost* host) {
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
      if (cf->remove_fn(mtears[i].hwnd, dm_bound_subclass_proc, NV_WIN_SUBCLASS_ID)) {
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

void nv_dm_win_host_destroy(NvDmWinHost* host) {
  if (host == NULL) return;
  nv_dm_win_host_shutdown(host);
#ifdef _WIN32
  dm_release(host);
#else
  dm_free_host_storage(host);
#endif
}

void nv_dm_win_capabilities(const NvDmWinHost* host, NvDmWinCapabilities* out) {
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

uint32_t nv_dm_win_taskbar_created_msg(void) {
#ifdef _WIN32
  return (uint32_t)dm_taskbar_created_msg();
#else
  return 0u;
#endif
}
