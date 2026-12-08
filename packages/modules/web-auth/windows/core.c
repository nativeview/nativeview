#include "core.h"

#include <nv/web_auth/loopback_http.h>
#include <nv/web_auth/validation.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <objbase.h>
#include <shellapi.h>
#include "loopback_io.h"

#define NV_WIN_MAX_CALLBACK_THREADS 16u

typedef struct NvWebAuthWinSession {
  NvWebAuthWinHost* host;
  SOCKET listen_sock;
  WSAEVENT accept_event;
  WSAEVENT cancel_event;
  HANDLE thread;
  uint16_t port;
  nv_web_auth_win_done_cb on_done;
  void* ctx;
} NvWebAuthWinSession;

struct NvWebAuthWinHost {
  CRITICAL_SECTION cs;
  CONDITION_VARIABLE cv;
  int wsa_started;
  int destroyed;
  int free_on_cb_exit;
  size_t in_flight_callbacks;
  DWORD callback_threads[NV_WIN_MAX_CALLBACK_THREADS];
  size_t callback_thread_count;
  NvWebAuthWinSession* active;
  nv_web_auth_win_launcher_cb launcher;
  void* launcher_ctx;
};

static void close_socket_safe(SOCKET* sock) {
  if (*sock != INVALID_SOCKET) {
    closesocket(*sock);
    *sock = INVALID_SOCKET;
  }
}

static void close_wsa_event_safe(WSAEVENT* ev) {
  if (*ev != WSA_INVALID_EVENT) {
    WSACloseEvent(*ev);
    *ev = WSA_INVALID_EVENT;
  }
}

static void win_register_callback_thread_locked(NvWebAuthWinHost* host, DWORD tid) {
  host->in_flight_callbacks += 1u;
  if (host->callback_thread_count < NV_WIN_MAX_CALLBACK_THREADS) {
    host->callback_threads[host->callback_thread_count++] = tid;
  }
}

static void win_unregister_callback_thread_locked(NvWebAuthWinHost* host, DWORD tid) {
  if (host->in_flight_callbacks > 0u) {
    host->in_flight_callbacks -= 1u;
  }
  for (size_t i = 0u; i < host->callback_thread_count; ++i) {
    if (host->callback_threads[i] == tid) {
      host->callback_threads[i] = host->callback_threads[host->callback_thread_count - 1u];
      host->callback_thread_count -= 1u;
      break;
    }
  }
  WakeAllConditionVariable(&host->cv);
}

static size_t win_count_other_callbacks_locked(const NvWebAuthWinHost* host, DWORD self) {
  size_t self_matches = 0u;
  for (size_t i = 0u; i < host->callback_thread_count; ++i) {
    if (host->callback_threads[i] == self) {
      self_matches += 1u;
    }
  }
  return host->in_flight_callbacks > self_matches ? (host->in_flight_callbacks - self_matches) : 0u;
}

static void win_cleanup_session(NvWebAuthWinSession* sess) {
  close_socket_safe(&sess->listen_sock);
  close_wsa_event_safe(&sess->accept_event);
  close_wsa_event_safe(&sess->cancel_event);
}

static int32_t win_default_launch_uri(const char* utf8_url) {
  int wide_len = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8_url, -1, NULL, 0);
  if (wide_len <= 0) return NV_WEB_AUTH_WIN_INVALID_ARG;
  wchar_t* wide = (wchar_t*)malloc((size_t)wide_len * sizeof(wchar_t));
  if (wide == NULL) return NV_WEB_AUTH_WIN_INTERNAL_ERROR;
  if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8_url, -1, wide, wide_len) <= 0) {
    free(wide);
    return NV_WEB_AUTH_WIN_INVALID_ARG;
  }
  HRESULT com_hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  HINSTANCE res = ShellExecuteW(NULL, L"open", wide, NULL, NULL, SW_SHOWNORMAL);
  if (SUCCEEDED(com_hr)) {
    CoUninitialize();
  }
  free(wide);
  return ((INT_PTR)res > 32) ? NV_WEB_AUTH_WIN_OK : NV_WEB_AUTH_WIN_IO_ERROR;
}

static DWORD WINAPI win_loopback_worker(LPVOID arg) {
  NvWebAuthWinSession* sess = (NvWebAuthWinSession*)arg;
  NvWebAuthWinHost* host = sess->host;

  int32_t final_status = NV_WEB_AUTH_WIN_OK;
  uint8_t final_outcome = NV_WEB_AUTH_WIN_OUTCOME_CANCELLED;
  char* callback_url = NULL;
  size_t callback_url_len = 0u;
  unsigned rejected_count = 0u;

  char* req_buf = (char*)malloc((size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES + 1u);
  if (req_buf == NULL) {
    final_status = NV_WEB_AUTH_WIN_INTERNAL_ERROR;
    goto finish;
  }

  WSAEVENT events[2];
  events[0] = sess->cancel_event;
  events[1] = sess->accept_event;

  for (;;) {
    if (rejected_count >= NV_WEB_AUTH_LOOPBACK_MAX_REJECTED_REQUESTS) {
      final_status = NV_WEB_AUTH_WIN_IO_ERROR;
      break;
    }
    DWORD wait_rc = WSAWaitForMultipleEvents(2u, events, FALSE, WSA_INFINITE, FALSE);
    if (wait_rc == WSA_WAIT_EVENT_0) {
      final_status = NV_WEB_AUTH_WIN_OK;
      final_outcome = NV_WEB_AUTH_WIN_OUTCOME_CANCELLED;
      break;
    }
    if (wait_rc != WSA_WAIT_EVENT_0 + 1u) {
      final_status = NV_WEB_AUTH_WIN_IO_ERROR;
      break;
    }

    WSANETWORKEVENTS net_events;
    memset(&net_events, 0, sizeof(net_events));
    (void)WSAEnumNetworkEvents(sess->listen_sock, sess->accept_event, &net_events);

    /* Drain all queued connections so speculative browser preconnects cannot strand the redirect. */
    int done_outer = 0;
    for (;;) {
      if (rejected_count >= NV_WEB_AUTH_LOOPBACK_MAX_REJECTED_REQUESTS) {
        final_status = NV_WEB_AUTH_WIN_IO_ERROR;
        done_outer = 1;
        break;
      }
      SOCKET client = accept(sess->listen_sock, NULL, NULL);
      if (client == INVALID_SOCKET) {
        int err = WSAGetLastError();
        if (err == WSAEWOULDBLOCK) break;
        final_status = NV_WEB_AUTH_WIN_IO_ERROR;
        done_outer = 1;
        break;
      }

      ULONGLONG deadline_ms = GetTickCount64() + (ULONGLONG)NV_WEB_AUTH_LOOPBACK_CLIENT_TIMEOUT_MS;
      size_t total = 0u;
      int read_rc = nv_win_read_client_headers(client, sess->cancel_event, req_buf, &total,
                                               deadline_ms);
      if (read_rc < 0) {
        closesocket(client);
        final_status = NV_WEB_AUTH_WIN_OK;
        final_outcome = NV_WEB_AUTH_WIN_OUTCOME_CANCELLED;
        done_outer = 1;
        break;
      }

      const char* target = NULL;
      size_t target_len = 0u;
      if (read_rc == 0 ||
          !nv_web_auth_parse_http_get_target(req_buf, total, &target, &target_len)) {
        nv_win_send_http_response(client, sess->cancel_event, 400, "Bad Request", "Bad Request",
                                  deadline_ms);
        closesocket(client);
        rejected_count += 1u;
        continue;
      }
      if (target_len == 12u && memcmp(target, "/favicon.ico", 12u) == 0) {
        nv_win_send_http_response(client, sess->cancel_event, 404, "Not Found", "Not Found",
                                  deadline_ms);
        closesocket(client);
        rejected_count += 1u;
        continue;
      }

      int build_http = nv_web_auth_build_callback_url(
          sess->port, target, target_len, &callback_url, &callback_url_len);
      if (build_http == 500) {
        nv_win_send_http_response(client, sess->cancel_event, 500, "Internal Server Error",
                                  "Internal Server Error", deadline_ms);
        closesocket(client);
        final_status = NV_WEB_AUTH_WIN_INTERNAL_ERROR;
        done_outer = 1;
        break;
      }
      if (build_http != 200) {
        const char* reason = build_http == 414 ? "URI Too Long" : "Bad Request";
        nv_win_send_http_response(client, sess->cancel_event, build_http, reason, reason,
                                  deadline_ms);
        closesocket(client);
        rejected_count += 1u;
        continue;
      }

      nv_win_send_http_response(client, sess->cancel_event, 200, "OK",
                                kNvWebAuthLoopbackSuccessHtml, deadline_ms);
      closesocket(client);
      final_status = NV_WEB_AUTH_WIN_OK;
      final_outcome = NV_WEB_AUTH_WIN_OUTCOME_COMPLETED;
      done_outer = 1;
      break;
    }
    if (done_outer) break;
  }

finish:
  free(req_buf);
  close_socket_safe(&sess->listen_sock);
  close_wsa_event_safe(&sess->accept_event);

  nv_web_auth_win_done_cb cb = NULL;
  void* cb_ctx = NULL;
  int should_self_free = 0;
  DWORD self = GetCurrentThreadId();

  EnterCriticalSection(&host->cs);
  if (host->active == sess) {
    /* Clear `host->active` BEFORE closing `cancel_event` so concurrent `_cancel()`/`_destroy()`
     * can never signal a closed/recycled WSAEVENT handle. */
    host->active = NULL;
    close_wsa_event_safe(&sess->cancel_event);
    cb = sess->on_done;
    cb_ctx = sess->ctx;
    sess->on_done = NULL;
    sess->ctx = NULL;
    should_self_free = 1;
    if (cb != NULL) {
      win_register_callback_thread_locked(host, self);
    }
  }
  LeaveCriticalSection(&host->cs);

  if (cb != NULL) {
    cb(cb_ctx, final_status, final_outcome,
       (const uint8_t*)callback_url, callback_url_len);

    int free_host_now = 0;
    EnterCriticalSection(&host->cs);
    win_unregister_callback_thread_locked(host, self);
    if (host->free_on_cb_exit && host->in_flight_callbacks == 0u) {
      free_host_now = 1;
    }
    LeaveCriticalSection(&host->cs);
    if (free_host_now) {
      if (host->wsa_started) {
        (void)WSACleanup();
        host->wsa_started = 0;
      }
      DeleteCriticalSection(&host->cs);
      free(host);
    }
  }
  free(callback_url);

  if (should_self_free) {
    if (sess->thread != NULL) {
      CloseHandle(sess->thread);
    }
    free(sess);
  }
  return 0u;
}

NvWebAuthWinHost* nv_web_auth_win_create(void) {
  NvWebAuthWinHost* host = (NvWebAuthWinHost*)calloc(1u, sizeof(NvWebAuthWinHost));
  if (host == NULL) return NULL;
  InitializeCriticalSection(&host->cs);
  InitializeConditionVariable(&host->cv);
  WSADATA wsa_data;
  if (WSAStartup(MAKEWORD(2, 2), &wsa_data) == 0) {
    host->wsa_started = 1;
  }
  return host;
}

void nv_web_auth_win_destroy(NvWebAuthWinHost* host) {
  if (host == NULL) return;
  NvWebAuthWinSession* active = NULL;
  DWORD self = GetCurrentThreadId();

  EnterCriticalSection(&host->cs);
  host->destroyed = 1;
  active = host->active;
  host->active = NULL;
  if (active != NULL && active->cancel_event != WSA_INVALID_EVENT) {
    (void)WSASetEvent(active->cancel_event);
  }
  LeaveCriticalSection(&host->cs);

  nv_web_auth_win_done_cb destroy_cb = NULL;
  void* destroy_ctx = NULL;
  if (active != NULL) {
    if (active->thread != NULL) {
      (void)WaitForSingleObject(active->thread, INFINITE);
      CloseHandle(active->thread);
      active->thread = NULL;
    }
    destroy_cb = active->on_done;
    destroy_ctx = active->ctx;
    active->on_done = NULL;
    active->ctx = NULL;
    close_socket_safe(&active->listen_sock);
    close_wsa_event_safe(&active->accept_event);
    close_wsa_event_safe(&active->cancel_event);
    free(active);
  }

  int defer_free = 0;
  EnterCriticalSection(&host->cs);
  while (win_count_other_callbacks_locked(host, self) > 0u) {
    (void)SleepConditionVariableCS(&host->cv, &host->cs, INFINITE);
  }
  if (host->in_flight_callbacks > 0u) {
    host->free_on_cb_exit = 1;
    defer_free = 1;
  }
  LeaveCriticalSection(&host->cs);

  if (destroy_cb != NULL) {
    destroy_cb(destroy_ctx, NV_WEB_AUTH_WIN_CANCELLED, NV_WEB_AUTH_WIN_OUTCOME_CANCELLED, NULL, 0u);
  }

  if (!defer_free) {
    if (host->wsa_started) {
      (void)WSACleanup();
      host->wsa_started = 0;
    }
    DeleteCriticalSection(&host->cs);
    free(host);
  }
}

uint8_t nv_web_auth_win_can_authenticate(NvWebAuthWinHost* host) {
  if (host == NULL) return 0u;
  EnterCriticalSection(&host->cs);
  uint8_t ok = (!host->destroyed && host->wsa_started) ? 1u : 0u;
  LeaveCriticalSection(&host->cs);
  return ok;
}

void nv_web_auth_win_set_launcher(
    NvWebAuthWinHost* host,
    nv_web_auth_win_launcher_cb launcher,
    void* launcher_ctx) {
  if (host == NULL) return;
  EnterCriticalSection(&host->cs);
  host->launcher = launcher;
  host->launcher_ctx = launcher_ctx;
  LeaveCriticalSection(&host->cs);
}

uint16_t nv_web_auth_win_active_port(NvWebAuthWinHost* host) {
  if (host == NULL) return 0u;
  EnterCriticalSection(&host->cs);
  uint16_t port = host->active != NULL ? host->active->port : 0u;
  LeaveCriticalSection(&host->cs);
  return port;
}

int32_t nv_web_auth_win_authenticate(
    NvWebAuthWinHost* host,
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len,
    uint8_t ephemeral_session,
    nv_web_auth_win_done_cb on_done,
    void* ctx) {
  (void)ephemeral_session;
  if (host == NULL || on_done == NULL) {
    return NV_WEB_AUTH_WIN_INVALID_ARG;
  }
  if (!nv_web_auth_validate_request(url, url_len, callback_scheme, callback_scheme_len)) {
    return NV_WEB_AUTH_WIN_INVALID_ARG;
  }
  if (!nv_web_auth_is_http_scheme(callback_scheme, callback_scheme_len)) {
    return NV_WEB_AUTH_WIN_UNSUPPORTED;
  }
  if (!host->wsa_started) {
    return NV_WEB_AUTH_WIN_UNSUPPORTED;
  }

  NvWebAuthWinSession* sess = (NvWebAuthWinSession*)calloc(1u, sizeof(NvWebAuthWinSession));
  if (sess == NULL) return NV_WEB_AUTH_WIN_INTERNAL_ERROR;
  sess->host = host;
  sess->listen_sock = INVALID_SOCKET;
  sess->accept_event = WSA_INVALID_EVENT;
  sess->cancel_event = WSA_INVALID_EVENT;
  sess->on_done = on_done;
  sess->ctx = ctx;

  sess->accept_event = WSACreateEvent();
  sess->cancel_event = WSACreateEvent();
  if (sess->accept_event == WSA_INVALID_EVENT || sess->cancel_event == WSA_INVALID_EVENT) {
    win_cleanup_session(sess);
    free(sess);
    return NV_WEB_AUTH_WIN_IO_ERROR;
  }

  sess->listen_sock = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  if (sess->listen_sock == INVALID_SOCKET) {
    win_cleanup_session(sess);
    free(sess);
    return NV_WEB_AUTH_WIN_IO_ERROR;
  }

  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_family = AF_INET;
  addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  addr.sin_port = 0u;

  int addr_len = (int)sizeof(addr);
  if (bind(sess->listen_sock, (struct sockaddr*)&addr, (int)sizeof(addr)) == SOCKET_ERROR ||
      listen(sess->listen_sock, 4) == SOCKET_ERROR ||
      WSAEventSelect(sess->listen_sock, sess->accept_event, FD_ACCEPT) == SOCKET_ERROR ||
      getsockname(sess->listen_sock, (struct sockaddr*)&addr, &addr_len) == SOCKET_ERROR) {
    win_cleanup_session(sess);
    free(sess);
    return NV_WEB_AUTH_WIN_IO_ERROR;
  }
  sess->port = ntohs(addr.sin_port);

  char* launch_url = nv_web_auth_build_launch_url(url, url_len, sess->port);
  if (launch_url == NULL) {
    win_cleanup_session(sess);
    free(sess);
    return NV_WEB_AUTH_WIN_INTERNAL_ERROR;
  }

  nv_web_auth_win_launcher_cb launcher = NULL;
  void* launcher_ctx = NULL;

  EnterCriticalSection(&host->cs);
  if (host->destroyed || host->active != NULL) {
    int32_t err_rc = host->destroyed ? NV_WEB_AUTH_WIN_CANCELLED : NV_WEB_AUTH_WIN_INVALID_ARG;
    LeaveCriticalSection(&host->cs);
    free(launch_url);
    win_cleanup_session(sess);
    free(sess);
    return err_rc;
  }
  launcher = host->launcher;
  launcher_ctx = host->launcher_ctx;
  host->active = sess;
  sess->thread = CreateThread(NULL, 0u, win_loopback_worker, sess, 0u, NULL);
  if (sess->thread == NULL) {
    host->active = NULL;
    LeaveCriticalSection(&host->cs);
    free(launch_url);
    win_cleanup_session(sess);
    free(sess);
    return NV_WEB_AUTH_WIN_INTERNAL_ERROR;
  }
  LeaveCriticalSection(&host->cs);

  int32_t launch_rc =
      launcher != NULL ? launcher(launcher_ctx, launch_url, sess->port)
                       : win_default_launch_uri(launch_url);
  free(launch_url);

  if (launch_rc != NV_WEB_AUTH_WIN_OK) {
    int claimed = 0;
    EnterCriticalSection(&host->cs);
    if (host->active == sess) {
      host->active = NULL;
      claimed = 1;
      if (sess->cancel_event != WSA_INVALID_EVENT) {
        (void)WSASetEvent(sess->cancel_event);
      }
    }
    LeaveCriticalSection(&host->cs);
    if (claimed) {
      (void)WaitForSingleObject(sess->thread, INFINITE);
      CloseHandle(sess->thread);
      win_cleanup_session(sess);
      free(sess);
      return launch_rc;
    }
  }
  return NV_WEB_AUTH_WIN_OK;
}

int32_t nv_web_auth_win_cancel(NvWebAuthWinHost* host) {
  if (host == NULL) return NV_WEB_AUTH_WIN_OK;
  EnterCriticalSection(&host->cs);
  if (!host->destroyed && host->active != NULL && host->active->cancel_event != WSA_INVALID_EVENT) {
    (void)WSASetEvent(host->active->cancel_event);
  }
  LeaveCriticalSection(&host->cs);
  return NV_WEB_AUTH_WIN_OK;
}

#else

struct NvWebAuthWinHost {
  int unused;
};

NvWebAuthWinHost* nv_web_auth_win_create(void) {
  return (NvWebAuthWinHost*)calloc(1u, sizeof(NvWebAuthWinHost));
}

void nv_web_auth_win_destroy(NvWebAuthWinHost* host) {
  free(host);
}

uint8_t nv_web_auth_win_can_authenticate(NvWebAuthWinHost* host) {
  (void)host;
  return 0u;
}

int32_t nv_web_auth_win_authenticate(
    NvWebAuthWinHost* host,
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len,
    uint8_t ephemeral_session,
    nv_web_auth_win_done_cb on_done,
    void* ctx) {
  (void)host;
  (void)ephemeral_session;
  (void)ctx;
  if (on_done == NULL ||
      !nv_web_auth_validate_request(url, url_len, callback_scheme, callback_scheme_len)) {
    return NV_WEB_AUTH_WIN_INVALID_ARG;
  }
  return NV_WEB_AUTH_WIN_UNSUPPORTED;
}

int32_t nv_web_auth_win_cancel(NvWebAuthWinHost* host) {
  (void)host;
  return NV_WEB_AUTH_WIN_OK;
}

void nv_web_auth_win_set_launcher(
    NvWebAuthWinHost* host,
    nv_web_auth_win_launcher_cb launcher,
    void* launcher_ctx) {
  (void)host;
  (void)launcher;
  (void)launcher_ctx;
}

uint16_t nv_web_auth_win_active_port(NvWebAuthWinHost* host) {
  (void)host;
  return 0u;
}

#endif
