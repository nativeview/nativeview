#include "internal.h"

#ifdef _WIN32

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

UINT dm_taskbar_created_msg(void) {
  InitOnceExecuteOnce(&g_taskbar_msg_once, dm_init_taskbar_msg_once, NULL, NULL);
  return g_taskbar_created_msg;
}

/* --- Dynamic comctl32 & DPI proc loaders (MSVC /W4 /WX clean union casts) --- */

typedef int(WINAPI* NvGetSystemMetricsForDpiFn)(int, UINT);
typedef HRESULT(WINAPI* NvGetDpiForMonitorFn)(HMONITOR, int, UINT*, UINT*);

static INIT_ONCE g_comctl_once = INIT_ONCE_STATIC_INIT;
static ComctlFns g_comctl = {NULL, NULL, NULL};

static INIT_ONCE g_dpi_once = INIT_ONCE_STATIC_INIT;
static NvGetSystemMetricsForDpiFn g_get_metrics_for_dpi = NULL;
static NvGetDpiForMonitorFn g_get_dpi_for_monitor = NULL;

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
    union { FARPROC raw; NvSetWindowSubclassFn fn; } su;
    union { FARPROC raw; NvRemoveWindowSubclassFn fn; } ru;
    union { FARPROC raw; NvDefSubclassProcFn fn; } du;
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

const ComctlFns* dm_comctl_fns(void) {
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
      union { FARPROC raw; NvGetSystemMetricsForDpiFn fn; } u;
      u.raw = p;
      g_get_metrics_for_dpi = u.fn;
    }
  }
  HMODULE shcore = LoadLibraryW(L"shcore.dll");
  if (shcore != NULL) {
    FARPROC p = dm_resolve_proc(shcore, "GetDpiForMonitor", 0u);
    if (p != NULL) {
      union { FARPROC raw; NvGetDpiForMonitorFn fn; } u;
      u.raw = p;
      g_get_dpi_for_monitor = u.fn;
    } else {
      FreeLibrary(shcore);
    }
  }
  return TRUE;
}

UINT dm_get_monitor_dpi(HMONITOR mon) {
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

int dm_get_sm_cxsmicon_for_dpi(UINT dpi) {
  InitOnceExecuteOnce(&g_dpi_once, dm_init_dpi_once, NULL, NULL);
  int sz = 0;
  if (g_get_metrics_for_dpi != NULL && dpi > 0u) {
    sz = g_get_metrics_for_dpi(SM_CXSMICON, dpi);
  }
  if (sz <= 0) sz = GetSystemMetrics(SM_CXSMICON);
  return sz > 0 ? sz : 16;
}

/* --- Win32 UTF-16, HMENU, HACCEL, popup, and UI-thread helpers --- */

wchar_t* dm_utf8_to_wide(const char* utf8, size_t len) {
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

void dm_fill_nid_tip(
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
  if (raw_len == 0u && it->kind == NV_DM_KIND_PREDEFINED) {
    raw = nv_dm_c_predefined_default_label(it->role);
    raw_len = strlen(raw);
  }
  char accel_buf[64];
  size_t accel_len = 0u;
  if (with_accel && it->accelerator_len > 0u) {
    NvDmCParsedAccel parsed;
    if (nv_dm_c_parse_accelerator(it->accelerator, it->accelerator_len, &parsed)) {
      accel_len = nv_dm_c_format_accel_non_macos(&parsed, accel_buf, sizeof(accel_buf));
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

HMENU dm_build_hmenu(OwnedItemList* list, uint8_t popup) {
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
    if (it->kind == NV_DM_KIND_SEPARATOR) {
      AppendMenuW(parent, MF_SEPARATOR, 0u, NULL);
    } else if (it->kind == NV_DM_KIND_SUBMENU) {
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
      if ((it->kind == NV_DM_KIND_CHECKBOX || it->kind == NV_DM_KIND_RADIO) && it->checked) {
        flags |= MF_CHECKED;
      }
      AppendMenuW(parent, flags, (UINT_PTR)it->cmd_id, wlbl != NULL ? wlbl : L"");
      free(wlbl);
    }
  }
  free(parents);
  return root;
}

void dm_patch_hmenu_item(HMENU root, const OwnedItem* it, const NvDmWinPatch* patch) {
  MENUITEMINFOW mii;
  memset(&mii, 0, sizeof(mii));
  mii.cbSize = sizeof(MENUITEMINFOW);
  wchar_t* wlbl = NULL;
  if (it->kind == NV_DM_KIND_SUBMENU) {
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

HACCEL dm_build_haccel(const NvDmWinAccel* entries, size_t count) {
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

uint8_t dm_track_ephemeral_popup(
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

HWND dm_find_ui_hwnd_locked(const NvDmWinHost* h, uint32_t preferred_sid) {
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

int32_t dm_run_on_ui_thread(HWND ui_hwnd, void (*fn)(void*), void* arg) {
  if (ui_hwnd != NULL && IsWindow(ui_hwnd)) {
    DWORD ui_tid = GetWindowThreadProcessId(ui_hwnd, NULL);
    if (ui_tid != 0u && ui_tid != GetCurrentThreadId()) {
      DmInvokeTask task;
      task.fn = fn;
      task.arg = arg;
      task.executed = 0u;
      (void)SendMessageW(ui_hwnd, NV_DM_WIN_WM_MENU_INVOKE, 0u, (LPARAM)&task);
      return task.executed != 0u ? NV_DM_WIN_OK : NV_DM_WIN_CANCELLED;
    }
  }
  fn(arg);
  return NV_DM_WIN_OK;
}

#else

typedef int nv_dm_win_ui_stub_tu;

#endif /* _WIN32 */
