#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/web_auth/linux/core.h>
#include <nv/web_auth/loopback_http.h>
#include <nv/web_auth/validation.h>
#include "loopback_io.h"

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#if defined(NV_WEB_AUTH_LINUX_HAS_GIO) && NV_WEB_AUTH_LINUX_HAS_GIO
#include <gio/gio.h>
#endif

#define NV_LINUX_MAX_CALLBACK_THREADS 16u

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
  pthread_cond_t cv;
  int destroyed;
  int free_on_cb_exit;
  size_t in_flight_callbacks;
  pthread_t callback_threads[NV_LINUX_MAX_CALLBACK_THREADS];
  size_t callback_thread_count;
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

static void cleanup_session_fds(NvWebAuthLinuxSession* sess) {
  close_fd_safe(&sess->listen_fd);
  close_fd_safe(&sess->wake_pipe[0]);
  close_fd_safe(&sess->wake_pipe[1]);
}

static void register_callback_thread_locked(NvWebAuthLinuxHost* host, pthread_t tid) {
  host->in_flight_callbacks += 1u;
  if (host->callback_thread_count < NV_LINUX_MAX_CALLBACK_THREADS) {
    host->callback_threads[host->callback_thread_count++] = tid;
  }
}

static void unregister_callback_thread_locked(NvWebAuthLinuxHost* host, pthread_t tid) {
  if (host->in_flight_callbacks > 0u) {
    host->in_flight_callbacks -= 1u;
  }
  for (size_t i = 0u; i < host->callback_thread_count; ++i) {
    if (pthread_equal(host->callback_threads[i], tid)) {
      host->callback_threads[i] = host->callback_threads[host->callback_thread_count - 1u];
      host->callback_thread_count -= 1u;
      break;
    }
  }
  pthread_cond_broadcast(&host->cv);
}

static size_t count_other_callbacks_locked(const NvWebAuthLinuxHost* host, pthread_t self) {
  size_t self_matches = 0u;
  for (size_t i = 0u; i < host->callback_thread_count; ++i) {
    if (pthread_equal(host->callback_threads[i], self)) {
      self_matches += 1u;
    }
  }
  return host->in_flight_callbacks > self_matches ? (host->in_flight_callbacks - self_matches) : 0u;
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
  /* Double-fork + execvp("xdg-open", ...) with zero shell interpolation and immediate parent reap
   * so no zombie process ever leaks when GIO is unavailable. */
  pid_t child = fork();
  if (child < 0) {
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }
  if (child == 0) {
    pid_t grand = fork();
    if (grand < 0) {
      _exit(127);
    }
    if (grand == 0) {
      char* argv[3];
      argv[0] = (char*)"xdg-open";
      argv[1] = (char*)uri;
      argv[2] = NULL;
      (void)execvp("xdg-open", argv);
      _exit(127);
    }
    _exit(0);
  }
  int status = 0;
  while (waitpid(child, &status, 0) < 0) {
    if (errno != EINTR) break;
  }
  if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) {
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }
  return NV_WEB_AUTH_LINUX_OK;
}

static void* loopback_worker(void* arg) {
  NvWebAuthLinuxSession* sess = (NvWebAuthLinuxSession*)arg;
  NvWebAuthLinuxHost* host = sess->host;

  int32_t final_status = NV_WEB_AUTH_LINUX_OK;
  uint8_t final_outcome = NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED;
  char* callback_url = NULL;
  size_t callback_url_len = 0u;
  unsigned rejected_count = 0u;

  char* req_buf = (char*)malloc((size_t)NV_MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES + 1u);
  if (req_buf == NULL) {
    final_status = NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
    goto finish;
  }

  for (;;) {
    if (rejected_count >= NV_WEB_AUTH_LOOPBACK_MAX_REJECTED_REQUESTS) {
      final_status = NV_WEB_AUTH_LINUX_IO_ERROR;
      break;
    }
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
    if (set_nonblocking_cloexec(client_fd) != 0) {
      (void)close(client_fd);
      rejected_count += 1u;
      continue;
    }
#ifdef SO_NOSIGPIPE
    {
      int nosigpipe = 1;
      (void)setsockopt(client_fd, SOL_SOCKET, SO_NOSIGPIPE, &nosigpipe, sizeof(nosigpipe));
    }
#endif

    int64_t deadline_ms = nv_linux_monotonic_ms() + NV_WEB_AUTH_LOOPBACK_CLIENT_TIMEOUT_MS;
    size_t total = 0u;
    int read_rc = nv_linux_read_client_headers(
        client_fd, sess->wake_pipe[0], req_buf, &total, deadline_ms);
    if (read_rc < 0) {
      (void)close(client_fd);
      final_status = NV_WEB_AUTH_LINUX_OK;
      final_outcome = NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED;
      break;
    }

    const char* target = NULL;
    size_t target_len = 0u;
    if (read_rc == 0 || !nv_web_auth_parse_http_get_target(req_buf, total, &target, &target_len)) {
      nv_linux_send_http_response(client_fd, sess->wake_pipe[0], 400, "Bad Request", "Bad Request",
                                  deadline_ms);
      (void)close(client_fd);
      rejected_count += 1u;
      continue;
    }
    if (target_len == 12u && memcmp(target, "/favicon.ico", 12u) == 0) {
      nv_linux_send_http_response(client_fd, sess->wake_pipe[0], 404, "Not Found", "Not Found",
                                  deadline_ms);
      (void)close(client_fd);
      rejected_count += 1u;
      continue;
    }

    int build_http = nv_web_auth_build_callback_url(
        sess->port, target, target_len, &callback_url, &callback_url_len);
    if (build_http == 500) {
      nv_linux_send_http_response(client_fd, sess->wake_pipe[0], 500, "Internal Server Error",
                                  "Internal Server Error", deadline_ms);
      (void)close(client_fd);
      final_status = NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
      break;
    }
    if (build_http != 200) {
      const char* reason = build_http == 414 ? "URI Too Long" : "Bad Request";
      nv_linux_send_http_response(client_fd, sess->wake_pipe[0], build_http, reason, reason,
                                  deadline_ms);
      (void)close(client_fd);
      rejected_count += 1u;
      continue;
    }

    nv_linux_send_http_response(client_fd, sess->wake_pipe[0], 200, "OK",
                                kNvWebAuthLoopbackSuccessHtml, deadline_ms);
    (void)close(client_fd);
    final_status = NV_WEB_AUTH_LINUX_OK;
    final_outcome = NV_WEB_AUTH_LINUX_OUTCOME_COMPLETED;
    break;
  }

finish:
  free(req_buf);
  close_fd_safe(&sess->listen_fd);
  close_fd_safe(&sess->wake_pipe[0]);

  nv_web_auth_linux_done_cb cb = NULL;
  void* cb_ctx = NULL;
  int should_detach = 0;
  pthread_t self = pthread_self();

  pthread_mutex_lock(&host->mu);
  if (host->active == sess) {
    /* Claim ownership: clear `host->active` BEFORE closing `wake_pipe[1]` so no concurrent
     * `_cancel()` / `_destroy()` can ever write to a closed/recycled descriptor. */
    host->active = NULL;
    close_fd_safe(&sess->wake_pipe[1]);
    cb = sess->on_done;
    cb_ctx = sess->ctx;
    sess->on_done = NULL;
    sess->ctx = NULL;
    should_detach = 1;
    if (cb != NULL) {
      register_callback_thread_locked(host, self);
    }
  }
  pthread_mutex_unlock(&host->mu);

  if (cb != NULL) {
    cb(cb_ctx, final_status, final_outcome,
       (const uint8_t*)callback_url, callback_url_len);

    int free_host_now = 0;
    pthread_mutex_lock(&host->mu);
    unregister_callback_thread_locked(host, self);
    if (host->free_on_cb_exit && host->in_flight_callbacks == 0u) {
      free_host_now = 1;
    }
    pthread_mutex_unlock(&host->mu);
    if (free_host_now) {
      pthread_cond_destroy(&host->cv);
      pthread_mutex_destroy(&host->mu);
      free(host);
    }
  }
  free(callback_url);

  if (should_detach) {
    (void)pthread_detach(self);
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
  if (pthread_cond_init(&host->cv, NULL) != 0) {
    pthread_mutex_destroy(&host->mu);
    free(host);
    return NULL;
  }
  return host;
}

void nv_web_auth_linux_destroy(NvWebAuthLinuxHost* host) {
  if (host == NULL) return;
  NvWebAuthLinuxSession* active = NULL;
  pthread_t self = pthread_self();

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

  nv_web_auth_linux_done_cb destroy_cb = NULL;
  void* destroy_ctx = NULL;
  if (active != NULL) {
    if (active->thread_started) {
      (void)pthread_join(active->thread, NULL);
    }
    destroy_cb = active->on_done;
    destroy_ctx = active->ctx;
    active->on_done = NULL;
    active->ctx = NULL;
    close_fd_safe(&active->listen_fd);
    close_fd_safe(&active->wake_pipe[0]);
    close_fd_safe(&active->wake_pipe[1]);
    free(active);
  }

  /* Wait for any already-running callback on another thread before freeing `host`. */
  int defer_free = 0;
  pthread_mutex_lock(&host->mu);
  while (count_other_callbacks_locked(host, self) > 0u) {
    pthread_cond_wait(&host->cv, &host->mu);
  }
  if (host->in_flight_callbacks > 0u) {
    /* Destroy called re-entrantly from inside an active callback on this thread. */
    host->free_on_cb_exit = 1;
    defer_free = 1;
  }
  pthread_mutex_unlock(&host->mu);

  /* Enforce exact-once `on_done` invariant so caller frees heap-allocated `ctx` on destroy. */
  if (destroy_cb != NULL) {
    destroy_cb(destroy_ctx, NV_WEB_AUTH_LINUX_CANCELLED, NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED,
               NULL, 0u);
  }

  if (!defer_free) {
    pthread_cond_destroy(&host->cv);
    pthread_mutex_destroy(&host->mu);
    free(host);
  }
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
  if (!nv_web_auth_is_http_scheme(callback_scheme, callback_scheme_len)) {
    /* Linux loopback core only receives RFC 8252 `http://127.0.0.1` callbacks. */
    return NV_WEB_AUTH_LINUX_UNSUPPORTED;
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
    cleanup_session_fds(sess);
    free(sess);
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }

  sess->listen_fd = socket(AF_INET, SOCK_STREAM, 0);
  if (sess->listen_fd < 0 || set_nonblocking_cloexec(sess->listen_fd) != 0) {
    cleanup_session_fds(sess);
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

  socklen_t addr_len = (socklen_t)sizeof(addr);
  if (bind(sess->listen_fd, (struct sockaddr*)&addr, sizeof(addr)) != 0 ||
      listen(sess->listen_fd, 4) != 0 ||
      getsockname(sess->listen_fd, (struct sockaddr*)&addr, &addr_len) != 0) {
    cleanup_session_fds(sess);
    free(sess);
    return NV_WEB_AUTH_LINUX_IO_ERROR;
  }
  sess->port = ntohs(addr.sin_port);

  char* launch_url = nv_web_auth_build_launch_url(url, url_len, sess->port);
  if (launch_url == NULL) {
    cleanup_session_fds(sess);
    free(sess);
    return NV_WEB_AUTH_LINUX_INTERNAL_ERROR;
  }

  nv_web_auth_linux_launcher_cb launcher = NULL;
  void* launcher_ctx = NULL;

  pthread_mutex_lock(&host->mu);
  if (host->destroyed || host->active != NULL) {
    int32_t err_rc = host->destroyed ? NV_WEB_AUTH_LINUX_CANCELLED : NV_WEB_AUTH_LINUX_INVALID_ARG;
    pthread_mutex_unlock(&host->mu);
    free(launch_url);
    cleanup_session_fds(sess);
    free(sess);
    return err_rc;
  }
  launcher = host->launcher;
  launcher_ctx = host->launcher_ctx;
  host->active = sess;

  if (pthread_create(&sess->thread, NULL, loopback_worker, sess) != 0) {
    host->active = NULL;
    pthread_mutex_unlock(&host->mu);
    free(launch_url);
    cleanup_session_fds(sess);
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
      cleanup_session_fds(sess);
      free(sess);
      return launch_rc;
    }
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
