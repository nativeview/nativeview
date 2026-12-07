#include "core.h"
#include <nv/notifications/validation.h>

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef _WIN32_IE
#define _WIN32_IE 0x0600
#endif
#include <windows.h>
#include <shellapi.h>

#define NV_WIN_NOTIFY_MSG (WM_APP + 0x4Eu)
#define NV_WIN_MAX_ID_BUF ((size_t)NV_MAX_NOTIFICATION_ID_BYTES + 1u)

static const wchar_t kNvNotifyWndClass[] = L"NvNotificationsMsgWindowClass";
static SRWLOCK g_nv_win_class_lock = SRWLOCK_INIT;
static LONG g_nv_win_class_refs = 0;

/* Tracks active notification state keyed by monotonic 16-bit icon generation `uid` so delayed
 * `NIN_BALLOONTIMEOUT` messages for superseded balloons are never attributed to a newer ID.
 * Note: Win32 `Shell_NotifyIconW` balloons display one balloon at a time and do not render
 * interactive action buttons (requiring WinRT Toast + AUMID/MSIX). */
typedef struct NvWinTrackedSlot {
  uint16_t uid;
  uint8_t active;
  char id[NV_WIN_MAX_ID_BUF];
  size_t id_len;
} NvWinTrackedSlot;

struct NvNotificationsWinHost {
  /* Serializes `Shell_NotifyIconW` RPCs outside `cs` so `wndproc` never deadlocks on `cs`. */
  CRITICAL_SECTION icon_cs;
  /* Protects in-memory state (`hwnd`, `stopping`, `started_ok`, `on_event`, `ctx`, `slots`). */
  CRITICAL_SECTION cs;
  nv_notifications_win_event_cb on_event;
  void* ctx;
  HANDLE thread;
  HANDLE ready_event;
  HWND hwnd;
  int stopping;
  int started_ok;
  uint16_t active_uid;
  uint16_t next_uid;
  NvWinTrackedSlot slots[NV_MAX_NOTIFICATION_PENDING_EVENTS];
  size_t slot_cursor;
};

static HINSTANCE nv_win_module_instance(void);
static LRESULT CALLBACK nv_win_notify_wndproc(HWND, UINT, WPARAM, LPARAM);

static HINSTANCE nv_win_module_instance(void) {
  HMODULE hmod = NULL;
  if (GetModuleHandleExW(
          GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
              GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
          (LPCWSTR)&nv_win_notify_wndproc,
          &hmod) &&
      hmod != NULL) {
    return (HINSTANCE)hmod;
  }
  return GetModuleHandleW(NULL);
}

static size_t nv_win_utf8_trunc_len(const uint8_t* bytes, size_t len, size_t max_bytes) {
  if (len <= max_bytes) return len;
  size_t n = max_bytes;
  while (n > 0u && (bytes[n] & 0xC0u) == 0x80u) {
    n -= 1u;
  }
  return n;
}

static void nv_win_copy_utf8_to_wide_trunc(
    const uint8_t* src,
    size_t src_len,
    wchar_t* dst,
    size_t dst_cap) {
  if (dst == NULL || dst_cap == 0u) return;
  dst[0] = L'\0';
  if (src == NULL || src_len == 0u || dst_cap == 1u) return;

  int needed = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)src, (int)src_len, NULL, 0);
  if (needed <= 0) return;

  if ((size_t)needed < dst_cap) {
    int written = MultiByteToWideChar(
        CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)src, (int)src_len, dst, (int)(dst_cap - 1u));
    if (written > 0) {
      dst[written] = L'\0';
    }
    return;
  }

  wchar_t* tmp = (wchar_t*)malloc(((size_t)needed + 1u) * sizeof(wchar_t));
  if (tmp == NULL) return;
  int written = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)src, (int)src_len, tmp, needed);
  if (written > 0) {
    size_t copy_len = dst_cap - 1u;
    if (copy_len > 0u && tmp[copy_len - 1u] >= 0xD800u && tmp[copy_len - 1u] <= 0xDBFFu) {
      copy_len -= 1u;
    }
    memcpy(dst, tmp, copy_len * sizeof(wchar_t));
    dst[copy_len] = L'\0';
  }
  free(tmp);
}

static uint16_t nv_win_alloc_uid_locked(NvNotificationsWinHost* host) {
  uint16_t candidate = host->next_uid;
  if (candidate == 0u || candidate >= 0xFFFEu) {
    candidate = 1u;
  } else {
    candidate = (uint16_t)(candidate + 1u);
  }
  host->next_uid = candidate;
  return candidate;
}

static void nv_win_emit_uid_event(NvNotificationsWinHost* host, uint16_t ev_uid, uint8_t kind) {
  char id_copy[NV_WIN_MAX_ID_BUF];
  size_t id_len = 0u;
  nv_notifications_win_event_cb cb = NULL;
  void* ctx = NULL;

  EnterCriticalSection(&host->cs);
  cb = host->on_event;
  ctx = host->ctx;
  /* Match strictly by `ev_uid` (or fallback to `active_uid` only if legacy shell sent 0). */
  uint16_t match_uid = (ev_uid != 0u) ? ev_uid : host->active_uid;
  if (match_uid != 0u && match_uid == host->active_uid) {
    for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
      if (host->slots[i].active && host->slots[i].uid == match_uid) {
        id_len = host->slots[i].id_len;
        if (id_len > 0u && id_len < sizeof(id_copy)) {
          memcpy(id_copy, host->slots[i].id, id_len);
          id_copy[id_len] = '\0';
        }
        host->slots[i].active = 0u;
        host->active_uid = 0u;
        break;
      }
    }
  }
  LeaveCriticalSection(&host->cs);

  if (cb != NULL && id_len > 0u) {
    cb(ctx, kind, (const uint8_t*)id_copy, id_len, NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX);
  }
}

static LRESULT CALLBACK nv_win_notify_wndproc(
    HWND hwnd,
    UINT msg,
    WPARAM wparam,
    LPARAM lparam) {
  if (msg == WM_NCCREATE) {
    const CREATESTRUCTW* cs = (const CREATESTRUCTW*)lparam;
    if (cs != NULL) {
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)cs->lpCreateParams);
    }
    return DefWindowProcW(hwnd, msg, wparam, lparam);
  }
  if (msg == NV_WIN_NOTIFY_MSG) {
    NvNotificationsWinHost* host =
        (NvNotificationsWinHost*)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (host != NULL) {
      UINT ev = LOWORD((DWORD)lparam);
      uint16_t ev_uid = (uint16_t)HIWORD((DWORD)lparam);
      if (ev == NIN_BALLOONUSERCLICK) {
        nv_win_emit_uid_event(host, ev_uid, NV_NOTIFICATIONS_WIN_EVENT_CLICKED);
      } else if (ev == NIN_BALLOONTIMEOUT) {
        nv_win_emit_uid_event(host, ev_uid, NV_NOTIFICATIONS_WIN_EVENT_DISMISSED);
      }
    }
    return 0;
  }
  if (msg == WM_CLOSE) {
    DestroyWindow(hwnd);
    return 0;
  }
  if (msg == WM_DESTROY) {
    PostQuitMessage(0);
    return 0;
  }
  return DefWindowProcW(hwnd, msg, wparam, lparam);
}

static int nv_win_register_class(HINSTANCE hinst) {
  AcquireSRWLockExclusive(&g_nv_win_class_lock);
  if (g_nv_win_class_refs == 0) {
    WNDCLASSEXW wc;
    memset(&wc, 0, sizeof(wc));
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = nv_win_notify_wndproc;
    wc.hInstance = hinst;
    wc.lpszClassName = kNvNotifyWndClass;
    if (RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
      ReleaseSRWLockExclusive(&g_nv_win_class_lock);
      return 0;
    }
  }
  g_nv_win_class_refs += 1;
  ReleaseSRWLockExclusive(&g_nv_win_class_lock);
  return 1;
}

static void nv_win_unregister_class(HINSTANCE hinst) {
  AcquireSRWLockExclusive(&g_nv_win_class_lock);
  if (g_nv_win_class_refs > 0) {
    g_nv_win_class_refs -= 1;
    if (g_nv_win_class_refs == 0) {
      (void)UnregisterClassW(kNvNotifyWndClass, hinst);
    }
  }
  ReleaseSRWLockExclusive(&g_nv_win_class_lock);
}

static void nv_win_delete_icon_uid(HWND hwnd, uint16_t uid) {
  if (hwnd == NULL || uid == 0u) return;
  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(nid);
  nid.hWnd = hwnd;
  nid.uID = (UINT)uid;
  (void)Shell_NotifyIconW(NIM_DELETE, &nid);
}

static DWORD WINAPI nv_win_msg_thread(LPVOID param) {
  NvNotificationsWinHost* host = (NvNotificationsWinHost*)param;
  HINSTANCE hinst = nv_win_module_instance();

  if (!nv_win_register_class(hinst)) {
    EnterCriticalSection(&host->cs);
    host->started_ok = 0;
    LeaveCriticalSection(&host->cs);
    SetEvent(host->ready_event);
    return 0u;
  }

  HWND hwnd = CreateWindowExW(
      0u, kNvNotifyWndClass, L"NativeView Notifications", 0u,
      0, 0, 0, 0, HWND_MESSAGE, NULL, hinst, host);

  /* Synchronize `hwnd` publication and `stopping` under `host->cs` to eliminate startup/shutdown races. */
  EnterCriticalSection(&host->cs);
  if (hwnd == NULL || host->stopping != 0) {
    host->started_ok = 0;
    LeaveCriticalSection(&host->cs);
    if (hwnd != NULL) {
      DestroyWindow(hwnd);
    }
    SetEvent(host->ready_event);
    nv_win_unregister_class(hinst);
    return 0u;
  }
  host->hwnd = hwnd;
  host->started_ok = 1;
  LeaveCriticalSection(&host->cs);
  SetEvent(host->ready_event);

  MSG msg;
  while (GetMessageW(&msg, NULL, 0u, 0u) > 0) {
    TranslateMessage(&msg);
    DispatchMessageW(&msg);
  }

  if (IsWindow(hwnd)) {
    DestroyWindow(hwnd);
  }
  EnterCriticalSection(&host->cs);
  host->hwnd = NULL;
  LeaveCriticalSection(&host->cs);
  nv_win_unregister_class(hinst);
  return 0u;
}

NvNotificationsWinHost* nv_notifications_win_create(
    nv_notifications_win_event_cb on_event,
    void* ctx) {
  NvNotificationsWinHost* host =
      (NvNotificationsWinHost*)calloc(1u, sizeof(NvNotificationsWinHost));
  if (host == NULL) return NULL;
  InitializeCriticalSection(&host->icon_cs);
  InitializeCriticalSection(&host->cs);
  host->on_event = on_event;
  host->ctx = ctx;
  host->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  if (host->ready_event == NULL) {
    DeleteCriticalSection(&host->cs);
    DeleteCriticalSection(&host->icon_cs);
    free(host);
    return NULL;
  }
  host->thread = CreateThread(NULL, 0u, nv_win_msg_thread, host, 0u, NULL);
  if (host->thread == NULL) {
    CloseHandle(host->ready_event);
    DeleteCriticalSection(&host->cs);
    DeleteCriticalSection(&host->icon_cs);
    free(host);
    return NULL;
  }
  DWORD wait_rc = WaitForSingleObject(host->ready_event, 5000u);
  EnterCriticalSection(&host->cs);
  int ok = (wait_rc == WAIT_OBJECT_0 && host->started_ok != 0);
  LeaveCriticalSection(&host->cs);
  if (!ok) {
    /* Defer `CloseHandle(host->ready_event)` until `destroy` joins `host->thread`. */
    nv_notifications_win_destroy(host);
    return NULL;
  }
  return host;
}

void nv_notifications_win_destroy(NvNotificationsWinHost* host) {
  if (host == NULL) return;

  EnterCriticalSection(&host->icon_cs);
  EnterCriticalSection(&host->cs);
  host->on_event = NULL;
  host->ctx = NULL;
  host->stopping = 1;
  HWND hwnd = host->hwnd;
  uint16_t old_uid = host->active_uid;
  host->active_uid = 0u;
  for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
    host->slots[i].active = 0u;
  }
  LeaveCriticalSection(&host->cs);

  /* Perform `Shell_NotifyIconW` outside `host->cs`. */
  if (old_uid != 0u && hwnd != NULL) {
    nv_win_delete_icon_uid(hwnd, old_uid);
  }
  LeaveCriticalSection(&host->icon_cs);

  if (hwnd != NULL) {
    PostMessageW(hwnd, WM_CLOSE, 0u, 0);
  }
  if (host->thread != NULL) {
    WaitForSingleObject(host->thread, INFINITE);
    CloseHandle(host->thread);
    host->thread = NULL;
  }
  if (host->ready_event != NULL) {
    CloseHandle(host->ready_event);
    host->ready_event = NULL;
  }
  DeleteCriticalSection(&host->cs);
  DeleteCriticalSection(&host->icon_cs);
  free(host);
}

int32_t nv_notifications_win_check_permission(
    NvNotificationsWinHost* host,
    uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  QUERY_USER_NOTIFICATION_STATE state = QUNS_ACCEPTS_NOTIFICATIONS;
  if (SUCCEEDED(SHQueryUserNotificationState(&state))) {
    if (state == QUNS_QUIET_TIME || state == QUNS_BUSY ||
        state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE) {
      *out_perm = NV_NOTIFICATIONS_WIN_PERM_PROVISIONAL;
      return NV_NOTIFICATIONS_WIN_OK;
    }
  }
  *out_perm = NV_NOTIFICATIONS_WIN_PERM_GRANTED;
  return NV_NOTIFICATIONS_WIN_OK;
}

int32_t nv_notifications_win_show(
    NvNotificationsWinHost* host,
    const NvNotificationsWinShowRequest* req) {
  if (host == NULL || req == NULL ||
      !nv_notif_validate_show_fields(
          req->id, req->id_len, req->title, req->title_len, req->body, req->body_len,
          req->subtitle, req->subtitle_len, req->tag, req->tag_len, NULL, NULL, req->action_count)) {
    return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  }
  uint8_t title_buf[NV_MAX_NOTIFICATION_TITLE_BYTES];
  uint8_t body_buf[NV_MAX_NOTIFICATION_BODY_BYTES];
  uint8_t sub_buf[NV_MAX_NOTIFICATION_SUBTITLE_BYTES];
  size_t title_len = 0u, body_len = 0u, sub_len = 0u;
  if (!nv_notif_sanitize_single_line(req->title, req->title_len, title_buf, sizeof(title_buf), &title_len) ||
      !nv_notif_sanitize_body(req->body, req->body_len, body_buf, sizeof(body_buf), &body_len) ||
      !nv_notif_sanitize_single_line(req->subtitle, req->subtitle_len, sub_buf, sizeof(sub_buf), &sub_len)) {
    return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  }
  if (!nv_notif_has_visible_content(sub_buf, sub_len)) sub_len = 0u;

  EnterCriticalSection(&host->cs);
  HWND hwnd = (!host->stopping) ? host->hwnd : NULL;
  LeaveCriticalSection(&host->cs);
  if (hwnd == NULL) return NV_NOTIFICATIONS_WIN_UNSUPPORTED;

  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(nid);
  nid.hWnd = hwnd;
  nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
  nid.uCallbackMessage = NV_WIN_NOTIFY_MSG;
  nid.hIcon = LoadIconW(NULL, MAKEINTRESOURCEW(32512));
  memcpy(nid.szTip, L"NativeView", sizeof(L"NativeView"));

  nv_win_copy_utf8_to_wide_trunc(
      title_buf, title_len, nid.szInfoTitle,
      sizeof(nid.szInfoTitle) / sizeof(nid.szInfoTitle[0]));

  if (sub_len > 0u) {
    size_t combined_len = sub_len + (body_len > 0u ? 1u + body_len : 0u);
    uint8_t* combined = (uint8_t*)malloc(combined_len);
    if (combined == NULL) return NV_NOTIFICATIONS_WIN_INTERNAL_ERROR;
    memcpy(combined, sub_buf, sub_len);
    if (body_len > 0u) {
      combined[sub_len] = '\n';
      memcpy(combined + sub_len + 1u, body_buf, body_len);
    }
    nv_win_copy_utf8_to_wide_trunc(
        combined, combined_len, nid.szInfo,
        sizeof(nid.szInfo) / sizeof(nid.szInfo[0]));
    free(combined);
  } else {
    nv_win_copy_utf8_to_wide_trunc(
        body_buf, body_len, nid.szInfo,
        sizeof(nid.szInfo) / sizeof(nid.szInfo[0]));
  }

  /* `Shell_NotifyIconW` ignores `NIF_INFO` when `szInfo` is empty; emit a single space if empty. */
  if (nid.szInfo[0] == L'\0') {
    nid.szInfo[0] = L' ';
    nid.szInfo[1] = L'\0';
  }

  DWORD info_flags = NIIF_INFO;
  if (req->urgency == NV_NOTIFICATIONS_WIN_URGENCY_LOW) {
    info_flags = NIIF_NONE;
  } else if (req->urgency == NV_NOTIFICATIONS_WIN_URGENCY_CRITICAL) {
    info_flags = NIIF_WARNING;
  }
  if (req->silent != 0u) {
    info_flags |= NIIF_NOSOUND;
  }
  nid.dwInfoFlags = info_flags;

  size_t safe_id_len = nv_win_utf8_trunc_len(
      req->id, req->id_len, (size_t)NV_MAX_NOTIFICATION_ID_BYTES);

  EnterCriticalSection(&host->icon_cs);
  EnterCriticalSection(&host->cs);
  if (host->stopping || host->hwnd == NULL) {
    LeaveCriticalSection(&host->cs);
    LeaveCriticalSection(&host->icon_cs);
    return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
  }
  hwnd = host->hwnd;
  uint16_t prev_uid = host->active_uid;
  uint16_t new_uid = nv_win_alloc_uid_locked(host);
  /* Mark superseded immediately before removing the old icon so any queued `NIN_BALLOONTIMEOUT`
   * for `prev_uid` is ignored and never misattributed to the new notification. */
  for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
    if (host->slots[i].active && host->slots[i].uid == prev_uid) {
      host->slots[i].active = 0u;
    }
  }
  size_t slot_idx = host->slot_cursor % (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS;
  host->slot_cursor += 1u;
  host->slots[slot_idx].uid = new_uid;
  host->slots[slot_idx].active = 1u;
  memcpy(host->slots[slot_idx].id, req->id, safe_id_len);
  host->slots[slot_idx].id[safe_id_len] = '\0';
  host->slots[slot_idx].id_len = safe_id_len;
  host->active_uid = new_uid;
  LeaveCriticalSection(&host->cs);

  /* Execute `Shell_NotifyIconW` calls outside `host->cs`. */
  if (prev_uid != 0u) {
    nv_win_delete_icon_uid(hwnd, prev_uid);
  }
  nid.hWnd = hwnd;
  nid.uID = (UINT)new_uid;
  BOOL ok = Shell_NotifyIconW(NIM_ADD, &nid);
  if (ok) {
    NOTIFYICONDATAW ver;
    memset(&ver, 0, sizeof(ver));
    ver.cbSize = sizeof(ver);
    ver.hWnd = hwnd;
    ver.uID = (UINT)new_uid;
    ver.uVersion = NOTIFYICON_VERSION_4;
    (void)Shell_NotifyIconW(NIM_SETVERSION, &ver);
  } else {
    EnterCriticalSection(&host->cs);
    if (host->active_uid == new_uid) {
      host->active_uid = 0u;
    }
    host->slots[slot_idx].active = 0u;
    LeaveCriticalSection(&host->cs);
  }
  LeaveCriticalSection(&host->icon_cs);
  return ok ? NV_NOTIFICATIONS_WIN_OK : NV_NOTIFICATIONS_WIN_IO_ERROR;
}

static int32_t nv_win_clear_balloon(NvNotificationsWinHost* host, const uint8_t* id, size_t id_len) {
  EnterCriticalSection(&host->icon_cs);
  EnterCriticalSection(&host->cs);
  HWND hwnd = host->hwnd;
  uint16_t delete_uid = 0u;
  if (hwnd != NULL && host->active_uid != 0u) {
    int should_clear = (id == NULL || id_len == 0u);
    if (!should_clear) {
      for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
        if (host->slots[i].active && host->slots[i].uid == host->active_uid &&
            host->slots[i].id_len == id_len && memcmp(host->slots[i].id, id, id_len) == 0) {
          should_clear = 1;
          break;
        }
      }
    }
    if (should_clear) {
      delete_uid = host->active_uid;
      host->active_uid = 0u;
      for (size_t i = 0u; i < (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS; ++i) {
        if (host->slots[i].active && host->slots[i].uid == delete_uid) {
          host->slots[i].active = 0u;
        }
      }
    }
  }
  LeaveCriticalSection(&host->cs);

  if (delete_uid != 0u && hwnd != NULL) {
    nv_win_delete_icon_uid(hwnd, delete_uid);
  }
  LeaveCriticalSection(&host->icon_cs);
  return NV_NOTIFICATIONS_WIN_OK;
}

int32_t nv_notifications_win_cancel(
    NvNotificationsWinHost* host,
    const uint8_t* id,
    size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) {
    return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  }
  return nv_win_clear_balloon(host, id, id_len);
}

int32_t nv_notifications_win_cancel_all(NvNotificationsWinHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  return nv_win_clear_balloon(host, NULL, 0u);
}

#else

struct NvNotificationsWinHost {
  int unused;
};

NvNotificationsWinHost* nv_notifications_win_create(
    nv_notifications_win_event_cb on_event,
    void* ctx) {
  (void)on_event;
  (void)ctx;
  return (NvNotificationsWinHost*)calloc(1u, sizeof(NvNotificationsWinHost));
}

void nv_notifications_win_destroy(NvNotificationsWinHost* host) {
  free(host);
}

int32_t nv_notifications_win_check_permission(
    NvNotificationsWinHost* host,
    uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_WIN_PERM_NOT_DETERMINED;
  return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
}

int32_t nv_notifications_win_show(
    NvNotificationsWinHost* host,
    const NvNotificationsWinShowRequest* req) {
  if (host == NULL || req == NULL ||
      !nv_notif_validate_show_fields(
          req->id, req->id_len, req->title, req->title_len, req->body, req->body_len,
          req->subtitle, req->subtitle_len, req->tag, req->tag_len, NULL, NULL, req->action_count)) {
    return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  }
  return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
}

int32_t nv_notifications_win_cancel(
    NvNotificationsWinHost* host,
    const uint8_t* id,
    size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) {
    return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  }
  return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
}

int32_t nv_notifications_win_cancel_all(NvNotificationsWinHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
}

#endif
