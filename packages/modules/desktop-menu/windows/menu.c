#include "internal.h"

int32_t nv_dm_win_set_app_menu(
    NvDmWinHost* host,
    const NvDmWinItem* items,
    size_t item_count) {
  (void)host;
  int32_t v = nv_dm_c_validate_items((const NvDmCItemView*)items, item_count);
  return v != NV_DM_OK ? v : NV_DM_WIN_UNSUPPORTED;
}

typedef struct SetWinMenuArgs {
  NvDmWinHost* host;
  uint32_t surface_id;
  const NvDmWinItem* items;
  size_t item_count;
  int32_t rc;
} SetWinMenuArgs;

static void dm_set_window_menu_work(void* raw) {
  SetWinMenuArgs* a = (SetWinMenuArgs*)raw;
  NvDmWinHost* h = a->host;

  OwnedItemList cloned = {NULL, 0u};
  if (!dm_clone_raw_items(a->items, a->item_count, &cloned)) {
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
    return;
  }
  NvDmWinAccel* accels = NULL;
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
      a->rc = NV_DM_WIN_UNSUPPORTED;
      return;
    }
  }

  HMENU new_hmenu = dm_build_hmenu(&cloned, 0u);
  if (new_hmenu == NULL) {
    dm_free_item_list(&cloned);
    free(accels);
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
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
    a->rc = NV_DM_WIN_CANCELLED;
  } else {
    WindowEntry* w = dm_get_or_add_window_locked(h, a->surface_id);
    if (w == NULL || (h->own_message_window != 0u && w->hwnd == NULL)) {
      prev_hmenu = new_hmenu;
      prev_haccel = new_haccel;
      install_menu = NULL;
      dm_free_item_list(&cloned);
      free(accels);
      a->rc = (w == NULL) ? NV_DM_WIN_INTERNAL_ERROR : NV_DM_WIN_UNSUPPORTED;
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
      a->rc = NV_DM_WIN_OK;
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
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
    return;
  }
  dm_free_item_list(&w->menu);
  free(w->accels);
  w->menu = cloned;
  w->accels = accels;
  w->accel_count = accel_count;
  dm_unlock(h);
  a->rc = NV_DM_WIN_OK;
#endif
}

int32_t nv_dm_win_set_window_menu(
    NvDmWinHost* host,
    uint32_t surface_id,
    const NvDmWinItem* items,
    size_t item_count) {
  int32_t v = nv_dm_c_validate_items((const NvDmCItemView*)items, item_count);
  if (v != NV_DM_OK) return v;
  if (host == NULL) return NV_DM_WIN_INVALID_ARG;

  SetWinMenuArgs args;
  args.host = host;
  args.surface_id = surface_id;
  args.items = items;
  args.item_count = item_count;
  args.rc = NV_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, surface_id);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_set_window_menu_work, &args);
  if (dispatch_rc != NV_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_set_window_menu_work(&args);
  return args.rc;
#endif
}

typedef struct UpdateItemArgs {
  NvDmWinHost* host;
  const NvDmWinPatch* patch;
  int32_t rc;
} UpdateItemArgs;

static void dm_update_item_work(void* raw) {
  UpdateItemArgs* a = (UpdateItemArgs*)raw;
  NvDmWinHost* h = a->host;
  const NvDmWinPatch* patch = a->patch;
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
  a->rc = found ? NV_DM_WIN_OK : NV_DM_WIN_NOT_FOUND;
}

int32_t nv_dm_win_update_item(NvDmWinHost* host, const NvDmWinPatch* patch) {
  if (patch == NULL) return NV_DM_WIN_INVALID_ARG;
  int32_t v =
      nv_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  if (v != NV_DM_OK) return v;
  if (host == NULL) return NV_DM_WIN_INVALID_ARG;

  UpdateItemArgs args;
  args.host = host;
  args.patch = patch;
  args.rc = NV_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_update_item_work, &args);
  if (dispatch_rc != NV_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_update_item_work(&args);
  return args.rc;
#endif
}

int32_t nv_dm_win_show_context_menu(
    NvDmWinHost* host,
    const NvDmWinContextMenuReq* req) {
  if (req == NULL) return NV_DM_WIN_INVALID_ARG;
  int32_t v = nv_dm_c_validate_context_menu(
      req->request_id, req->x, req->y, (const NvDmCItemView*)req->items, req->item_count);
  if (v != NV_DM_OK) return v;
  if (host == NULL) return NV_DM_WIN_INVALID_ARG;

#ifdef _WIN32
  HWND target_hwnd = NULL;
  if (host->own_message_window != 0u || req->target_surface_id == 0u) {
    /* When `target_surface_id == 0` (pointer / status-window anchor) or running with our own
     * hidden message window, route through `msg_hwnd` so we never anchor inside an arbitrary
     * background window's client rect. */
    int32_t err = NV_DM_WIN_OK;
    target_hwnd = dm_ensure_message_window(host, &err);
    if (target_hwnd == NULL) return err;
    dm_lock(host);
    uint8_t pushed = dm_push_pending_ctx_locked(host, req);
    dm_unlock(host);
    if (!pushed) return NV_DM_WIN_INTERNAL_ERROR;
  } else {
    dm_lock(host);
    WindowEntry* w = dm_find_window_locked(host, req->target_surface_id);
    target_hwnd = w != NULL ? w->hwnd : NULL;
    uint8_t pushed = (target_hwnd != NULL) ? dm_push_pending_ctx_locked(host, req) : 0u;
    dm_unlock(host);
    if (target_hwnd == NULL) {
      dm_emit_ctx_closed(host, req->surface_id, req->reload_gen, req->request_id);
      return NV_DM_WIN_UNSUPPORTED;
    }
    if (!pushed) return NV_DM_WIN_INTERNAL_ERROR;
  }
  if (!PostMessageW(target_hwnd, NV_DM_WIN_WM_SHOW_CONTEXT_MENU, (WPARAM)req->request_id, 0)) {
    PendingCtxEntry removed;
    dm_lock(host);
    uint8_t got = dm_take_pending_ctx_locked(host, 1u, req->request_id, &removed);
    dm_unlock(host);
    if (got) dm_free_pending_ctx(&removed);
    dm_emit_ctx_closed(host, req->surface_id, req->reload_gen, req->request_id);
    return NV_DM_WIN_INTERNAL_ERROR;
  }
  return NV_DM_WIN_OK;
#else
  dm_lock(host);
  uint8_t pushed = dm_push_pending_ctx_locked(host, req);
  dm_unlock(host);
  return pushed ? NV_DM_WIN_OK : NV_DM_WIN_INTERNAL_ERROR;
#endif
}

uint8_t nv_dm_win_dispatch_command(
    NvDmWinHost* host,
    uint32_t target_surface_id,
    uint32_t item_id,
    uint8_t source,
    uint32_t surface_id,
    uint32_t reload_gen) {
  if (host == NULL) return 0u;
  uint8_t matched = 0u;
  dm_lock(host);
  if (source == NV_DM_SOURCE_WINDOW_MENU_BAR) {
    WindowEntry* w = dm_find_window_locked(host, target_surface_id);
    if (w != NULL) {
#ifdef _WIN32
      matched = dm_toggle_item_list(&w->menu, item_id, w->hmenu);
#else
      matched = dm_toggle_item_list(&w->menu, item_id, NULL);
#endif
    }
  } else if (source == NV_DM_SOURCE_TRAY_MENU) {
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
  uint32_t emit_sid = (source == NV_DM_SOURCE_TRAY_MENU) ? 0u : target_surface_id;
  dm_emit_menu_action(host, surface_id, reload_gen, source, emit_sid, item_id);
  return 1u;
}

uint8_t nv_dm_win_resolve_window_command_id(
    const NvDmWinHost* host,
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

uint8_t nv_dm_win_command_id_for_item(
    const NvDmWinHost* host,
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

void nv_dm_win_notify_context_menu_closed(
    NvDmWinHost* host,
    uint64_t request_id,
    uint32_t surface_id,
    uint32_t reload_gen) {
  if (host == NULL) return;
  dm_emit_ctx_closed(host, surface_id, reload_gen, request_id);
}

static uint8_t dm_deliver_pending_ctx(
    PendingCtxEntry* pending,
    nv_dm_win_pending_ctx_cb cb,
    void* ctx) {
  if (cb != NULL) {
    NvDmWinItem* views = NULL;
    if (pending->items.count > 0u) {
      views = (NvDmWinItem*)malloc(pending->items.count * sizeof(NvDmWinItem));
      if (views != NULL) {
        for (size_t i = 0u; i < pending->items.count; ++i) {
          views[i] = dm_item_view(&pending->items.items[i]);
        }
      }
    }
    NvDmWinContextMenuReq req;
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

uint8_t nv_dm_win_pop_pending_context_menu(
    NvDmWinHost* host,
    nv_dm_win_pending_ctx_cb cb,
    void* ctx) {
  if (host == NULL) return 0u;
  PendingCtxEntry pending;
  dm_lock(host);
  uint8_t got = dm_take_pending_ctx_locked(host, 0u, 0u, &pending);
  dm_unlock(host);
  return got ? dm_deliver_pending_ctx(&pending, cb, ctx) : 0u;
}

uint8_t nv_dm_win_take_pending_context_menu(
    NvDmWinHost* host,
    uint64_t request_id,
    nv_dm_win_pending_ctx_cb cb,
    void* ctx) {
  if (host == NULL) return 0u;
  PendingCtxEntry pending;
  dm_lock(host);
  uint8_t got = dm_take_pending_ctx_locked(host, 1u, request_id, &pending);
  dm_unlock(host);
  return got ? dm_deliver_pending_ctx(&pending, cb, ctx) : 0u;
}

uint8_t nv_dm_win_find_item(
    const NvDmWinHost* host,
    uint8_t scope_kind,
    uint32_t scope_id,
    uint32_t item_id,
    nv_dm_win_item_cb cb,
    void* ctx) {
  if (host == NULL) return 0u;
  uint8_t found = 0u;
  dm_lock(host);
  if (scope_kind == 0u || scope_kind == 1u) {
    for (size_t i = 0u; i < host->window_count && !found; ++i) {
      if (scope_kind == 1u && host->windows[i].surface_id != scope_id) continue;
      for (size_t j = 0u; j < host->windows[i].menu.count; ++j) {
        if (host->windows[i].menu.items[j].id == item_id) {
          NvDmWinItem v = dm_item_view(&host->windows[i].menu.items[j]);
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
          NvDmWinItem v = dm_item_view(&host->trays[i].menu.items[j]);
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

void nv_dm_win_accelerator_entries(
    const NvDmWinHost* host,
    uint32_t surface_id,
    nv_dm_win_accels_cb cb,
    void* ctx) {
  if (host == NULL || cb == NULL) return;
  dm_lock(host);
  WindowEntry* w = dm_find_window_locked(host, surface_id);
  if (w != NULL && w->accel_count > 0u) {
    cb(ctx, w->accels, w->accel_count);
  }
  dm_unlock(host);
}
