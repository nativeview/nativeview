#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/web_auth/linux/core.h>
#include <nv/web_auth/validation.h>

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#if defined(NV_WEB_AUTH_LINUX_HAS_GIO) && NV_WEB_AUTH_LINUX_HAS_GIO
#include <gio/gio.h>
#endif

extern char** environ;

static const char kSuccessHtml[] =
    "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">"
    "<title>Authentication Complete</title></head>"
    "<body><h1>Authentication complete</h1>"
    "<p>You may close this window.</p></body></html>";

typedef struct NvWebAuthLinuxSession {
  NvWebAuthLinuxHost* host;
  int listen_fd;
  int wake_pipe[2];
  uint16_t port;
  nv_web_auth_linux_done_cb on_done;
  void* ctx;
  pthread_t thread;
  int thread_started;
} NvWebAuthLinuxSession;

struct NvWebAuthLinuxHost {
  pthread_mutex_t mu;
  int destroyed;
  NvWebAuthLinuxSession* active;
  nv_web_auth_linux_launcher_cb launcher;
  void* launcher_ctx;
};

static int set_nonblocking_cloexec(int fd) {
  int flags = fcntl(fd, F_GETFL, 0);
  if (flags < 0 || fcntl(fd, F_SETFL, flags | O_NONBLOCK) < 0) {
    return -1;
  }
  int fdflags = fcntl(fd, F_GETFD, 0);
  if (fdflags >= 0) {
    (void)fcntl(fd, F_SETFD, fdflags | FD_CLOEXEC);
  }
  return 0;
}

static void close_fd_safe(int* fd) {
  if (*fd >= 0) {
    (void)close(*fd);
    *fd = -1;
  }
}

static void send_all(int fd, const char* data, size_t len) {
  size_t sent = 0u;
  while (sent < len) {
    ssize_t n = send(fd, data + sent, len - sent, 0);
    if (n > 0) {
      sent += (size_t)n;
      continue;
    }
    if (n < 0 && errno == EINTR) continue;
    break;
  }
}

static void send_http_response(int client_fd, int status_code, const char* reason,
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
    send_all(client_fd, header, (size_t)hdr_len);
    send_all(client_fd, body, body_len);
  }
}

/* Rewrites RFC 8252 ephemeral port placeholders (`127.0.0.1:0` or percent-encoded
 * `127.0.0.1%3A0` / `127.0.0.1%3a0`) to the actual bound loopback port. */
static char* build_launch_url(const uint8_t* url, size_t url_len, uint16_t port) {
  char port_buf[16];
  int port_len = snprintf(port_buf, sizeof(port_buf), "%u", (unsigned)port);
  if (port_len <= 0) return NULL;

  /* Worst-case expansion: every ":0" (2 bytes) expands to ":65535" (+4 bytes). */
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

static int32_t default_launch_uri(const char* uri) {
#if defined(NV_WEB_AUTH_LINUX_HAS_GIO) && NV_WEB_AUTH_LINUX_HAS_GIO
  GError* err = NULL;
  if (g_app_info_launch_default_for_uri(uri, NULL, &err)) {
    return NV_WEB_AUTH_LINUX_OK;
  }
  if (err != NULL) {
    g_error_free(err);
  }
#endif
  /* Fallback: posix_spawnp("xdg-open", ...) with zero shell interpolation. */
  pid_t pid = 0;
  char* argv[3];
  argv[0] = (char*)"xdg-open";
  argv[1] = (char*)uri;
  argv[2] = NULL;
  int rc = posix_spawnp(&pid, "xdg-open", NULL, NULL, argv, environ);
  if (rc != 0) {
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }
  return NV_WEB_AUTH_LINUX_OK;
}

/* Parses an HTTP/1.x GET request target from `buf[0..len]`. Returns 1 on valid GET request. */
static int parse_http_get_target(const char* buf, size_t len, const char** out_target,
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

static void* loopback_worker(void* arg) {
  NvWebAuthLinuxSession* sess = (NvWebAuthLinuxSession*)arg;
  NvWebAuthLinuxHost* host = sess->host;

  int32_t final_status = NV_WEB_AUTH_LINUX_OK;
  uint8_t final_outcome = NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED;
  char* callback_url = NULL;
  size_t callback_url_len = 0u;

  char* req_buf = (char*)malloc((size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES + 1u);
  if (req_buf == NULL) {
    final_status = NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
    goto finish;
  }

  for (;;) {
    struct pollfd pfds[2];
    pfds[0].fd = sess->wake_pipe[0];
    pfds[0].events = POLLIN;
    pfds[0].revents = 0;
    pfds[1].fd = sess->listen_fd;
    pfds[1].events = POLLIN;
    pfds[1].revents = 0;

    int prc = poll(pfds, 2, -1);
    if (prc < 0) {
      if (errno == EINTR) continue;
      final_status = NV_WEB_AUTH_LINUX_IO_ERROR;
      break;
    }
    if ((pfds[0].revents & (POLLIN | POLLHUP | POLLERR)) != 0) {
      final_status = NV_WEB_AUTH_LINUX_OK;
      final_outcome = NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED;
      break;
    }
    if ((pfds[1].revents & POLLIN) == 0) {
      continue;
    }

    int client_fd = accept(sess->listen_fd, NULL, NULL);
    if (client_fd < 0) {
      if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) continue;
      final_status = NV_WEB_AUTH_LINUX_IO_ERROR;
      break;
    }

    struct timeval tv;
    tv.tv_sec = 5;
    tv.tv_usec = 0;
    (void)setsockopt(client_fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    (void)setsockopt(client_fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));

    size_t total = 0u;
    int got_headers = 0;
    while (total < (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES) {
      ssize_t n = recv(client_fd, req_buf + total,
                       (size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES - total, 0);
      if (n > 0) {
        total += (size_t)n;
        req_buf[total] = '\0';
        if (strstr(req_buf, "\r\n\r\n") != NULL) {
          got_headers = 1;
          break;
        }
        continue;
      }
      if (n < 0 && errno == EINTR) continue;
      break;
    }

    const char* target = NULL;
    size_t target_len = 0u;
    if (!got_headers || !parse_http_get_target(req_buf, total, &target, &target_len)) {
      send_http_response(client_fd, 400, "Bad Request", "Bad Request");
      (void)close(client_fd);
      continue;
    }
    if (target_len == 12u && memcmp(target, "/favicon.ico", 12u) == 0) {
      send_http_response(client_fd, 404, "Not Found", "Not Found");
      (void)close(client_fd);
      continue;
    }

    size_t cb_cap = 32u + target_len;
    if (cb_cap > (size_t)NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES + 1u) {
      send_http_response(client_fd, 414, "URI Too Long", "URI Too Long");
      (void)close(client_fd);
      continue;
    }
    callback_url = (char*)malloc(cb_cap);
    if (callback_url == NULL) {
      send_http_response(client_fd, 500, "Internal Server Error", "Internal Server Error");
      (void)close(client_fd);
      final_status = NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
      break;
    }
    int prefix_len = snprintf(callback_url, cb_cap, "http://127.0.0.1:%u", (unsigned)sess->port);
    if (prefix_len <= 0 || (size_t)prefix_len + target_len > (size_t)NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES) {
      free(callback_url);
      callback_url = NULL;
      send_http_response(client_fd, 414, "URI Too Long", "URI Too Long");
      (void)close(client_fd);
      continue;
    }
    memcpy(callback_url + prefix_len, target, target_len);
    callback_url_len = (size_t)prefix_len + target_len;
    callback_url[callback_url_len] = '\0';

    send_http_response(client_fd, 200, "OK", kSuccessHtml);
    (void)close(client_fd);
    final_status = NV_WEB_AUTH_LINUX_OK;
    final_outcome = NV_WEB_AUTH_LINUX_OUTCOME_COMPLETED;
    break;
  }

finish:
  free(req_buf);
  close_fd_safe(&sess->listen_fd);
  close_fd_safe(&sess->wake_pipe[0]);
  close_fd_safe(&sess->wake_pipe[1]);

  nv_web_auth_linux_done_cb cb = NULL;
  void* cb_ctx = NULL;
  int should_detach = 0;

  pthread_mutex_lock(&host->mu);
  if (!host->destroyed && host->active == sess) {
    cb = sess->on_done;
    cb_ctx = sess->ctx;
    host->active = NULL;
    should_detach = 1;
  }
  pthread_mutex_unlock(&host->mu);

  if (cb != NULL) {
    cb(cb_ctx, final_status, final_outcome,
       (const uint8_t*)callback_url, callback_url_len);
  }
  free(callback_url);

  if (should_detach) {
    (void)pthread_detach(pthread_self());
    free(sess);
  }
  return NULL;
}

NvWebAuthLinuxHost* nv_web_auth_linux_create(void) {
  NvWebAuthLinuxHost* host = (NvWebAuthLinuxHost*)calloc(1u, sizeof(NvWebAuthLinuxHost));
  if (host == NULL) return NULL;
  if (pthread_mutex_init(&host->mu, NULL) != 0) {
    free(host);
    return NULL;
  }
  return host;
}

void nv_web_auth_linux_destroy(NvWebAuthLinuxHost* host) {
  if (host == NULL) return;
  NvWebAuthLinuxSession* active = NULL;

  pthread_mutex_lock(&host->mu);
  host->destroyed = 1;
  active = host->active;
  host->active = NULL;
  if (active != NULL && active->wake_pipe[1] >= 0) {
    uint8_t byte = 1u;
    ssize_t unused = write(active->wake_pipe[1], &byte, 1u);
    (void)unused;
  }
  pthread_mutex_unlock(&host->mu);

  if (active != NULL) {
    if (active->thread_started) {
      (void)pthread_join(active->thread, NULL);
    }
    close_fd_safe(&active->listen_fd);
    close_fd_safe(&active->wake_pipe[0]);
    close_fd_safe(&active->wake_pipe[1]);
    free(active);
  }

  pthread_mutex_destroy(&host->mu);
  free(host);
}

uint8_t nv_web_auth_linux_can_authenticate(NvWebAuthLinuxHost* host) {
  if (host == NULL) return 0u;
  pthread_mutex_lock(&host->mu);
  int has_custom = host->launcher != NULL;
  int destroyed = host->destroyed;
  pthread_mutex_unlock(&host->mu);
  if (destroyed) return 0u;
  if (has_custom) return 1u;
  const char* display = getenv("DISPLAY");
  const char* wayland = getenv("WAYLAND_DISPLAY");
  return ((display != NULL && display[0] != '\0') ||
          (wayland != NULL && wayland[0] != '\0'))
             ? 1u
             : 0u;
}

void nv_web_auth_linux_set_launcher(
    NvWebAuthLinuxHost* host,
    nv_web_auth_linux_launcher_cb launcher,
    void* launcher_ctx) {
  if (host == NULL) return;
  pthread_mutex_lock(&host->mu);
  host->launcher = launcher;
  host->launcher_ctx = launcher_ctx;
  pthread_mutex_unlock(&host->mu);
}

uint16_t nv_web_auth_linux_active_port(NvWebAuthLinuxHost* host) {
  if (host == NULL) return 0u;
  pthread_mutex_lock(&host->mu);
  uint16_t port = host->active != NULL ? host->active->port : 0u;
  pthread_mutex_unlock(&host->mu);
  return port;
}

int32_t nv_web_auth_linux_authenticate(
    NvWebAuthLinuxHost* host,
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len,
    uint8_t ephemeral_session,
    nv_web_auth_linux_done_cb on_done,
    void* ctx) {
  (void)ephemeral_session;
  if (host == NULL || on_done == NULL) {
    return NV_WEB_AUTH_LINUX_INVALID_ARG;
  }
  if (!nv_web_auth_validate_request(url, url_len, callback_scheme, callback_scheme_len)) {
    return NV_WEB_AUTH_LINUX_INVALID_ARG;
  }

  NvWebAuthLinuxSession* sess = (NvWebAuthLinuxSession*)calloc(1u, sizeof(NvWebAuthLinuxSession));
  if (sess == NULL) return NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
  sess->host = host;
  sess->listen_fd = -1;
  sess->wake_pipe[0] = -1;
  sess->wake_pipe[1] = -1;
  sess->on_done = on_done;
  sess->ctx = ctx;

  if (pipe(sess->wake_pipe) != 0 || set_nonblocking_cloexec(sess->wake_pipe[0]) != 0 ||
      set_nonblocking_cloexec(sess->wake_pipe[1]) != 0) {
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }

  sess->listen_fd = socket(AF_INET, SOCK_STREAM, 0);
  if (sess->listen_fd < 0 || set_nonblocking_cloexec(sess->listen_fd) != 0) {
    close_fd_safe(&sess->listen_fd);
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }

  int reuse = 1;
  (void)setsockopt(sess->listen_fd, SOL_SOCKET, SO_REUSEADDR, &reuse, sizeof(reuse));

  struct sockaddr_in addr;
  memset(&addr, 0, sizeof(addr));
  addr.sin_family = AF_INET;
  addr.sin_addr.s_addr = htonl(0x7F000001u);
  addr.sin_port = 0;

  if (bind(sess->listen_fd, (struct sockaddr*)&addr, sizeof(addr)) != 0 ||
      listen(sess->listen_fd, 4) != 0) {
    close_fd_safe(&sess->listen_fd);
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }

  socklen_t addr_len = (socklen_t)sizeof(addr);
  if (getsockname(sess->listen_fd, (struct sockaddr*)&addr, &addr_len) != 0) {
    close_fd_safe(&sess->listen_fd);
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }
  sess->port = ntohs(addr.sin_port);

  char* launch_url = build_launch_url(url, url_len, sess->port);
  if (launch_url == NULL) {
    close_fd_safe(&sess->listen_fd);
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
  }

  nv_web_auth_linux_launcher_cb launcher = NULL;
  void* launcher_ctx = NULL;

  pthread_mutex_lock(&host->mu);
  if (host->destroyed) {
    pthread_mutex_unlock(&host->mu);
    free(launch_url);
    close_fd_safe(&sess->listen_fd);
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_CANCELLED;
  }
  if (host->active != NULL) {
    /* Single active session rule: reject concurrent authenticate with INVALID_ARG. */
    pthread_mutex_unlock(&host->mu);
    free(launch_url);
    close_fd_safe(&sess->listen_fd);
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_INVALID_ARG;
  }
  launcher = host->launcher;
  launcher_ctx = host->launcher_ctx;
  host->active = sess;

  if (pthread_create(&sess->thread, NULL, loopback_worker, sess) != 0) {
    host->active = NULL;
    pthread_mutex_unlock(&host->mu);
    free(launch_url);
    close_fd_safe(&sess->listen_fd);
    close_fd_safe(&sess->wake_pipe[0]);
    close_fd_safe(&sess->wake_pipe[1]);
    free(sess);
    return NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
  }
  sess->thread_started = 1;
  pthread_mutex_unlock(&host->mu);

  int32_t launch_rc =
      launcher != NULL ? launcher(launcher_ctx, launch_url, sess->port)
                       : default_launch_uri(launch_url);
  free(launch_url);

  if (launch_rc != NV_WEB_AUTH_LINUX_OK) {
    /* Stop the worker without firing `on_done` because we return the error synchronously. */
    int claimed = 0;
    pthread_mutex_lock(&host->mu);
    if (host->active == sess) {
      host->active = NULL;
      claimed = 1;
      if (sess->wake_pipe[1] >= 0) {
        uint8_t byte = 1u;
        ssize_t unused = write(sess->wake_pipe[1], &byte, 1u);
        (void)unused;
      }
    }
    pthread_mutex_unlock(&host->mu);
    if (claimed) {
      (void)pthread_join(sess->thread, NULL);
      close_fd_safe(&sess->listen_fd);
      close_fd_safe(&sess->wake_pipe[0]);
      close_fd_safe(&sess->wake_pipe[1]);
      free(sess);
      return launch_rc;
    }
    /* Worker already completed before launch returned; callback already fired. */
  }
  return NV_WEB_AUTH_LINUX_OK;
}

int32_t nv_web_auth_linux_cancel(NvWebAuthLinuxHost* host) {
  if (host == NULL) return NV_WEB_AUTH_LINUX_OK;
  pthread_mutex_lock(&host->mu);
  if (!host->destroyed && host->active != NULL && host->active->wake_pipe[1] >= 0) {
    uint8_t byte = 1u;
    ssize_t unused = write(host->active->wake_pipe[1], &byte, 1u);
    (void)unused;
  }
  pthread_mutex_unlock(&host->mu);
  return NV_WEB_AUTH_LINUX_OK;
}
