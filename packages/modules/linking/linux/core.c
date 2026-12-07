#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif
#if defined(__APPLE__) && !defined(_DARWIN_C_SOURCE)
#define _DARWIN_C_SOURCE
#endif
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif
#include <nv/linking/linux/core.h>
#include "../cxx/include/nv/linking/url_validate_c.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(NV_LINKING_LINUX_HAS_GIO)
#include <gio/gio.h>
#endif

#if defined(__unix__) || defined(__APPLE__)
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/types.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
#endif

#if defined(NV_LINKING_LINUX_HAS_GIO)

static int nv_linux_is_sandboxed_portal(void) {
  if (g_file_test("/.flatpak-info", G_FILE_TEST_EXISTS) != FALSE) return 1;
  const char* p = g_getenv("GTK_USE_PORTAL");
  return (p != NULL && p[0] == '1') ? 1 : 0;
}

static int nv_linux_gio_has_scheme_handler(const uint8_t* scheme_ptr, size_t scheme_len) {
  char* scheme = (char*)malloc(scheme_len + 1u);
  if (scheme == NULL) return 0;
  memcpy(scheme, scheme_ptr, scheme_len);
  scheme[scheme_len] = '\0';
  GAppInfo* app = g_app_info_get_default_for_uri_scheme(scheme);
  free(scheme);
  if (app != NULL) {
    g_object_unref(app);
    return 1;
  }
  return 0;
}

int32_t nv_linking_linux_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  const uint8_t* valid = url + start;
  if (!nv_linux_is_sandboxed_portal() && !nv_linux_gio_has_scheme_handler(valid, colon)) {
    return NV_LINKING_LINUX_IO_ERROR;
  }
  char* uri = (char*)malloc(len + 1u);
  if (uri == NULL) return NV_LINKING_LINUX_INTERNAL_ERROR;
  memcpy(uri, valid, len);
  uri[len] = '\0';

  GError* err = NULL;
  gboolean ok = g_app_info_launch_default_for_uri(uri, NULL, &err);
  free(uri);
  if (ok == FALSE) {
    if (err != NULL) g_error_free(err);
    return NV_LINKING_LINUX_IO_ERROR;
  }
  return NV_LINKING_LINUX_OK;
}

int32_t nv_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  *out_can = nv_linux_gio_has_scheme_handler(url + start, colon) ? 1u : 0u;
  return NV_LINKING_LINUX_OK;
}

#elif defined(__unix__) || defined(__APPLE__)

static char* nv_linux_find_xdg_open(void) {
  const char* path_env = getenv("PATH");
  if (path_env == NULL || path_env[0] == '\0') return NULL;
  const char* cur = path_env;
  while (*cur != '\0') {
    const char* sep = strchr(cur, ':');
    size_t dir_len = sep != NULL ? (size_t)(sep - cur) : strlen(cur);
    if (dir_len > 0u) {
      size_t full_len = dir_len + 1u + 8u; /* "/xdg-open" */
      char* candidate = (char*)malloc(full_len + 1u);
      if (candidate == NULL) return NULL;
      memcpy(candidate, cur, dir_len);
      candidate[dir_len] = '/';
      memcpy(candidate + dir_len + 1u, "xdg-open", 9u);
      struct stat st;
      if (stat(candidate, &st) == 0 && S_ISREG(st.st_mode) && access(candidate, X_OK) == 0) {
        return candidate;
      }
      free(candidate);
    }
    if (sep == NULL) break;
    cur = sep + 1;
  }
  return NULL;
}

int32_t nv_linking_linux_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  char* xdg_open = nv_linux_find_xdg_open();
  if (xdg_open == NULL) return NV_LINKING_LINUX_UNSUPPORTED;

  char* uri = (char*)malloc(len + 1u);
  if (uri == NULL) {
    free(xdg_open);
    return NV_LINKING_LINUX_INTERNAL_ERROR;
  }
  memcpy(uri, url + start, len);
  uri[len] = '\0';

  pid_t pid = fork();
  if (pid < 0) {
    free(uri);
    free(xdg_open);
    return NV_LINKING_LINUX_IO_ERROR;
  }
  if (pid == 0) {
    char* const argv[] = {xdg_open, uri, NULL};
    execv(xdg_open, argv);
    _exit(127);
  }
  free(uri);
  free(xdg_open);
  int status = 0;
  while (waitpid(pid, &status, 0) < 0) {
    if (errno != EINTR) return NV_LINKING_LINUX_IO_ERROR;
  }
  return (WIFEXITED(status) && WEXITSTATUS(status) == 0)
             ? NV_LINKING_LINUX_OK
             : NV_LINKING_LINUX_IO_ERROR;
}

int32_t nv_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  char* xdg_open = nv_linux_find_xdg_open();
  if (xdg_open != NULL) {
    free(xdg_open);
    *out_can = 1u;
  }
  return NV_LINKING_LINUX_OK;
}

#else

int32_t nv_linking_linux_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  return NV_LINKING_LINUX_UNSUPPORTED;
}

int32_t nv_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  return NV_LINKING_LINUX_UNSUPPORTED;
}

#endif

#if defined(__unix__) || defined(__APPLE__)

struct NvLinkingLinuxUrlHook {
  int listen_fd;
  int wake_pipe[2];
  pthread_t thread;
  nv_linking_linux_bytes_cb on_url;
  void* ctx;
  char socket_path[sizeof(((struct sockaddr_un*)0)->sun_path)];
};

static int nv_linux_resolve_socket_path(const char* explicit_path, char* out, size_t out_cap) {
  if (out == NULL || out_cap < 2u) return 0;
  if (explicit_path != NULL && explicit_path[0] != '\0') {
    size_t n = strlen(explicit_path);
    if (n >= out_cap) return 0;
    memcpy(out, explicit_path, n + 1u);
    return 1;
  }
  const char* env_sock = getenv("NV_LINKING_SOCKET_PATH");
  if (env_sock != NULL && env_sock[0] != '\0') {
    size_t n = strlen(env_sock);
    if (n >= out_cap) return 0;
    memcpy(out, env_sock, n + 1u);
    return 1;
  }
  const char* base = getenv("XDG_RUNTIME_DIR");
  if (base == NULL || base[0] == '\0') base = "/tmp";
  int written = snprintf(out, out_cap, "%s/nv-linking-%lu.sock", base, (unsigned long)geteuid());
  return (written > 0 && (size_t)written < out_cap) ? 1 : 0;
}

static int nv_linux_fill_sockaddr(struct sockaddr_un* addr, const char* path) {
  memset(addr, 0, sizeof(*addr));
  addr->sun_family = AF_UNIX;
  size_t len = strlen(path);
  if (len == 0u || len >= sizeof(addr->sun_path)) return 0;
  memcpy(addr->sun_path, path, len + 1u);
  return 1;
}

static void nv_linux_set_nonblock_cloexec(int fd) {
  int flags = fcntl(fd, F_GETFL, 0);
  if (flags >= 0) (void)fcntl(fd, F_SETFL, flags | O_NONBLOCK);
  int fd_flags = fcntl(fd, F_GETFD, 0);
  if (fd_flags >= 0) (void)fcntl(fd, F_SETFD, fd_flags | FD_CLOEXEC);
}

static int nv_linux_peer_matches_uid(int client_fd) {
#if defined(__linux__)
  struct ucred cred;
  socklen_t len = (socklen_t)sizeof(cred);
  if (getsockopt(client_fd, SOL_SOCKET, SO_PEERCRED, &cred, &len) != 0) return 0;
  return cred.uid == geteuid();
#elif defined(__APPLE__) || defined(__FreeBSD__) || defined(__OpenBSD__) || defined(__NetBSD__)
  uid_t euid = (uid_t)-1;
  gid_t egid = (gid_t)-1;
  if (getpeereid(client_fd, &euid, &egid) != 0) return 0;
  return euid == geteuid();
#else
  (void)client_fd;
  return 1;
#endif
}

static void nv_linux_handle_client(NvLinkingLinuxUrlHook* hook, int client_fd) {
  if (!nv_linux_peer_matches_uid(client_fd)) return;
  struct timeval tv;
  tv.tv_sec = 0;
  tv.tv_usec = 500000;
  (void)setsockopt(client_fd, SOL_SOCKET, SO_RCVTIMEO, &tv, (socklen_t)sizeof(tv));

  uint8_t buf[NV_MAX_URL_BYTES + 2u];
  size_t total = 0u;
  while (total < sizeof(buf)) {
    ssize_t n = read(client_fd, buf + total, sizeof(buf) - total);
    if (n < 0) {
      if (errno == EINTR) continue;
      break;
    }
    if (n == 0) break;
    total += (size_t)n;
    if (memchr(buf, '\n', total) != NULL) break;
  }
  while (total > 0u && (buf[total - 1u] == '\n' || buf[total - 1u] == '\r')) {
    total -= 1u;
  }
  size_t start = 0u;
  size_t len = 0u;
  if (nv_linking_c_validate_url(buf, total, 0u, &start, &len, NULL) && hook->on_url != NULL) {
    hook->on_url(hook->ctx, buf + start, len);
  }
}

static void* nv_linux_inbound_thread(void* arg) {
  NvLinkingLinuxUrlHook* hook = (NvLinkingLinuxUrlHook*)arg;
  struct pollfd fds[2];
  fds[0].fd = hook->listen_fd;
  fds[0].events = POLLIN;
  fds[1].fd = hook->wake_pipe[0];
  fds[1].events = POLLIN;

  for (;;) {
    fds[0].revents = 0;
    fds[1].revents = 0;
    int rc = poll(fds, 2, -1);
    if (rc < 0) {
      if (errno == EINTR) continue;
      break;
    }
    if ((fds[1].revents & (POLLIN | POLLHUP | POLLERR)) != 0) break;
    if ((fds[0].revents & POLLIN) != 0) {
      for (;;) {
        int client_fd = accept(hook->listen_fd, NULL, NULL);
        if (client_fd < 0) {
          if (errno == EINTR) continue;
          break;
        }
        nv_linux_handle_client(hook, client_fd);
        (void)close(client_fd);
      }
    }
  }
  return NULL;
}

static int nv_linux_socket_is_active(const struct sockaddr_un* addr) {
  int probe = socket(AF_UNIX, SOCK_STREAM, 0);
  if (probe < 0) return 0;
  nv_linux_set_nonblock_cloexec(probe);
  int rc = connect(probe, (const struct sockaddr*)addr, (socklen_t)sizeof(*addr));
  int err = errno;
  (void)close(probe);
  return (rc == 0 || err == EINPROGRESS) ? 1 : 0;
}

NvLinkingLinuxUrlHook* nv_linking_linux_install_inbound_hook(
    const char* socket_path,
    nv_linking_linux_bytes_cb on_url,
    void* ctx) {
  if (on_url == NULL) return NULL;
  NvLinkingLinuxUrlHook* hook = (NvLinkingLinuxUrlHook*)calloc(1u, sizeof(*hook));
  if (hook == NULL) return NULL;
  hook->listen_fd = -1;
  hook->wake_pipe[0] = -1;
  hook->wake_pipe[1] = -1;
  hook->on_url = on_url;
  hook->ctx = ctx;

  if (!nv_linux_resolve_socket_path(socket_path, hook->socket_path, sizeof(hook->socket_path))) {
    free(hook);
    return NULL;
  }
  struct sockaddr_un addr;
  if (!nv_linux_fill_sockaddr(&addr, hook->socket_path)) {
    free(hook);
    return NULL;
  }
  if (nv_linux_socket_is_active(&addr)) {
    free(hook);
    return NULL;
  }
  (void)unlink(hook->socket_path);

  hook->listen_fd = socket(AF_UNIX, SOCK_STREAM, 0);
  if (hook->listen_fd < 0) {
    free(hook);
    return NULL;
  }
  nv_linux_set_nonblock_cloexec(hook->listen_fd);
  if (bind(hook->listen_fd, (const struct sockaddr*)&addr, (socklen_t)sizeof(addr)) != 0 ||
      chmod(hook->socket_path, 0600) != 0 ||
      listen(hook->listen_fd, 16) != 0) {
    (void)close(hook->listen_fd);
    (void)unlink(hook->socket_path);
    free(hook);
    return NULL;
  }
  if (pipe(hook->wake_pipe) != 0) {
    (void)close(hook->listen_fd);
    (void)unlink(hook->socket_path);
    free(hook);
    return NULL;
  }
  nv_linux_set_nonblock_cloexec(hook->wake_pipe[0]);
  nv_linux_set_nonblock_cloexec(hook->wake_pipe[1]);

  if (pthread_create(&hook->thread, NULL, nv_linux_inbound_thread, hook) != 0) {
    (void)close(hook->wake_pipe[0]);
    (void)close(hook->wake_pipe[1]);
    (void)close(hook->listen_fd);
    (void)unlink(hook->socket_path);
    free(hook);
    return NULL;
  }
  return hook;
}

void nv_linking_linux_uninstall_inbound_hook(NvLinkingLinuxUrlHook* hook) {
  if (hook == NULL) return;
  uint8_t wake = 1u;
  ssize_t ignored = write(hook->wake_pipe[1], &wake, 1u);
  (void)ignored;
  (void)pthread_join(hook->thread, NULL);
  (void)close(hook->wake_pipe[0]);
  (void)close(hook->wake_pipe[1]);
  (void)close(hook->listen_fd);
  (void)unlink(hook->socket_path);
  free(hook);
}

static int nv_linux_send_all(int fd, const uint8_t* data, size_t len) {
  size_t off = 0u;
  while (off < len) {
#if defined(MSG_NOSIGNAL)
    ssize_t n = send(fd, data + off, len - off, MSG_NOSIGNAL);
#else
    ssize_t n = send(fd, data + off, len - off, 0);
#endif
    if (n < 0) {
      if (errno == EINTR) continue;
      return 0;
    }
    if (n == 0) return 0;
    off += (size_t)n;
  }
  return 1;
}

int32_t nv_linking_linux_forward_url(
    const char* socket_path,
    const uint8_t* url,
    size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, NULL)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  char resolved[sizeof(((struct sockaddr_un*)0)->sun_path)];
  if (!nv_linux_resolve_socket_path(socket_path, resolved, sizeof(resolved))) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  struct sockaddr_un addr;
  if (!nv_linux_fill_sockaddr(&addr, resolved)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  int fd = socket(AF_UNIX, SOCK_STREAM, 0);
  if (fd < 0) return NV_LINKING_LINUX_IO_ERROR;
#if defined(SO_NOSIGPIPE)
  int nosig = 1;
  (void)setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &nosig, (socklen_t)sizeof(nosig));
#endif
  struct timeval tv;
  tv.tv_sec = 1;
  tv.tv_usec = 0;
  (void)setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, (socklen_t)sizeof(tv));

  if (connect(fd, (const struct sockaddr*)&addr, (socklen_t)sizeof(addr)) != 0) {
    int err = errno;
    (void)close(fd);
    return (err == ENOENT || err == ECONNREFUSED)
               ? NV_LINKING_LINUX_NOT_FOUND
               : NV_LINKING_LINUX_IO_ERROR;
  }
  uint8_t nl = '\n';
  int ok = nv_linux_send_all(fd, url + start, len) && nv_linux_send_all(fd, &nl, 1u);
  (void)close(fd);
  return ok ? NV_LINKING_LINUX_OK : NV_LINKING_LINUX_IO_ERROR;
}

#else

NvLinkingLinuxUrlHook* nv_linking_linux_install_inbound_hook(
    const char* socket_path,
    nv_linking_linux_bytes_cb on_url,
    void* ctx) {
  (void)socket_path;
  (void)on_url;
  (void)ctx;
  return NULL;
}

void nv_linking_linux_uninstall_inbound_hook(NvLinkingLinuxUrlHook* hook) {
  (void)hook;
}

int32_t nv_linking_linux_forward_url(
    const char* socket_path,
    const uint8_t* url,
    size_t url_len) {
  (void)socket_path;
  size_t start = 0u, len = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, NULL)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  return NV_LINKING_LINUX_UNSUPPORTED;
}

#endif
