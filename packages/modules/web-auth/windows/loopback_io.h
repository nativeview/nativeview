#ifndef NV_WEB_AUTH_WINDOWS_LOOPBACK_IO_H
#define NV_WEB_AUTH_WINDOWS_LOOPBACK_IO_H

#ifdef _WIN32

#include <nv/web_auth/loopback_http.h>

#include <winsock2.h>
#include <windows.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

static inline void nv_win_send_all(
    SOCKET s, WSAEVENT cancel_ev, const char* data, size_t len, ULONGLONG deadline_ms) {
  WSAEVENT write_ev = WSACreateEvent();
  size_t sent = 0u;
  while (sent < len) {
    int chunk = (len - sent) > 32768u ? 32768 : (int)(len - sent);
    int n = send(s, data + sent, chunk, 0);
    if (n > 0) {
      sent += (size_t)n;
      continue;
    }
    if (WSAGetLastError() == WSAEWOULDBLOCK && write_ev != WSA_INVALID_EVENT) {
      ULONGLONG now = GetTickCount64();
      if (now >= deadline_ms) break;
      (void)WSAEventSelect(s, write_ev, FD_WRITE | FD_CLOSE);
      WSAEVENT wait_evs[2] = {cancel_ev, write_ev};
      DWORD rem = (DWORD)(deadline_ms - now);
      DWORD rc = WSAWaitForMultipleEvents(2u, wait_evs, FALSE, rem, FALSE);
      if (rc != WSA_WAIT_EVENT_0 + 1u) break;
      WSANETWORKEVENTS ne;
      memset(&ne, 0, sizeof(ne));
      (void)WSAEnumNetworkEvents(s, write_ev, &ne);
      if ((ne.lNetworkEvents & FD_CLOSE) != 0 && (ne.lNetworkEvents & FD_WRITE) == 0) break;
      continue;
    }
    break;
  }
  if (write_ev != WSA_INVALID_EVENT) {
    (void)WSAEventSelect(s, NULL, 0);
    WSACloseEvent(write_ev);
  }
}

static inline void nv_win_send_http_response(
    SOCKET s,
    WSAEVENT cancel_ev,
    int status_code,
    const char* reason,
    const char* body,
    ULONGLONG deadline_ms) {
  char header[256];
  size_t body_len = strlen(body);
  int hdr_len = nv_web_auth_format_http_header(header, sizeof(header), status_code, reason, body_len);
  if (hdr_len > 0) {
    nv_win_send_all(s, cancel_ev, header, (size_t)hdr_len, deadline_ms);
    nv_win_send_all(s, cancel_ev, body, body_len, deadline_ms);
  }
}

/* Reads one HTTP request from non-blocking `client` multiplexed with `cancel_ev` under a bounded
 * total deadline. Returns: 1 = headers received, 0 = timed out / malformed / EOF, -1 = cancelled. */
static inline int nv_win_read_client_headers(
    SOCKET client, WSAEVENT cancel_ev, char* req_buf, size_t* out_total, ULONGLONG deadline_ms) {
  WSAEVENT client_ev = WSACreateEvent();
  if (client_ev == WSA_INVALID_EVENT) {
    *out_total = 0u;
    return 0;
  }
  if (WSAEventSelect(client, client_ev, FD_READ | FD_CLOSE) == SOCKET_ERROR) {
    WSACloseEvent(client_ev);
    *out_total = 0u;
    return 0;
  }

  size_t total = 0u;
  int result = 0;
  WSAEVENT wait_evs[2] = {cancel_ev, client_ev};

  for (;;) {
    ULONGLONG now = GetTickCount64();
    if (now >= deadline_ms) {
      result = 0;
      break;
    }
    DWORD rem = (DWORD)(deadline_ms - now);
    DWORD wrc = WSAWaitForMultipleEvents(2u, wait_evs, FALSE, rem, FALSE);
    if (wrc == WSA_WAIT_EVENT_0) {
      result = -1;
      break;
    }
    if (wrc != WSA_WAIT_EVENT_0 + 1u) {
      result = 0;
      break;
    }

    WSANETWORKEVENTS ne;
    memset(&ne, 0, sizeof(ne));
    (void)WSAEnumNetworkEvents(client, client_ev, &ne);

    int eof_or_err = 0;
    while (total < (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES) {
      int cap = (int)((size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES - total);
      int n = recv(client, req_buf + total, cap, 0);
      if (n > 0) {
        total += (size_t)n;
        if (nv_web_auth_find_http_headers_end(req_buf, total)) {
          result = 1;
          goto done;
        }
        continue;
      }
      if (n == 0) {
        eof_or_err = 1;
        break;
      }
      int err = WSAGetLastError();
      if (err == WSAEWOULDBLOCK) break;
      eof_or_err = 1;
      break;
    }
    if (eof_or_err || total >= (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES ||
        (ne.lNetworkEvents & FD_CLOSE) != 0) {
      result = 0;
      break;
    }
  }

done:
  (void)WSAEventSelect(client, NULL, 0);
  WSACloseEvent(client_ev);
  *out_total = total;
  return result;
}

#endif /* _WIN32 */

#endif /* NV_WEB_AUTH_WINDOWS_LOOPBACK_IO_H */
