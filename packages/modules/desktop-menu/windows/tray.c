#include "internal.h"

typedef struct SetTrayArgs {
  NvDmWinHost* host;
  const NvDmWinTraySpec* spec;
  int32_t rc;
} SetTrayArgs;

static void dm_set_tray_work(void* raw) {
  SetTrayArgs* a = (SetTrayArgs*)raw;
  NvDmWinHost* h = a->host;
  const NvDmWinTraySpec* spec = a->spec;

  OwnedItemList cloned_menu = {NULL, 0u};
  if (!dm_clone_raw_items(spec->menu_items, spec->menu_item_count, &cloned_menu)) {
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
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
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
    return;
  }

#ifdef _WIN32
  /* Always own tray icons on the host's dedicated hidden top-level `WS_POPUP` window so
   * 0-window accessory mode works and closing an app window never destroys live tray icons. */
  int32_t err = NV_DM_WIN_OK;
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
    a->rc = NV_DM_WIN_CANCELLED;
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
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
    return;
  }

  HICON next_icon = dm_pick_and_create_tray_icon(spec->frames, spec->frame_count, hwnd);
  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(NOTIFYICONDATAW);
  nid.hWnd = hwnd;
  nid.uID = (UINT)os_uid;
  nid.uFlags = NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP | NIF_STATE;
  nid.uCallbackMessage = NV_DM_WIN_WM_TRAY_CALLBACK;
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
    a->rc = NV_DM_WIN_UNSUPPORTED;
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
      a->rc = NV_DM_WIN_INTERNAL_ERROR;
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
      a->rc = NV_DM_WIN_OK;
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
    if (a->rc == NV_DM_WIN_OK) a->rc = NV_DM_WIN_CANCELLED;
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
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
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
  a->rc = NV_DM_WIN_OK;
#endif
}

int32_t nv_dm_win_set_tray_icon(NvDmWinHost* host, const NvDmWinTraySpec* spec) {
  if (spec == NULL) return NV_DM_WIN_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NvDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NvDmCItemView*)spec->menu_items, spec->menu_item_count);
  if (v != NV_DM_OK) return v;
  if (host == NULL) return NV_DM_WIN_INVALID_ARG;

  SetTrayArgs args;
  args.host = host;
  args.spec = spec;
  args.rc = NV_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_set_tray_work, &args);
  if (dispatch_rc != NV_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_set_tray_work(&args);
  return args.rc;
#endif
}

typedef struct UpdateTrayArgs {
  NvDmWinHost* host;
  const NvDmWinTrayPatch* patch;
  int32_t rc;
} UpdateTrayArgs;

static void dm_update_tray_work(void* raw) {
  UpdateTrayArgs* a = (UpdateTrayArgs*)raw;
  NvDmWinHost* h = a->host;
  const NvDmWinTrayPatch* patch = a->patch;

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
    a->rc = NV_DM_WIN_INTERNAL_ERROR;
    return;
  }

  dm_lock(h);
  TrayEntry* t = dm_find_tray_locked(h, patch->tray_id);
  if (t == NULL) {
    dm_unlock(h);
    free(next_title);
    free(next_tip);
    a->rc = NV_DM_WIN_NOT_FOUND;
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
  a->rc = NV_DM_WIN_OK;
}

int32_t nv_dm_win_update_tray_icon(NvDmWinHost* host, const NvDmWinTrayPatch* patch) {
  if (patch == NULL) return NV_DM_WIN_INVALID_ARG;
  int32_t v = nv_dm_c_validate_tray_patch((const NvDmCTrayPatchView*)patch);
  if (v != NV_DM_OK) return v;
  if (host == NULL) return NV_DM_WIN_INVALID_ARG;

  UpdateTrayArgs args;
  args.host = host;
  args.patch = patch;
  args.rc = NV_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_update_tray_work, &args);
  if (dispatch_rc != NV_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_update_tray_work(&args);
  return args.rc;
#endif
}

typedef struct RemoveTrayArgs {
  NvDmWinHost* host;
  uint32_t tray_id;
  int32_t rc;
} RemoveTrayArgs;

static void dm_remove_tray_work(void* raw) {
  RemoveTrayArgs* a = (RemoveTrayArgs*)raw;
  NvDmWinHost* h = a->host;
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
    a->rc = NV_DM_WIN_NOT_FOUND;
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
  a->rc = NV_DM_WIN_OK;
}

int32_t nv_dm_win_remove_tray_icon(NvDmWinHost* host, uint32_t tray_id) {
  if (tray_id == 0u || host == NULL) return NV_DM_WIN_INVALID_ARG;
  RemoveTrayArgs args;
  args.host = host;
  args.tray_id = tray_id;
  args.rc = NV_DM_WIN_OK;
#ifdef _WIN32
  dm_lock(host);
  HWND ui_hwnd = dm_find_ui_hwnd_locked(host, 0u);
  dm_unlock(host);
  int32_t dispatch_rc = dm_run_on_ui_thread(ui_hwnd, dm_remove_tray_work, &args);
  if (dispatch_rc != NV_DM_WIN_OK) return dispatch_rc;
  return args.rc;
#else
  dm_remove_tray_work(&args);
  return args.rc;
#endif
}

int32_t nv_dm_win_get_tray_anchor_rect(
    const NvDmWinHost* host,
    uint32_t tray_id,
    NvDmWinTrayAnchorRect* out_rect) {
  if (tray_id == 0u || host == NULL || out_rect == NULL) return NV_DM_WIN_INVALID_ARG;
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
  if (!found) return NV_DM_WIN_NOT_FOUND;
  if (!visible || hwnd == NULL || os_uid == 0u) return NV_DM_WIN_OK_NONE;
  return dm_compute_tray_anchor(hwnd, os_uid, visible, NULL, out_rect) ? NV_DM_WIN_OK
                                                                       : NV_DM_WIN_OK_NONE;
#else
  dm_lock(host);
  TrayEntry* t = dm_find_tray_locked(host, tray_id);
  uint8_t found = t != NULL ? 1u : 0u;
  dm_unlock(host);
  return found ? NV_DM_WIN_OK_NONE : NV_DM_WIN_NOT_FOUND;
#endif
}

uint8_t nv_dm_win_dispatch_tray_event(
    NvDmWinHost* host,
    uint32_t tray_id,
    uint8_t trigger,
    const NvDmWinTrayAnchorRect* anchor) {
  if (host == NULL) return 0u;
  dm_lock(host);
  uint8_t exists = dm_find_tray_locked(host, tray_id) != NULL ? 1u : 0u;
  dm_unlock(host);
  if (!exists) return 0u;
  dm_emit_tray_activated(host, 0u, 0u, tray_id, trigger, anchor);
  return 1u;
}

size_t nv_dm_win_tray_count(const NvDmWinHost* host) {
  if (host == NULL) return 0u;
  dm_lock(host);
  size_t n = host->tray_count;
  dm_unlock(host);
  return n;
}

uint8_t nv_dm_win_inspect_tray(
    const NvDmWinHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    nv_dm_win_str_cb on_tooltip,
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
