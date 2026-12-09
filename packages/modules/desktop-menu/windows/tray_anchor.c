#include "internal.h"

#ifdef _WIN32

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

HICON dm_pick_and_create_tray_icon(
    const NvDmCTrayFrameView* frames,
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
  const NvDmCTrayFrameView* best = &frames[0];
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
      case ABE_TOP: return NV_DM_BAR_EDGE_TOP;
      case ABE_BOTTOM: return NV_DM_BAR_EDGE_BOTTOM;
      case ABE_LEFT: return NV_DM_BAR_EDGE_LEFT;
      case ABE_RIGHT: return NV_DM_BAR_EDGE_RIGHT;
      default: break;
    }
  }
  return NV_DM_BAR_EDGE_BOTTOM;
}

typedef struct DmRawMonitorEnumCtx {
  NvWinRawMonitor* out;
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
    NvWinRawMonitor* dst = &ctx->out[ctx->count];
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

uint8_t dm_compute_tray_anchor(
    HWND hwnd,
    uint16_t os_uid,
    uint8_t visible,
    const POINT* click_fallback_pt,
    NvDmCTrayAnchorRect* out) {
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
    NvWinRawMonitor raw[NV_WIN_LAYOUT_MAX_MONITORS];
    NvWinLogicalMonitor logical[NV_WIN_LAYOUT_MAX_MONITORS];
    DmRawMonitorEnumCtx ctx;
    size_t n;
    memset(&ctx, 0, sizeof(ctx));
    ctx.out = raw;
    ctx.cap = NV_WIN_LAYOUT_MAX_MONITORS;
    (void)EnumDisplayMonitors(NULL, NULL, dm_enum_raw_monitor_proc, (LPARAM)&ctx);
    n = ctx.count < ctx.cap ? ctx.count : ctx.cap;
    if (n > 0u) {
      nv_win_layout_monitors(raw, n, logical);
      nv_win_phys_rect_to_logical(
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

uint8_t dm_set_notify_version_v4(HWND hwnd, uint16_t os_uid) {
  NOTIFYICONDATAW ver;
  memset(&ver, 0, sizeof(ver));
  ver.cbSize = sizeof(NOTIFYICONDATAW);
  ver.hWnd = hwnd;
  ver.uID = (UINT)os_uid;
  ver.uVersion = NOTIFYICON_VERSION_4;
  return Shell_NotifyIconW(NIM_SETVERSION, &ver) != FALSE ? 1u : 0u;
}

void dm_reregister_all_trays(NvDmWinHost* h, HWND fallback_hwnd) {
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
      nid.uCallbackMessage = NV_DM_WIN_WM_TRAY_CALLBACK;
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

uint8_t dm_handle_tray_callback(NvDmWinHost* h, HWND hwnd, WPARAM wp, LPARAM lp) {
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
    trigger = nv_dm_c_win_classify_tray_msg(v4_active, (uint32_t)ev_msg);
    if (trigger != 0u) {
      exists = 1u;
      tray_id = t->tray_id;
      os_uid = t->os_uid;
      if (t->hwnd != NULL) tray_hwnd = t->hwnd;
      if (t->menu.count > 0u &&
          (trigger == NV_DM_TRAY_RIGHT_CLICK ||
           (trigger == NV_DM_TRAY_LEFT_CLICK && t->menu_on_left_click != 0u))) {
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

  NvDmCTrayAnchorRect anchor;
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
      dm_emit_menu_action(h, 0u, 0u, NV_DM_SOURCE_TRAY_MENU, 0u, chosen);
    }
    dm_free_item_list(&items_copy);
    if (opened) return 1u;
  } else {
    dm_free_item_list(&items_copy);
  }

  dm_emit_tray_activated(h, 0u, 0u, tray_id, trigger, &anchor);
  return 1u;
}

#else

typedef int nv_dm_win_tray_anchor_stub_tu;

#endif /* _WIN32 */
