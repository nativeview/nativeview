#include "core.h"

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
#include <shellapi.h>

static const char kWinSuccessHtml[] =
    "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">"
    "<title>Authentication Complete</title></head>"
    "<body><h1>Authentication complete</h1>"
    "<p>You may close this window.</p></body></html>";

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
  int wsa_started;
  int destroyed;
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

static void win_send_all(SOCKET s, const char* data, size_t len) {
  size_t sent = 0u;
  while (sent < len) {
    int chunk = (len - sent) > 32768u ? 32768 : (int)(len - sent);
    int n = send(s, data + sent, chunk, 0);
    if (n <= 0) break;
    sent += (size_t)n;
  }
}

static void win_send_http_response(SOCKET s, int status_code, const char* reason,
                                   const char* body) {
  char header[256];
  size_t body_len = strlen(body);
  int hdr_len = snprintf(
      header,
      sizeof(header),
      "HTTP/1.1 %d %s\r\n"
      "Content-Type: text/html; charset=utf-8\r\n"
      "Content-Length: %zu\r\n"
      "Cache-Control: no-store\r\n"
      "Connection: close\r\n\r\n",
      status_code,
      reason,
      body_len);
  if (hdr_len > 0 && (size_t)hdr_len < sizeof(header)) {
    win_send_all(s, header, (size_t)hdr_len);
    win_send_all(s, body, body_len);
  }
}

static char* win_build_launch_url(const uint8_t* url, size_t url_len, uint16_t port) {
  char port_buf[16];
  int port_len = snprintf(port_buf, sizeof(port_buf), "%u", (unsigned)port);
  if (port_len <= 0) return NULL;

  size_t cap = url_len + (url_len / 2u + 1u) * 5u + 16u;
  char* out = (char*)malloc(cap);
  if (out == NULL) return NULL;

  size_t i = 0u;
  size_t w = 0u;
  while (i < url_len) {
    if (i + 11u <= url_len && memcmp(url + i, "127.0.0.1:0", 11u) == 0 &&
        (i + 11u == url_len || url[i + 11u] < (uint8_t)'0' || url[i + 11u] > (uint8_t)'9')) {
      memcpy(out + w, "127.0.0.1:", 10u);
      w += 10u;
      memcpy(out + w, port_buf, (size_t)port_len);
      w += (size_t)port_len;
      i += 11u;
      continue;
    }
    if (i + 13u <= url_len && memcmp(url + i, "127.0.0.1%3", 11u) == 0 &&
        (url[i + 11u] == (uint8_t)'A' || url[i + 11u] == (uint8_t)'a') &&
        url[i + 12u] == (uint8_t)'0' &&
        (i + 13u == url_len || url[i + 13u] < (uint8_t)'0' || url[i + 13u] > (uint8_t)'9')) {
      memcpy(out + w, url + i, 12u);
      w += 12u;
      memcpy(out + w, port_buf, (size_t)port_len);
      w += (size_t)port_len;
      i += 13u;
      continue;
    }
    out[w++] = (char)url[i++];
  }
  out[w] = '\0';
  return out;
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
  HINSTANCE res = ShellExecuteW(NULL, L"open", wide, NULL, NULL, SW_SHOWNORMAL);
  free(wide);
  return ((INT_PTR)res > 32) ? NV_WEB_AUTH_WIN_OK : NV_WEB_AUTH_WIN_IO_ERROR;
}

static int win_parse_http_get_target(const char* buf, size_t len, const char** out_target,
                                     size_t* out_target_len) {
  const char* line_end = NULL;
  for (size_t i = 0u; i + 1u < len; ++i) {
    if (buf[i] == '\r' && buf[i + 1u] == '\n') {
      line_end = buf + i;
      break;
    }
  }
  if (line_end == NULL) return 0;
  size_t line_len = (size_t)(line_end - buf);
  if (line_len < 14u || memcmp(buf, "GET ", 4u) != 0) return 0;

  const char* target = buf + 4u;
  const char* sp = (const char*)memchr(target, ' ', line_len - 4u);
  if (sp == NULL || sp == target) return 0;
  size_t target_len = (size_t)(sp - target);
  if (target[0] != '/') return 0;
  for (size_t i = 0u; i < target_len; ++i) {
    uint8_t b = (uint8_t)target[i];
    if (b <= 0x20u || b == 0x7Fu) return 0;
  }
  *out_target = target;
  *out_target_len = target_len;
  return 1;
}

static DWORD WINAPI win_loopback_worker(LPVOID arg) {
  NvWebAuthWinSession* sess = (NvWebAuthWinSession*)arg;
  NvWebAuthWinHost* host = sess->host;

  int32_t final_status = NV_WEB_AUTH_WIN_OK;
  uint8_t final_outcome = NV_WEB_AUTH_WIN_OUTCOME_CANCELLED;
  char* callback_url = NULL;
  size_t callback_url_len = 0u;

  char* req_buf = (char*)malloc((size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES + 1u);
  if (req_buf == NULL) {
    final_status = NV_WEB_AUTH_WIN_INTERNAL_ERROR;
    goto finish;
  }

  WSAEVENT events[2];
  events[0] = sess->cancel_event;
  events[1] = sess->accept_event;

  for (;;) {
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

    SOCKET client = accept(sess->listen_sock, NULL, NULL);
    if (client == INVALID_SOCKET) {
      int err = WSAGetLastError();
      if (err == WSAEWOULDBLOCK) continue;
      final_status = NV_WEB_AUTH_WIN_IO_ERROR;
      break;
    }

    u_long blocking = 0u;
    (void)ioctlsocket(client, FIONBIO, &blocking);
    DWORD timeout_ms = 5000u;
    (void)setsockopt(client, SOL_SOCKET, SO_RCVTIMEO, (const char*)&timeout_ms, sizeof(timeout_ms));
    (void)setsockopt(client, SOL_SOCKET, SO_SNDTIMEO, (const char*)&timeout_ms, sizeof(timeout_ms));

    size_t total = 0u;
    int got_headers = 0;
    while (total < (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES) {
      int rem = (int)((size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES - total);
      int n = recv(client, req_buf + total, rem, 0);
      if (n > 0) {
        total += (size_t)n;
        req_buf[total] = '\0';
        if (strstr(req_buf, "\r\n\r\n") != NULL) {
          got_headers = 1;
          break;
        }
        continue;
      }
      break;
    }

    const char* target = NULL;
    size_t target_len = 0u;
    if (!got_headers || !win_parse_http_get_target(req_buf, total, &target, &target_len)) {
      win_send_http_response(client, 400, "Bad Request", "Bad Request");
      closesocket(client);
      continue;
    }
    if (target_len == 12u && memcmp(target, "/favicon.ico", 12u) == 0) {
      win_send_http_response(client, 404, "Not Found", "Not Found");
      closesocket(client);
      continue;
    }

    size_t cb_cap = 32u + target_len;
    if (cb_cap > (size_t)NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES + 1u) {
      win_send_http_response(client, 414, "URI Too Long", "URI Too Long");
      closesocket(client);
      continue;
    }
    callback_url = (char*)malloc(cb_cap);
    if (callback_url == NULL) {
      win_send_http_response(client, 500, "Internal Server Error", "Internal Server Error");
      closesocket(client);
      final_status = NV_WEB_AUTH_WIN_INTERNAL_ERROR;
      break;
    }
    int prefix_len = snprintf(callback_url, cb_cap, "http://127.0.0.1:%u", (unsigned)sess->port);
    if (prefix_len <= 0 ||
        (size_t)prefix_len + target_len > (size_t)NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES) {
      free(callback_url);
      callback_url = NULL;
      win_send_http_response(client, 414, "URI Too Long", "URI Too Long");
      closesocket(client);
      continue;
    }
    memcpy(callback_url + prefix_len, target, target_len);
    callback_url_len = (size_t)prefix_len + target_len;
    callback_url[callback_url_len] = '\0';

    win_send_http_response(client, 200, "OK", kWinSuccessHtml);
    closesocket(client);
    final_status = NV_WEB_AUTH_WIN_OK;
    final_outcome = NV_WEB_AUTH_WIN_OUTCOME_COMPLETED;
    break;
  }

finish:
  free(req_buf);
  close_socket_safe(&sess->listen_sock);
  close_wsa_event_safe(&sess->accept_event);
  close_wsa_event_safe(&sess->cancel_event);

  nv_web_auth_win_done_cb cb = NULL;
  void* cb_ctx = NULL;
  int should_self_free = 0;

  EnterCriticalSection(&host->cs);
  if (!host->destroyed && host->active == sess) {
    cb = sess->on_done;
    cb_ctx = sess->ctx;
    host->active = NULL;
    should_self_free = 1;
  }
  LeaveCriticalSection(&host->cs);

  if (cb != NULL) {
    cb(cb_ctx, final_status, final_outcome,
       (const uint8_t*)callback_url, callback_url_len);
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
  WSADATA wsa_data;
  if (WSAStartup(MAKEWORD(2, 2), &wsa_data) == 0) {
    host->wsa_started = 1;
  }
  return host;
}

void nv_web_auth_win_destroy(NvWebAuthWinHost* host) {
  if (host == NULL) return;
  NvWebAuthWinSession* active = NULL;

  EnterCriticalSection(&host->cs);
  host->destroyed = 1;
  active = host->active;
  host->active = NULL;
  if (active != NULL && active->cancel_event != WSA_INVALID_EVENT) {
    (void)WSASetEvent(active->cancel_event);
  }
  LeaveCriticalSection(&host->cs);

  if (active != NULL) {
    if (active->thread != NULL) {
      (void)WaitForSingleObject(active->thread, INFINITE);
      CloseHandle(active->thread);
      active->thread = NULL;
    }
    close_socket_safe(&active->listen_sock);
    close_wsa_event_safe(&active->accept_event);
    close_wsa_event_safe(&active->cancel_event);
    free(active);
  }

  if (host->wsa_started) {
    (void)WSACleanup();
    host->wsa_started = 0;
  }
  DeleteCriticalSection(&host->cs);
  free(host);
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
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
    free(sess);
    return NV_WEB_AUTH_WIN_IO_ERROR;
  }

  sess->listen_sock = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  if (sess->listen_sock == INVALID_SOCKET) {
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
    free(sess);
    return NV_WEB_AUTH_WIN_IO_ERROR;
  }

  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_family = AF_INET;
  addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  addr.sin_port = 0u;

  if (bind(sess->listen_sock, (struct sockaddr*)&addr, (int)sizeof(addr)) == SOCKET_ERROR ||
      listen(sess->listen_sock, 4) == SOCKET_ERROR ||
      WSAEventSelect(sess->listen_sock, sess->accept_event, FD_ACCEPT) == SOCKET_ERROR) {
    close_socket_safe(&sess->listen_sock);
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
    free(sess);
    return NV_WEB_AUTH_WIN_IO_ERROR;
  }

  int addr_len = (int)sizeof(addr);
  if (getsockname(sess->listen_sock, (struct sockaddr*)&addr, &addr_len) == SOCKET_ERROR) {
    close_socket_safe(&sess->listen_sock);
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
    free(sess);
    return NV_WEB_AUTH_WIN_IO_ERROR;
  }
  sess->port = ntohs(addr.sin_port);

  char* launch_url = win_build_launch_url(url, url_len, sess->port);
  if (launch_url == NULL) {
    close_socket_safe(&sess->listen_sock);
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
    free(sess);
    return NV_WEB_AUTH_WIN_INTERNAL_ERROR;
  }

  nv_web_auth_win_launcher_cb launcher = NULL;
  void* launcher_ctx = NULL;

  EnterCriticalSection(&host->cs);
  if (host->destroyed) {
    LeaveCriticalSection(&host->cs);
    free(launch_url);
    close_socket_safe(&sess->listen_sock);
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
    free(sess);
    return NV_WEB_AUTH_WIN_CANCELLED;
  }
  if (host->active != NULL) {
    LeaveCriticalSection(&host->cs);
    free(launch_url);
    close_socket_safe(&sess->listen_sock);
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
    free(sess);
    return NV_WEB_AUTH_WIN_INVALID_ARG;
  }
  launcher = host->launcher;
  launcher_ctx = host->launcher_ctx;
  host->active = sess;
  sess->thread = CreateThread(NULL, 0u, win_loopback_worker, sess, 0u, NULL);
  if (sess->thread == NULL) {
    host->active = NULL;
    LeaveCriticalSection(&host->cs);
    free(launch_url);
    close_socket_safe(&sess->listen_sock);
    close_wsa_event_safe(&sess->accept_event);
    close_wsa_event_safe(&sess->cancel_event);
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
      close_socket_safe(&sess->listen_sock);
      close_wsa_event_safe(&sess->accept_event);
      close_wsa_event_safe(&sess->cancel_event);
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

/* Non-Windows portable fallback so `windows/core.c` still builds on POSIX CMake dry-runs. */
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
