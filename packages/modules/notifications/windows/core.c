#include "core.h"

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
#define NV_WIN_ICON_UID 0x4E564E54u
#define NV_WIN_MAX_ID_BUF 129u

static const wchar_t kNvNotifyWndClass[] = L"NvNotificationsMsgWindowClass";

struct NvNotificationsWinHost {
  CRITICAL_SECTION cs;
  nv_notifications_win_event_cb on_event;
  void* ctx;
  HANDLE thread;
  HANDLE ready_event;
  PVOID volatile hwnd;
  volatile LONG stopping;
  int icon_added;
  int started_ok;
  char active_id[NV_WIN_MAX_ID_BUF];
  size_t active_id_len;
};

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
    /* Avoid splitting a UTF-16 surrogate pair at the truncation boundary. */
    if (copy_len > 0u && tmp[copy_len - 1u] >= 0xD800u && tmp[copy_len - 1u] <= 0xDBFFu) {
      copy_len -= 1u;
    }
    memcpy(dst, tmp, copy_len * sizeof(wchar_t));
    dst[copy_len] = L'\0';
  }
  free(tmp);
}

static void nv_win_emit_active_event(NvNotificationsWinHost* host, uint8_t kind) {
  char id_copy[NV_WIN_MAX_ID_BUF];
  size_t id_len = 0u;
  nv_notifications_win_event_cb cb = NULL;
  void* ctx = NULL;

  EnterCriticalSection(&host->cs);
  cb = host->on_event;
  ctx = host->ctx;
  id_len = host->active_id_len;
  if (id_len > 0u && id_len < sizeof(id_copy)) {
    memcpy(id_copy, host->active_id, id_len);
    id_copy[id_len] = '\0';
  }
  host->active_id_len = 0u;
  host->active_id[0] = '\0';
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
      if (ev == NIN_BALLOONUSERCLICK) {
        nv_win_emit_active_event(host, NV_NOTIFICATIONS_WIN_EVENT_CLICKED);
      } else if (ev == NIN_BALLOONTIMEOUT) {
        nv_win_emit_active_event(host, NV_NOTIFICATIONS_WIN_EVENT_DISMISSED);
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

static DWORD WINAPI nv_win_msg_thread(LPVOID param) {
  NvNotificationsWinHost* host = (NvNotificationsWinHost*)param;
  HINSTANCE hinst = GetModuleHandleW(NULL);

  WNDCLASSEXW wc;
  memset(&wc, 0, sizeof(wc));
  wc.cbSize = sizeof(wc);
  wc.lpfnWndProc = nv_win_notify_wndproc;
  wc.hInstance = hinst;
  wc.lpszClassName = kNvNotifyWndClass;
  if (RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
    host->started_ok = 0;
    SetEvent(host->ready_event);
    return 0u;
  }

  HWND hwnd = CreateWindowExW(
      0u, kNvNotifyWndClass, L"NativeView Notifications", 0u,
      0, 0, 0, 0, HWND_MESSAGE, NULL, hinst, host);
  InterlockedExchangePointer(&host->hwnd, (PVOID)hwnd);
  if (hwnd == NULL || InterlockedCompareExchange(&host->stopping, 0, 0) != 0) {
    if (hwnd != NULL) {
      DestroyWindow(hwnd);
      InterlockedExchangePointer(&host->hwnd, NULL);
    }
    host->started_ok = 0;
    SetEvent(host->ready_event);
    return 0u;
  }

  host->started_ok = 1;
  SetEvent(host->ready_event);

  MSG msg;
  while (InterlockedCompareExchange(&host->stopping, 0, 0) == 0 &&
         GetMessageW(&msg, NULL, 0u, 0u) > 0) {
    TranslateMessage(&msg);
    DispatchMessageW(&msg);
  }

  if (IsWindow(hwnd)) {
    DestroyWindow(hwnd);
  }
  InterlockedExchangePointer(&host->hwnd, NULL);
  return 0u;
}

static int nv_win_ensure_icon_locked(NvNotificationsWinHost* host, HWND hwnd) {
  if (host->icon_added) return 1;
  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(nid);
  nid.hWnd = hwnd;
  nid.uID = NV_WIN_ICON_UID;
  nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
  nid.uCallbackMessage = NV_WIN_NOTIFY_MSG;
  nid.hIcon = LoadIconW(NULL, MAKEINTRESOURCEW(32512));
  memcpy(nid.szTip, L"NativeView", sizeof(L"NativeView"));
  if (!Shell_NotifyIconW(NIM_ADD, &nid)) {
    return 0;
  }
  nid.uVersion = NOTIFYICON_VERSION_4;
  (void)Shell_NotifyIconW(NIM_SETVERSION, &nid);
  host->icon_added = 1;
  return 1;
}

NvNotificationsWinHost* nv_notifications_win_create(
    nv_notifications_win_event_cb on_event,
    void* ctx) {
  NvNotificationsWinHost* host =
      (NvNotificationsWinHost*)calloc(1u, sizeof(NvNotificationsWinHost));
  if (host == NULL) return NULL;
  InitializeCriticalSection(&host->cs);
  host->on_event = on_event;
  host->ctx = ctx;
  host->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  if (host->ready_event == NULL) {
    DeleteCriticalSection(&host->cs);
    free(host);
    return NULL;
  }
  host->thread = CreateThread(NULL, 0u, nv_win_msg_thread, host, 0u, NULL);
  if (host->thread == NULL) {
    CloseHandle(host->ready_event);
    DeleteCriticalSection(&host->cs);
    free(host);
    return NULL;
  }
  DWORD wait_rc = WaitForSingleObject(host->ready_event, 5000u);
  CloseHandle(host->ready_event);
  host->ready_event = NULL;
  if (wait_rc != WAIT_OBJECT_0 || !host->started_ok) {
    nv_notifications_win_destroy(host);
    return NULL;
  }
  return host;
}

void nv_notifications_win_destroy(NvNotificationsWinHost* host) {
  if (host == NULL) return;
  EnterCriticalSection(&host->cs);
  host->on_event = NULL;
  host->ctx = NULL;
  HWND hwnd = (HWND)InterlockedCompareExchangePointer(&host->hwnd, NULL, NULL);
  if (host->icon_added && hwnd != NULL) {
    NOTIFYICONDATAW nid;
    memset(&nid, 0, sizeof(nid));
    nid.cbSize = sizeof(nid);
    nid.hWnd = hwnd;
    nid.uID = NV_WIN_ICON_UID;
    (void)Shell_NotifyIconW(NIM_DELETE, &nid);
    host->icon_added = 0;
  }
  LeaveCriticalSection(&host->cs);

  InterlockedExchange(&host->stopping, 1);
  if (hwnd != NULL) {
    PostMessageW(hwnd, WM_CLOSE, 0u, 0);
  }
  if (host->thread != NULL) {
    WaitForSingleObject(host->thread, INFINITE);
    CloseHandle(host->thread);
    host->thread = NULL;
  }
  DeleteCriticalSection(&host->cs);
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
  if (host == NULL || req == NULL || req->id == NULL || req->id_len == 0u ||
      req->title == NULL || req->title_len == 0u) {
    return NV_NOTIFICATIONS_WIN_INVALID_ARG;
  }
  HWND hwnd = (HWND)InterlockedCompareExchangePointer(&host->hwnd, NULL, NULL);
  if (hwnd == NULL) return NV_NOTIFICATIONS_WIN_UNSUPPORTED;

  NOTIFYICONDATAW nid;
  memset(&nid, 0, sizeof(nid));
  nid.cbSize = sizeof(nid);
  nid.hWnd = hwnd;
  nid.uID = NV_WIN_ICON_UID;
  nid.uFlags = NIF_INFO;

  nv_win_copy_utf8_to_wide_trunc(
      req->title, req->title_len, nid.szInfoTitle,
      sizeof(nid.szInfoTitle) / sizeof(nid.szInfoTitle[0]));

  if (req->subtitle != NULL && req->subtitle_len > 0u) {
    size_t combined_len = req->subtitle_len + (req->body_len > 0u ? 1u + req->body_len : 0u);
    uint8_t* combined = (uint8_t*)malloc(combined_len);
    if (combined != NULL) {
      memcpy(combined, req->subtitle, req->subtitle_len);
      if (req->body_len > 0u && req->body != NULL) {
        combined[req->subtitle_len] = '\n';
        memcpy(combined + req->subtitle_len + 1u, req->body, req->body_len);
      }
      nv_win_copy_utf8_to_wide_trunc(
          combined, combined_len, nid.szInfo,
          sizeof(nid.szInfo) / sizeof(nid.szInfo[0]));
      free(combined);
    }
  } else {
    nv_win_copy_utf8_to_wide_trunc(
        req->body, req->body_len, nid.szInfo,
        sizeof(nid.szInfo) / sizeof(nid.szInfo[0]));
  }

  /* `Shell_NotifyIconW` ignores `NIF_INFO` when `szInfo` is empty; emit a single space if body is empty. */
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

  EnterCriticalSection(&host->cs);
  if (!nv_win_ensure_icon_locked(host, hwnd)) {
    LeaveCriticalSection(&host->cs);
    return NV_NOTIFICATIONS_WIN_IO_ERROR;
  }
  BOOL ok = Shell_NotifyIconW(NIM_MODIFY, &nid);
  if (ok) {
    size_t copy_len = req->id_len < (NV_WIN_MAX_ID_BUF - 1u) ? req->id_len : (NV_WIN_MAX_ID_BUF - 1u);
    memcpy(host->active_id, req->id, copy_len);
    host->active_id[copy_len] = '\0';
    host->active_id_len = copy_len;
  }
  LeaveCriticalSection(&host->cs);
  return ok ? NV_NOTIFICATIONS_WIN_OK : NV_NOTIFICATIONS_WIN_IO_ERROR;
}

static int32_t nv_win_clear_balloon(NvNotificationsWinHost* host, const uint8_t* id, size_t id_len) {
  HWND hwnd = (HWND)InterlockedCompareExchangePointer(&host->hwnd, NULL, NULL);
  if (hwnd == NULL) return NV_NOTIFICATIONS_WIN_OK;

  EnterCriticalSection(&host->cs);
  int should_clear = 1;
  if (id != NULL && id_len > 0u) {
    should_clear = (host->active_id_len == id_len && memcmp(host->active_id, id, id_len) == 0);
  }
  if (should_clear) {
    host->active_id_len = 0u;
    host->active_id[0] = '\0';
    if (host->icon_added) {
      NOTIFYICONDATAW nid;
      memset(&nid, 0, sizeof(nid));
      nid.cbSize = sizeof(nid);
      nid.hWnd = hwnd;
      nid.uID = NV_WIN_ICON_UID;
      nid.uFlags = NIF_INFO;
      nid.szInfo[0] = L'\0';
      nid.szInfoTitle[0] = L'\0';
      (void)Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
  }
  LeaveCriticalSection(&host->cs);
  return NV_NOTIFICATIONS_WIN_OK;
}

int32_t nv_notifications_win_cancel(
    NvNotificationsWinHost* host,
    const uint8_t* id,
    size_t id_len) {
  if (host == NULL || id == NULL || id_len == 0u) return NV_NOTIFICATIONS_WIN_INVALID_ARG;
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
  (void)host;
  (void)req;
  return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
}

int32_t nv_notifications_win_cancel(
    NvNotificationsWinHost* host,
    const uint8_t* id,
    size_t id_len) {
  (void)host;
  (void)id;
  (void)id_len;
  return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
}

int32_t nv_notifications_win_cancel_all(NvNotificationsWinHost* host) {
  (void)host;
  return NV_NOTIFICATIONS_WIN_UNSUPPORTED;
}

#endif
