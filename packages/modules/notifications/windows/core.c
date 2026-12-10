/* Windows notifications host: validates requests, owns the message/MTA thread, and dispatches to
 * the WinRT toast engine once configured or to the `Shell_NotifyIconW` balloon fallback. */
#include "core.h"
#include "toast_xml.h"

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)

#include "balloon.h"
#include "toast_winrt.h"

#include <shellapi.h>

#define NV_WIN_COM_MSG (WM_APP + 0x4Fu)
#define NV_WIN_COM_ATTACH 1u
#define NV_WIN_COM_DETACH 2u

static const wchar_t kWndClass[] = L"NvNotificationsMsgWindowClass";
static SRWLOCK g_class_lock = SRWLOCK_INIT;
static LONG g_class_refs = 0;

struct NvNotificationsWinHost {
  NvBalloon balloon;
  /* Shared for every operation, exclusive while switching modes or destroying. */
  SRWLOCK mode_lock;
  NvToastEngine* engine;
  nv_notifications_win_event_cb on_event;
  NvNotifCPushMessageCb on_push;
  void* ctx;
  HANDLE thread;
  HANDLE ready_event;
  int started_ok;
};

typedef struct NvComRequest {
  NvToastEngine* engine;
  HRESULT hr;
} NvComRequest;

/* Runs an activator attach/detach on the MTA message thread. */
static HRESULT com_request(NvNotificationsWinHost* host, WPARAM op, NvToastEngine* engine) {
  NvComRequest req;
  req.engine = engine;
  req.hr = E_FAIL;
  HWND hwnd = host->balloon.hwnd;
  if (hwnd == NULL || SendMessageW(hwnd, NV_WIN_COM_MSG, op, (LPARAM)&req) != 1) return E_FAIL;
  return req.hr;
}

static LRESULT CALLBACK wndproc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  if (msg == WM_NCCREATE) {
    const CREATESTRUCTW* cs = (const CREATESTRUCTW*)lparam;
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)cs->lpCreateParams);
    return DefWindowProcW(hwnd, msg, wparam, lparam);
  }
  NvNotificationsWinHost* host = (NvNotificationsWinHost*)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
  if (msg == NV_BALLOON_NOTIFY_MSG && host != NULL) {
    nv_balloon_on_notify(&host->balloon, lparam);
    return 0;
  }
  /* COM class objects are registered/revoked here so they live in this thread's MTA. The
   * `HRESULT` travels in the request; the `LRESULT` (1) only acknowledges delivery. */
  if (msg == NV_WIN_COM_MSG) {
    NvComRequest* req = (NvComRequest*)lparam;
    if (wparam == NV_WIN_COM_ATTACH) {
      req->hr = nv_toast_engine_attach_activator(req->engine);
    } else {
      nv_toast_engine_detach_activator(req->engine);
      req->hr = S_OK;
    }
    return 1;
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

static HINSTANCE module_instance(void) {
  HMODULE hmod = NULL;
  if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                             GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                         (LPCWSTR)(void*)&g_class_refs, &hmod) &&
      hmod != NULL) {
    return (HINSTANCE)hmod;
  }
  return GetModuleHandleW(NULL);
}

static int register_class(HINSTANCE hinst) {
  AcquireSRWLockExclusive(&g_class_lock);
  int ok = 1;
  if (g_class_refs == 0) {
    WNDCLASSEXW wc;
    memset(&wc, 0, sizeof(wc));
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = wndproc;
    wc.hInstance = hinst;
    wc.lpszClassName = kWndClass;
    ok = RegisterClassExW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS;
  }
  if (ok) g_class_refs += 1;
  ReleaseSRWLockExclusive(&g_class_lock);
  return ok;
}

static void unregister_class(HINSTANCE hinst) {
  AcquireSRWLockExclusive(&g_class_lock);
  if (g_class_refs > 0 && --g_class_refs == 0) (void)UnregisterClassW(kWndClass, hinst);
  ReleaseSRWLockExclusive(&g_class_lock);
}

static DWORD WINAPI msg_thread(LPVOID param) {
  NvNotificationsWinHost* host = (NvNotificationsWinHost*)param;
  HINSTANCE hinst = module_instance();
  /* Keeps a process MTA alive for WinRT calls from uninitialized threads and hosts the COM
   * activator class object. */
  const NvWinRtApi* api = nv_winrt_api();
  const int ro = api != NULL && api->RoInitialize != NULL && api->RoUninitialize != NULL;
  HRESULT com = ro ? api->RoInitialize(1 /* RO_INIT_MULTITHREADED */)
                   : CoInitializeEx(NULL, COINIT_MULTITHREADED);
  const int registered = register_class(hinst);
  HWND hwnd = registered
                  ? CreateWindowExW(0u, kWndClass, L"NativeView Notifications", 0u, 0, 0, 0, 0,
                                    HWND_MESSAGE, NULL, hinst, host)
                  : NULL;
  EnterCriticalSection(&host->balloon.cs);
  int ok = hwnd != NULL && !host->balloon.stopping;
  host->balloon.hwnd = ok ? hwnd : NULL;
  host->started_ok = ok;
  LeaveCriticalSection(&host->balloon.cs);
  SetEvent(host->ready_event);
  if (ok) {
    MSG msg;
    while (GetMessageW(&msg, NULL, 0u, 0u) > 0) {
      TranslateMessage(&msg);
      DispatchMessageW(&msg);
    }
  }
  if (hwnd != NULL && IsWindow(hwnd)) DestroyWindow(hwnd);
  EnterCriticalSection(&host->balloon.cs);
  host->balloon.hwnd = NULL;
  LeaveCriticalSection(&host->balloon.cs);
  if (registered) unregister_class(hinst);
  if (SUCCEEDED(com)) {
    if (ro) {
      api->RoUninitialize();
    } else {
      CoUninitialize();
    }
  }
  return 0u;
}

NvNotificationsWinHost* nv_notifications_win_create(nv_notifications_win_event_cb on_event,
                                                    NvNotifCPushMessageCb on_push, void* ctx) {
  NvNotificationsWinHost* host = (NvNotificationsWinHost*)calloc(1u, sizeof(*host));
  if (host == NULL) return NULL;
  nv_balloon_init(&host->balloon, on_event, ctx);
  InitializeSRWLock(&host->mode_lock);
  host->on_event = on_event;
  host->on_push = on_push;
  host->ctx = ctx;
  host->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  host->thread = host->ready_event != NULL ? CreateThread(NULL, 0u, msg_thread, host, 0u, NULL)
                                           : NULL;
  if (host->thread == NULL ||
      WaitForSingleObject(host->ready_event, 5000u) != WAIT_OBJECT_0 || !host->started_ok) {
    nv_notifications_win_destroy(host);
    return NULL;
  }
  return host;
}

/* Retires the active engine without holding `mode_lock` across callbacks, WNS waits, or
 * `SendMessageW`: (1) stop event delivery and abort WNS waits (an in-flight callback may still
 * call back into this host under the shared lock), (2) unpublish the engine once every operation
 * holding the lock has finished, (3) revoke the activator on the MTA thread, (4) drop the host's
 * reference (a WNS worker may still hold one). */
static void retire_engine(NvNotificationsWinHost* host) {
  AcquireSRWLockShared(&host->mode_lock);
  if (host->engine != NULL) nv_toast_engine_shutdown(host->engine);
  ReleaseSRWLockShared(&host->mode_lock);
  AcquireSRWLockExclusive(&host->mode_lock);
  NvToastEngine* engine = host->engine;
  host->engine = NULL;
  ReleaseSRWLockExclusive(&host->mode_lock);
  if (engine == NULL) return;
  (void)com_request(host, NV_WIN_COM_DETACH, engine);
  nv_toast_engine_release(engine);
}

/* Returns the active engine with a reference held (NULL in balloon mode). */
static NvToastEngine* acquire_engine(NvNotificationsWinHost* host) {
  AcquireSRWLockShared(&host->mode_lock);
  NvToastEngine* engine = host->engine;
  if (engine != NULL) nv_toast_engine_retain(engine);
  ReleaseSRWLockShared(&host->mode_lock);
  return engine;
}

void nv_notifications_win_destroy(NvNotificationsWinHost* host) {
  if (host == NULL) return;
  if (host->started_ok) retire_engine(host);
  EnterCriticalSection(&host->balloon.cs);
  HWND hwnd = host->balloon.hwnd;
  LeaveCriticalSection(&host->balloon.cs);
  nv_balloon_shutdown(&host->balloon);
  if (hwnd != NULL) PostMessageW(hwnd, WM_CLOSE, 0u, 0);
  if (host->thread != NULL) {
    WaitForSingleObject(host->thread, INFINITE);
    CloseHandle(host->thread);
  }
  if (host->ready_event != NULL) CloseHandle(host->ready_event);
  nv_balloon_deinit(&host->balloon);
  free(host);
}

int32_t nv_notifications_win_configure_toasts(NvNotificationsWinHost* host,
                                              const NvNotificationsWinToastConfig* config) {
  if (host == NULL || config == NULL) return NV_MOD_INVALID_ARG;
  /* Invalid configurations never disturb a working engine or touch the registry. */
  int32_t status = nv_toast_config_validate(config, nv_win_is_packaged());
  if (status != NV_MOD_OK) return status;
  /* Revoke the previous activator first: a CLSID registers once per process. On failure the
   * host stays in balloon mode. */
  retire_engine(host);
  NvToastEngine* engine = NULL;
  status = nv_toast_engine_create(config, host->on_event, host->on_push, host->ctx, &engine);
  if (status != NV_MOD_OK) return status;
  if (FAILED(com_request(host, NV_WIN_COM_ATTACH, engine))) {
    status = NV_MOD_IO_ERROR;
  } else {
    AcquireSRWLockExclusive(&host->mode_lock);
    const int published = host->engine == NULL;
    if (published) host->engine = engine;
    ReleaseSRWLockExclusive(&host->mode_lock);
    if (published) {
      /* A balloon from fallback mode would otherwise linger beside toasts. */
      (void)nv_balloon_clear(&host->balloon, NULL, 0u);
      return NV_MOD_OK;
    }
    /* A concurrent configure won the race: keep its engine. */
    (void)com_request(host, NV_WIN_COM_DETACH, engine);
    status = NV_MOD_INTERNAL_ERROR;
  }
  nv_toast_engine_rollback_registration(engine);
  nv_toast_engine_shutdown(engine);
  nv_toast_engine_release(engine);
  return status;
}

int32_t nv_notifications_win_unregister_toasts(NvNotificationsWinHost* host,
                                               const NvNotificationsWinToastConfig* config) {
  if (host == NULL) return NV_MOD_INVALID_ARG;
  int32_t status = NV_MOD_OK;
  if (config != NULL) {
    /* Works without a running engine (uninstallers, `--unregister`); packaged apps own no keys. */
    status = nv_toast_config_validate(config, 0);
    if (status == NV_MOD_OK) status = nv_toast_registry_unregister_config(config);
  } else {
    NvToastEngine* engine = acquire_engine(host);
    if (engine != NULL) {
      status = nv_toast_engine_unregister(engine);
      nv_toast_engine_release(engine);
    }
  }
  if (status == NV_MOD_OK) retire_engine(host);
  return status;
}

/* Runs `toast_expr` with the engine (shared lock held) or `balloon_expr` in fallback mode. */
#define NV_DISPATCH(host, toast_expr, balloon_expr)        \
  int32_t status;                                          \
  AcquireSRWLockShared(&(host)->mode_lock);                \
  NvToastEngine* engine = (host)->engine;                  \
  status = engine != NULL ? (toast_expr) : (balloon_expr); \
  ReleaseSRWLockShared(&(host)->mode_lock);                \
  return status

static int32_t balloon_caps(NvHybridNotificationsCapabilities* out) {
  memset(out, 0, sizeof(*out));
  out->push_transport = NV_HYBRID_PUSH_TRANSPORT_KIND_NONE;
  return NV_MOD_OK;
}

static int32_t toast_caps(NvToastEngine* engine, NvHybridNotificationsCapabilities* out) {
  nv_toast_engine_capabilities(engine, out);
  return NV_MOD_OK;
}

int32_t nv_notifications_win_capabilities(NvNotificationsWinHost* host,
                                          NvHybridNotificationsCapabilities* out_caps) {
  if (host == NULL || out_caps == NULL) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, toast_caps(engine, out_caps), balloon_caps(out_caps));
}

static int32_t balloon_permission(uint8_t* out_perm) {
  QUERY_USER_NOTIFICATION_STATE state = QUNS_ACCEPTS_NOTIFICATIONS;
  *out_perm = NV_HYBRID_NOTIFICATION_PERMISSION_GRANTED;
  if (SUCCEEDED(SHQueryUserNotificationState(&state)) &&
      (state == QUNS_QUIET_TIME || state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN ||
       state == QUNS_PRESENTATION_MODE)) {
    *out_perm = NV_HYBRID_NOTIFICATION_PERMISSION_PROVISIONAL;
  }
  return NV_MOD_OK;
}

int32_t nv_notifications_win_check_permission(NvNotificationsWinHost* host, uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, nv_toast_engine_permission(engine, out_perm), balloon_permission(out_perm));
}

int32_t nv_notifications_win_show(NvNotificationsWinHost* host,
                                  const NvNotificationsWinShowRequest* req) {
  if (host == NULL || !nv_toast_request_validate(req)) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, nv_toast_engine_show(engine, req), nv_balloon_show(&host->balloon, req));
}

int32_t nv_notifications_win_cancel(NvNotificationsWinHost* host, const uint8_t* id,
                                    size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, nv_toast_engine_cancel(engine, id, id_len),
              nv_balloon_clear(&host->balloon, id, id_len));
}

int32_t nv_notifications_win_cancel_all(NvNotificationsWinHost* host) {
  if (host == NULL) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, nv_toast_engine_cancel_all(engine), nv_balloon_clear(&host->balloon, NULL, 0u));
}

int32_t nv_notifications_win_list_pending(NvNotificationsWinHost* host,
                                          nv_notifications_win_pending_cb cb, void* ctx) {
  if (host == NULL || cb == NULL) return NV_MOD_INVALID_ARG;
  /* Balloons are never scheduled. */
  NV_DISPATCH(host, nv_toast_engine_list_pending(engine, cb, ctx), NV_MOD_OK);
}

int32_t nv_notifications_win_list_delivered(NvNotificationsWinHost* host,
                                            nv_notifications_win_id_cb cb, void* ctx) {
  if (host == NULL || cb == NULL) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, nv_toast_engine_list_delivered(engine, cb, ctx),
              nv_balloon_list_active(&host->balloon, cb, ctx));
}

int32_t nv_notifications_win_set_badge(NvNotificationsWinHost* host, uint8_t has_count,
                                       uint32_t count) {
  if (host == NULL) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, nv_toast_engine_set_badge(engine, has_count, count), NV_MOD_UNSUPPORTED);
}

int32_t nv_notifications_win_register_push(NvNotificationsWinHost* host, uint64_t request_id,
                                           nv_notifications_win_id_cb cb, void* ctx) {
  if (host == NULL || cb == NULL || request_id == 0u) return NV_MOD_INVALID_ARG;
  /* Up to 30 s: hold an engine reference, never `mode_lock`, so configure/destroy proceed (and
   * abort the wait through the engine's stop event). */
  NvToastEngine* engine = acquire_engine(host);
  if (engine == NULL) return NV_MOD_UNSUPPORTED;
  const int32_t status = nv_toast_engine_register_push(engine, request_id, cb, ctx);
  nv_toast_engine_release(engine);
  return status;
}

void nv_notifications_win_cancel_push(NvNotificationsWinHost* host, uint64_t request_id) {
  if (host == NULL) return;
  NvToastEngine* engine = acquire_engine(host);
  if (engine == NULL) return;
  nv_toast_engine_cancel_push(engine, request_id);
  nv_toast_engine_release(engine);
}

int32_t nv_notifications_win_unregister_push(NvNotificationsWinHost* host) {
  if (host == NULL) return NV_MOD_INVALID_ARG;
  NV_DISPATCH(host, nv_toast_engine_unregister_push(engine), NV_MOD_UNSUPPORTED);
}

#else /* Portable stubs: validation behaves identically; every OS operation is unsupported. */

struct NvNotificationsWinHost {
  int unused;
};

NvNotificationsWinHost* nv_notifications_win_create(nv_notifications_win_event_cb on_event,
                                                    NvNotifCPushMessageCb on_push, void* ctx) {
  (void)on_event;
  (void)on_push;
  (void)ctx;
  return (NvNotificationsWinHost*)calloc(1u, sizeof(NvNotificationsWinHost));
}

void nv_notifications_win_destroy(NvNotificationsWinHost* host) { free(host); }

int32_t nv_notifications_win_configure_toasts(NvNotificationsWinHost* host,
                                              const NvNotificationsWinToastConfig* config) {
  return host == NULL || config == NULL ? NV_MOD_INVALID_ARG : NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_unregister_toasts(NvNotificationsWinHost* host,
                                               const NvNotificationsWinToastConfig* config) {
  if (host == NULL) return NV_MOD_INVALID_ARG;
  return config == NULL ? NV_MOD_OK : nv_toast_config_validate(config, 0);
}

int32_t nv_notifications_win_capabilities(NvNotificationsWinHost* host,
                                          NvHybridNotificationsCapabilities* out_caps) {
  if (host == NULL || out_caps == NULL) return NV_MOD_INVALID_ARG;
  memset(out_caps, 0, sizeof(*out_caps));
  return NV_MOD_OK;
}

int32_t nv_notifications_win_check_permission(NvNotificationsWinHost* host, uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_MOD_INVALID_ARG;
  *out_perm = NV_HYBRID_NOTIFICATION_PERMISSION_NOT_DETERMINED;
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_show(NvNotificationsWinHost* host,
                                  const NvNotificationsWinShowRequest* req) {
  return host == NULL || !nv_toast_request_validate(req) ? NV_MOD_INVALID_ARG : NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_cancel(NvNotificationsWinHost* host, const uint8_t* id,
                                    size_t id_len) {
  return host == NULL || !nv_notif_validate_id(id, id_len) ? NV_MOD_INVALID_ARG
                                                            : NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_cancel_all(NvNotificationsWinHost* host) {
  return host == NULL ? NV_MOD_INVALID_ARG : NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_list_pending(NvNotificationsWinHost* host,
                                          nv_notifications_win_pending_cb cb, void* ctx) {
  (void)ctx;
  return host == NULL || cb == NULL ? NV_MOD_INVALID_ARG : NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_list_delivered(NvNotificationsWinHost* host,
                                            nv_notifications_win_id_cb cb, void* ctx) {
  (void)ctx;
  return host == NULL || cb == NULL ? NV_MOD_INVALID_ARG : NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_set_badge(NvNotificationsWinHost* host, uint8_t has_count,
                                       uint32_t count) {
  (void)has_count;
  (void)count;
  return host == NULL ? NV_MOD_INVALID_ARG : NV_MOD_UNSUPPORTED;
}

int32_t nv_notifications_win_register_push(NvNotificationsWinHost* host, uint64_t request_id,
                                           nv_notifications_win_id_cb cb, void* ctx) {
  (void)ctx;
  return host == NULL || cb == NULL || request_id == 0u ? NV_MOD_INVALID_ARG
                                                        : NV_MOD_UNSUPPORTED;
}

void nv_notifications_win_cancel_push(NvNotificationsWinHost* host, uint64_t request_id) {
  (void)host;
  (void)request_id;
}

int32_t nv_notifications_win_unregister_push(NvNotificationsWinHost* host) {
  return host == NULL ? NV_MOD_INVALID_ARG : NV_MOD_UNSUPPORTED;
}

#endif /* _WIN32 */
