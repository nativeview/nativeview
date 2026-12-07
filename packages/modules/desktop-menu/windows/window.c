#include "internal.h"

#ifdef _WIN32

static LRESULT CALLBACK dm_msg_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
  if (msg == WM_NCDESTROY) {
    LONG_PTR prev = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    if (prev != 0) {
      dm_release((NvDmWinHost*)prev);
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
  }
  LONG_PTR raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
  if (raw == 0) return DefWindowProcW(hwnd, msg, wp, lp);
  NvDmWinHost* h = (NvDmWinHost*)raw;
  dm_retain(h);
  LRESULT res = 0;
  UINT tb_msg = dm_taskbar_created_msg();
  if (tb_msg != 0u && msg == tb_msg) {
    dm_reregister_all_trays(h, hwnd);
  } else if (msg == NV_DM_WIN_WM_MENU_INVOKE) {
    DmInvokeTask* task = (DmInvokeTask*)lp;
    if (task != NULL && task->fn != NULL) {
      task->executed = 1u;
      task->fn(task->arg);
    }
  } else if (msg == NV_DM_WIN_WM_SHOW_CONTEXT_MENU) {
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
                            NV_DM_SOURCE_CONTEXT_MENU, pending.target_surface_id, chosen);
      }
      dm_emit_ctx_closed(h, pending.surface_id, pending.reload_gen, pending.request_id);
      dm_free_pending_ctx(&pending);
    }
  } else if (msg == NV_DM_WIN_WM_TRAY_CALLBACK) {
    (void)dm_handle_tray_callback(h, hwnd, wp, lp);
  } else {
    res = DefWindowProcW(hwnd, msg, wp, lp);
  }
  dm_release(h);
  return res;
}

LRESULT CALLBACK dm_bound_subclass_proc(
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
  NvDmWinHost* h = (NvDmWinHost*)ref_data;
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
    if (cf != NULL && cf->remove_fn(hwnd, dm_bound_subclass_proc, NV_WIN_SUBCLASS_ID)) {
      dm_release(h);
    }
    LRESULT r = cf != NULL ? cf->def_fn(hwnd, msg, wp, lp) : DefWindowProcW(hwnd, msg, wp, lp);
    dm_release(h);
    return r;
  }
  if (msg == NV_DM_WIN_WM_MENU_INVOKE) {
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
        dm_emit_menu_action(h, 0u, 0u, NV_DM_SOURCE_WINDOW_MENU_BAR, sid, item_id);
        dm_release(h);
        return 0;
      }
    }
  }
  LRESULT r = cf != NULL ? cf->def_fn(hwnd, msg, wp, lp) : DefWindowProcW(hwnd, msg, wp, lp);
  dm_release(h);
  return r;
}

HWND dm_ensure_message_window(NvDmWinHost* h, int32_t* out_err) {
  dm_lock(h);
  if (!h->alive) {
    dm_unlock(h);
    *out_err = NV_DM_WIN_CANCELLED;
    return NULL;
  }
  if (h->msg_hwnd != NULL) {
    HWND existing = h->msg_hwnd;
    dm_unlock(h);
    *out_err = NV_DM_WIN_OK;
    return existing;
  }
  dm_unlock(h);

#ifdef NV_DESKTOP_MENU_WIN_RUST_BUILD
  static const wchar_t kClassName[] = L"NvDesktopMenuCoreMsgWinRust";
#else
  static const wchar_t kClassName[] = L"NvDesktopMenuCoreMsgWin";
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
    *out_err = NV_DM_WIN_UNSUPPORTED;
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
      *out_err = NV_DM_WIN_CANCELLED;
      return NULL;
    }
    *out_err = NV_DM_WIN_OK;
    return winner;
  }
  *out_err = NV_DM_WIN_OK;
  return w;
}

#endif /* _WIN32 */

/* --- Public Window Binding & Message Dispatch API --- */

void nv_dm_win_bind_window_hwnd(NvDmWinHost* host, uint32_t surface_id, void* raw_hwnd) {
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
      nv_dm_win_unbind_window_hwnd(host, stale[i]);
    }

    const ComctlFns* cf = dm_comctl_fns();
    if (cf == NULL) return;
    dm_retain(host);
    if (!cf->set_fn(hwnd, dm_bound_subclass_proc, NV_WIN_SUBCLASS_ID, (DWORD_PTR)host)) {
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
      if (cf->remove_fn(hwnd, dm_bound_subclass_proc, NV_WIN_SUBCLASS_ID)) {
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

void nv_dm_win_unbind_window_hwnd(NvDmWinHost* host, uint32_t surface_id) {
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
      if (cf != NULL && cf->remove_fn(detach_hwnd, dm_bound_subclass_proc, NV_WIN_SUBCLASS_ID)) {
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

uint8_t nv_dm_win_handle_window_message(
    NvDmWinHost* host,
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
  if (msg == NV_DM_WIN_WM_MENU_INVOKE) {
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
    if (!nv_dm_win_resolve_window_command_id(host, surface_id, cmd_id, &item_id)) return 0u;
    return nv_dm_win_dispatch_command(host, surface_id, item_id, NV_DM_SOURCE_WINDOW_MENU_BAR,
                                       0u, 0u);
  }
  if (msg == NV_DM_WIN_WM_SHOW_CONTEXT_MENU) {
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
      (void)nv_dm_win_dispatch_command(host, pending.target_surface_id, chosen,
                                        NV_DM_SOURCE_CONTEXT_MENU, pending.surface_id,
                                        pending.reload_gen);
    }
    dm_emit_ctx_closed(host, pending.surface_id, pending.reload_gen, pending.request_id);
    dm_free_pending_ctx(&pending);
    return 1u;
  }
  if (msg == NV_DM_WIN_WM_TRAY_CALLBACK) {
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

void* nv_dm_win_accelerator_table(const NvDmWinHost* host, uint32_t surface_id) {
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

void* nv_dm_win_accelerator_table_for_hwnd(const NvDmWinHost* host, void* raw_hwnd) {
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
