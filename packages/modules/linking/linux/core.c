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

static int nv_linux_validate_outgoing(
    const uint8_t* url, size_t url_len, uint8_t deny_blocked, size_t* start, size_t* len, size_t* colon) {
  return nv_linking_c_validate_outgoing_url(url, url_len, 0u, deny_blocked, start, len, colon) ==
         NV_LINKING_URL_OK;
}

#if defined(NV_LINKING_LINUX_HAS_GIO)
#include <gio/gio.h>
#endif

#if defined(__unix__) || defined(__APPLE__)
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/types.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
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
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nv_linux_validate_outgoing(url, url_len, 1u, &start, &len, &colon)) return NV_LINKING_LINUX_INVALID_ARG;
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

int32_t nv_linking_linux_can_open_url(const uint8_t* url, size_t url_len, uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nv_linux_validate_outgoing(url, url_len, 0u, &start, &len, &colon)) return NV_LINKING_LINUX_INVALID_ARG;
  if (!nv_linux_validate_outgoing(url, url_len, 1u, &start, &len, &colon)) return NV_LINKING_LINUX_OK;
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
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nv_linux_validate_outgoing(url, url_len, 1u, &start, &len, &colon)) return NV_LINKING_LINUX_INVALID_ARG;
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

int32_t nv_linking_linux_can_open_url(const uint8_t* url, size_t url_len, uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nv_linux_validate_outgoing(url, url_len, 0u, &start, &len, &colon)) return NV_LINKING_LINUX_INVALID_ARG;
  if (!nv_linux_validate_outgoing(url, url_len, 1u, &start, &len, &colon)) return NV_LINKING_LINUX_OK;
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
  if (!nv_linux_validate_outgoing(url, url_len, 1u, &start, &len, &colon)) return NV_LINKING_LINUX_INVALID_ARG;
  return NV_LINKING_LINUX_UNSUPPORTED;
}

int32_t nv_linking_linux_can_open_url(const uint8_t* url, size_t url_len, uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nv_linux_validate_outgoing(url, url_len, 0u, &start, &len, &colon)) return NV_LINKING_LINUX_INVALID_ARG;
  if (!nv_linux_validate_outgoing(url, url_len, 1u, &start, &len, &colon)) return NV_LINKING_LINUX_OK;
  return NV_LINKING_LINUX_UNSUPPORTED;
}

#endif

#if defined(__unix__) || defined(__APPLE__)

struct NvLinkingLinuxUrlHook {
  int listen_fd;
  int lock_fd;
  int wake_pipe[2];
  int bound_ok;
  dev_t sock_dev;
  ino_t sock_ino;
  pthread_t thread;
  nv_linking_linux_bytes_cb on_url;
  void* ctx;
  char socket_path[sizeof(((struct sockaddr_un*)0)->sun_path)];
};

static int nv_linux_verify_owner_dir(const char* path, int require_exact_0700) {
  struct stat st;
  if (lstat(path, &st) != 0) return 0;
  if (!S_ISDIR(st.st_mode) || st.st_uid != geteuid()) return 0;
  return require_exact_0700 ? ((st.st_mode & 0777) == 0700) : ((st.st_mode & 0077) == 0);
}

static int nv_linux_runtime_dir(char* out, size_t out_cap, int create_if_missing) {
  const char* xdg = getenv("XDG_RUNTIME_DIR");
  int written = 0;
  if (xdg != NULL && xdg[0] == '/' && nv_linux_verify_owner_dir(xdg, 0)) {
    written = snprintf(out, out_cap, "%s/nv-linking", xdg);
  } else {
    written = snprintf(out, out_cap, "/tmp/nv-linking-%lu", (unsigned long)geteuid());
  }
  if (written <= 0 || (size_t)written >= out_cap) return 0;
  if (create_if_missing) {
    if (mkdir(out, 0700) != 0 && errno != EEXIST) return 0;
  }
  return nv_linux_verify_owner_dir(out, 1);
}

static void nv_linux_sanitize_channel(const char* raw, char* out, size_t out_cap) {
  size_t w = 0u;
  for (size_t i = 0u; raw != NULL && raw[i] != '\0' && w + 1u < out_cap; ++i) {
    unsigned char c = (unsigned char)raw[i];
    if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') ||
        c == '.' || c == '_' || c == '-') {
      out[w++] = (char)c;
    } else {
      out[w++] = '_';
    }
  }
  if (w == 0u || (w == 1u && out[0] == '.') || (w == 2u && out[0] == '.' && out[1] == '.')) {
    const char* def = "default";
    size_t n = strlen(def);
    if (n >= out_cap) n = out_cap - 1u;
    memcpy(out, def, n);
    w = n;
  }
  out[w] = '\0';
}

static int nv_linux_resolve_socket_path(
    const char* channel_or_path,
    int create_dir,
    char* out,
    size_t out_cap) {
  if (out == NULL || out_cap < 2u) return 0;
  const char* src = channel_or_path;
  if (src == NULL || src[0] == '\0') {
    src = getenv("NV_LINKING_SOCKET_PATH");
  }
  if (src != NULL && strchr(src, '/') != NULL) {
    size_t n = strlen(src);
    if (n == 0u || n >= out_cap) return 0;
    memcpy(out, src, n + 1u);
    return 1;
  }
  char dir[96];
  if (!nv_linux_runtime_dir(dir, sizeof(dir), create_dir)) return 0;
  char chan[49];
  nv_linux_sanitize_channel(src, chan, sizeof(chan));
  int written = snprintf(out, out_cap, "%s/%s.sock", dir, chan);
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

static void nv_linux_set_cloexec(int fd) {
  int fd_flags = fcntl(fd, F_GETFD, 0);
  if (fd_flags >= 0) (void)fcntl(fd, F_SETFD, fd_flags | FD_CLOEXEC);
}

static void nv_linux_set_nonblock_cloexec(int fd) {
  int flags = fcntl(fd, F_GETFL, 0);
  if (flags >= 0) (void)fcntl(fd, F_SETFL, flags | O_NONBLOCK);
  nv_linux_set_cloexec(fd);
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
  return 0;
#endif
}

static int64_t nv_linux_mono_ms(void) {
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
  return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000L);
}

static int nv_linux_handle_client(NvLinkingLinuxUrlHook* hook, int client_fd) {
  if (!nv_linux_peer_matches_uid(client_fd)) return 0;
  uint8_t buf[NV_MAX_URL_BYTES + 256u];
  size_t total = 0u;
  int saw_end = 0;
  int64_t deadline = nv_linux_mono_ms() + 500;

  while (total < sizeof(buf)) {
    int64_t rem = deadline - nv_linux_mono_ms();
    if (rem <= 0) return 0;
    struct pollfd pfds[2];
    pfds[0].fd = client_fd;
    pfds[0].events = POLLIN;
    pfds[0].revents = 0;
    pfds[1].fd = hook->wake_pipe[0];
    pfds[1].events = POLLIN;
    pfds[1].revents = 0;
    int rc = poll(pfds, 2, (int)rem);
    if (rc < 0) {
      if (errno == EINTR) continue;
      return 0;
    }
    if (rc == 0) return 0;
    if ((pfds[1].revents & (POLLIN | POLLHUP | POLLERR)) != 0) return 1;
    if ((pfds[0].revents & (POLLIN | POLLHUP | POLLERR)) != 0) {
      ssize_t n = read(client_fd, buf + total, sizeof(buf) - total);
      if (n < 0) {
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) continue;
        return 0;
      }
      if (n == 0) {
        saw_end = 1;
        break;
      }
      total += (size_t)n;
      uint8_t* nl = (uint8_t*)memchr(buf, '\n', total);
      if (nl != NULL) {
        total = (size_t)(nl - buf);
        saw_end = 1;
        break;
      }
    }
  }
  if (!saw_end) return 0;
  while (total > 0u && (buf[total - 1u] == '\n' || buf[total - 1u] == '\r')) {
    total -= 1u;
  }
  size_t start = 0u;
  size_t len = 0u;
  if (nv_linking_c_validate_url(buf, total, 0u, &start, &len, NULL) && hook->on_url != NULL) {
    hook->on_url(hook->ctx, buf + start, len);
  }
  return 0;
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
#if defined(__linux__)
        int client_fd = accept4(hook->listen_fd, NULL, NULL, SOCK_NONBLOCK | SOCK_CLOEXEC);
#else
        int client_fd = accept(hook->listen_fd, NULL, NULL);
#endif
        if (client_fd < 0) {
          if (errno == EINTR) continue;
          break;
        }
#if !defined(__linux__)
        nv_linux_set_nonblock_cloexec(client_fd);
#endif
        int stop = nv_linux_handle_client(hook, client_fd);
        (void)close(client_fd);
        if (stop) return NULL;
      }
    }
  }
  return NULL;
}

static int nv_linux_acquire_lock(const char* sock_path) {
  char lock_path[sizeof(((struct sockaddr_un*)0)->sun_path) + 8u];
  int written = snprintf(lock_path, sizeof(lock_path), "%s.lock", sock_path);
  if (written <= 0 || (size_t)written >= sizeof(lock_path)) return -1;
  int fd = open(lock_path, O_CREAT | O_RDWR | O_CLOEXEC | O_NOFOLLOW, 0600);
  if (fd < 0) return -1;
  struct stat st;
  if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_uid != geteuid()) {
    (void)close(fd);
    return -1;
  }
  if (flock(fd, LOCK_EX | LOCK_NB) != 0) {
    (void)close(fd);
    return -1;
  }
  return fd;
}

static void nv_linux_unlink_if_owned(const NvLinkingLinuxUrlHook* hook) {
  if (!hook->bound_ok) return;
  struct stat st;
  if (lstat(hook->socket_path, &st) == 0 && S_ISSOCK(st.st_mode) &&
      st.st_dev == hook->sock_dev && st.st_ino == hook->sock_ino) {
    (void)unlink(hook->socket_path);
  }
}

static void nv_linux_cleanup_partial(NvLinkingLinuxUrlHook* hook) {
  if (hook->wake_pipe[0] >= 0) (void)close(hook->wake_pipe[0]);
  if (hook->wake_pipe[1] >= 0) (void)close(hook->wake_pipe[1]);
  if (hook->listen_fd >= 0) (void)close(hook->listen_fd);
  nv_linux_unlink_if_owned(hook);
  if (hook->lock_fd >= 0) (void)close(hook->lock_fd);
  free(hook);
}

NvLinkingLinuxUrlHook* nv_linking_linux_install_inbound_hook(
    const char* channel_or_path,
    nv_linking_linux_bytes_cb on_url,
    void* ctx) {
  if (on_url == NULL) return NULL;
  NvLinkingLinuxUrlHook* hook = (NvLinkingLinuxUrlHook*)calloc(1u, sizeof(*hook));
  if (hook == NULL) return NULL;
  hook->listen_fd = -1;
  hook->lock_fd = -1;
  hook->wake_pipe[0] = -1;
  hook->wake_pipe[1] = -1;
  hook->on_url = on_url;
  hook->ctx = ctx;

  if (!nv_linux_resolve_socket_path(channel_or_path, 1, hook->socket_path, sizeof(hook->socket_path))) {
    free(hook);
    return NULL;
  }
  struct sockaddr_un addr;
  if (!nv_linux_fill_sockaddr(&addr, hook->socket_path)) {
    free(hook);
    return NULL;
  }
  hook->lock_fd = nv_linux_acquire_lock(hook->socket_path);
  if (hook->lock_fd < 0) {
    free(hook);
    return NULL;
  }

  /* Holding the exclusive flock: any existing socket inode at this path is stale. */
  struct stat existing;
  if (lstat(hook->socket_path, &existing) == 0) {
    if (!S_ISSOCK(existing.st_mode) || unlink(hook->socket_path) != 0) {
      nv_linux_cleanup_partial(hook);
      return NULL;
    }
  }

  hook->listen_fd = socket(AF_UNIX, SOCK_STREAM, 0);
  if (hook->listen_fd < 0) {
    nv_linux_cleanup_partial(hook);
    return NULL;
  }
  nv_linux_set_nonblock_cloexec(hook->listen_fd);
  (void)fchmod(hook->listen_fd, 0600);
  if (bind(hook->listen_fd, (const struct sockaddr*)&addr, (socklen_t)sizeof(addr)) != 0) {
    nv_linux_cleanup_partial(hook);
    return NULL;
  }
  struct stat bound_st;
  if (lstat(hook->socket_path, &bound_st) != 0 || !S_ISSOCK(bound_st.st_mode)) {
    nv_linux_cleanup_partial(hook);
    return NULL;
  }
  hook->sock_dev = bound_st.st_dev;
  hook->sock_ino = bound_st.st_ino;
  hook->bound_ok = 1;

  if (listen(hook->listen_fd, 16) != 0 || pipe(hook->wake_pipe) != 0) {
    nv_linux_cleanup_partial(hook);
    return NULL;
  }
  nv_linux_set_nonblock_cloexec(hook->wake_pipe[0]);
  nv_linux_set_nonblock_cloexec(hook->wake_pipe[1]);

  if (pthread_create(&hook->thread, NULL, nv_linux_inbound_thread, hook) != 0) {
    nv_linux_cleanup_partial(hook);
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
  nv_linux_unlink_if_owned(hook);
  (void)close(hook->lock_fd);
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
    const char* channel_or_path,
    const uint8_t* url,
    size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, NULL)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  char resolved[sizeof(((struct sockaddr_un*)0)->sun_path)];
  if (!nv_linux_resolve_socket_path(channel_or_path, 0, resolved, sizeof(resolved))) {
    return NV_LINKING_LINUX_NOT_FOUND;
  }
  struct sockaddr_un addr;
  if (!nv_linux_fill_sockaddr(&addr, resolved)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  int fd = socket(AF_UNIX, SOCK_STREAM, 0);
  if (fd < 0) return NV_LINKING_LINUX_IO_ERROR;
  nv_linux_set_cloexec(fd);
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
  if (!nv_linux_peer_matches_uid(fd)) {
    (void)close(fd);
    return NV_LINKING_LINUX_IO_ERROR;
  }
  uint8_t nl = '\n';
  int ok = nv_linux_send_all(fd, url + start, len) && nv_linux_send_all(fd, &nl, 1u);
  (void)close(fd);
  return ok ? NV_LINKING_LINUX_OK : NV_LINKING_LINUX_IO_ERROR;
}

#else

NvLinkingLinuxUrlHook* nv_linking_linux_install_inbound_hook(
    const char* channel_or_path,
    nv_linking_linux_bytes_cb on_url,
    void* ctx) {
  (void)channel_or_path;
  (void)on_url;
  (void)ctx;
  return NULL;
}

void nv_linking_linux_uninstall_inbound_hook(NvLinkingLinuxUrlHook* hook) {
  (void)hook;
}

int32_t nv_linking_linux_forward_url(
    const char* channel_or_path,
    const uint8_t* url,
    size_t url_len) {
  (void)channel_or_path;
  size_t start = 0u, len = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, NULL)) {
    return NV_LINKING_LINUX_INVALID_ARG;
  }
  return NV_LINKING_LINUX_UNSUPPORTED;
}

#endif
