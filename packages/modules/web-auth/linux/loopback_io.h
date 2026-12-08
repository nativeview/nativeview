#ifndef NV_WEB_AUTH_LINUX_LOOPBACK_IO_H
#define NV_WEB_AUTH_LINUX_LOOPBACK_IO_H

#include <nv/web_auth/loopback_http.h>

#include <errno.h>
#include <poll.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>

static inline int64_t nv_linux_monotonic_ms(void) {
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
  return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000L);
}

static inline void nv_linux_send_all(
    int fd, int wake_fd, const char* data, size_t len, int64_t deadline_ms) {
  int send_flags = 0;
#ifdef MSG_NOSIGNAL
  send_flags = MSG_NOSIGNAL;
#endif
  size_t sent = 0u;
  while (sent < len) {
    ssize_t n = send(fd, data + sent, len - sent, send_flags);
    if (n > 0) {
      sent += (size_t)n;
      continue;
    }
    if (n < 0 && errno == EINTR) continue;
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
      int64_t rem = deadline_ms - nv_linux_monotonic_ms();
      if (rem <= 0) break;
      struct pollfd pfds[2];
      pfds[0].fd = wake_fd;
      pfds[0].events = POLLIN;
      pfds[0].revents = 0;
      pfds[1].fd = fd;
      pfds[1].events = POLLOUT;
      pfds[1].revents = 0;
      int prc = poll(pfds, 2, (int)(rem > 60000 ? 60000 : rem));
      if (prc <= 0 || (pfds[0].revents & (POLLIN | POLLHUP | POLLERR)) != 0 ||
          (pfds[1].revents & (POLLERR | POLLHUP | POLLNVAL)) != 0) {
        break;
      }
      continue;
    }
    break;
  }
}

static inline void nv_linux_send_http_response(
    int client_fd,
    int wake_fd,
    int status_code,
    const char* reason,
    const char* body,
    int64_t deadline_ms) {
  char header[256];
  size_t body_len = strlen(body);
  int hdr_len = nv_web_auth_format_http_header(header, sizeof(header), status_code, reason, body_len);
  if (hdr_len > 0) {
    nv_linux_send_all(client_fd, wake_fd, header, (size_t)hdr_len, deadline_ms);
    nv_linux_send_all(client_fd, wake_fd, body, body_len, deadline_ms);
  }
}

/* Reads one HTTP request from non-blocking `client_fd` multiplexed with `wake_fd` under a bounded
 * total deadline. Returns: 1 = headers received, 0 = timed out / malformed / EOF, -1 = cancelled. */
static inline int nv_linux_read_client_headers(
    int client_fd, int wake_fd, char* req_buf, size_t* out_total, int64_t deadline_ms) {
  size_t total = 0u;
  for (;;) {
    int64_t rem = deadline_ms - nv_linux_monotonic_ms();
    if (rem <= 0) {
      *out_total = total;
      return 0;
    }
    struct pollfd pfds[2];
    pfds[0].fd = wake_fd;
    pfds[0].events = POLLIN;
    pfds[0].revents = 0;
    pfds[1].fd = client_fd;
    pfds[1].events = POLLIN;
    pfds[1].revents = 0;

    int prc = poll(pfds, 2, (int)(rem > 60000 ? 60000 : rem));
    if (prc < 0) {
      if (errno == EINTR) continue;
      *out_total = total;
      return 0;
    }
    if (prc == 0) {
      *out_total = total;
      return 0;
    }
    if ((pfds[0].revents & (POLLIN | POLLHUP | POLLERR)) != 0) {
      *out_total = total;
      return -1;
    }
    if ((pfds[1].revents & (POLLIN | POLLHUP | POLLERR)) == 0) {
      continue;
    }

    while (total < (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES) {
      ssize_t n = recv(client_fd, req_buf + total,
                       (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES - total, 0);
      if (n > 0) {
        total += (size_t)n;
        if (nv_web_auth_find_http_headers_end(req_buf, total)) {
          *out_total = total;
          return 1;
        }
        continue;
      }
      if (n == 0) {
        *out_total = total;
        return 0;
      }
      if (errno == EINTR) continue;
      if (errno == EAGAIN || errno == EWOULDBLOCK) break;
      *out_total = total;
      return 0;
    }
    if (total >= (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES) {
      *out_total = total;
      return 0;
    }
  }
}

#endif /* NV_WEB_AUTH_LINUX_LOOPBACK_IO_H */
