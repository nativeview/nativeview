#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/share/linux/core.h>
#include <nv/share/validation.h>

#include <stdlib.h>
#include <string.h>

#if defined(NV_SHARE_LINUX_HAS_GIO)
#include <gio/gio.h>
#include <gio/gunixfdlist.h>
#endif

#if defined(__unix__) || defined(__APPLE__)
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#endif

struct NvShareLinuxHost {
  int initialized;
};

static void nv_share_linux_set_activity(NvShareLinuxResult* out_res, const char* name) {
  if (out_res == NULL) return;
  out_res->activity_type_len = 0u;
  if (name == NULL) return;
  size_t len = strlen(name);
  if (len > (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES) {
    len = (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES;
  }
  memcpy(out_res->activity_type, name, len);
  out_res->activity_type_len = len;
}

static char* nv_share_linux_dup_str(const uint8_t* bytes, size_t len) {
  if (bytes == NULL || len == 0u) return NULL;
  char* out = (char*)malloc(len + 1u);
  if (out == NULL) return NULL;
  memcpy(out, bytes, len);
  out[len] = '\0';
  return out;
}

#if defined(__unix__) || defined(__APPLE__)

static int nv_share_linux_has_display(void) {
  const char* wayland = getenv("WAYLAND_DISPLAY");
  if (wayland != NULL && wayland[0] != '\0') return 1;
  const char* x11 = getenv("DISPLAY");
  if (x11 != NULL && x11[0] != '\0') return 1;
  return 0;
}

static char* nv_share_linux_find_executable(const char* name) {
  const char* path_env = getenv("PATH");
  if (path_env == NULL || path_env[0] == '\0' || name == NULL || name[0] == '\0') return NULL;
  const size_t name_len = strlen(name);
  const char* cur = path_env;
  while (*cur != '\0') {
    const char* sep = strchr(cur, ':');
    size_t dir_len = sep != NULL ? (size_t)(sep - cur) : strlen(cur);
    if (dir_len > 0u) {
      size_t full_len = dir_len + 1u + name_len;
      char* candidate = (char*)malloc(full_len + 1u);
      if (candidate == NULL) return NULL;
      memcpy(candidate, cur, dir_len);
      candidate[dir_len] = '/';
      memcpy(candidate + dir_len + 1u, name, name_len + 1u);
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

static int nv_share_linux_spawn_and_wait(char* const argv[]) {
  pid_t pid = fork();
  if (pid < 0) return -1;
  if (pid == 0) {
    execv(argv[0], argv);
    _exit(127);
  }
  int status = 0;
  while (waitpid(pid, &status, 0) < 0) {
    if (errno != EINTR) return -1;
  }
  return (WIFEXITED(status) && WEXITSTATUS(status) == 0) ? 0 : -1;
}

#endif

#if defined(NV_SHARE_LINUX_HAS_GIO)

static int nv_share_linux_try_portal_open_uri(const char* uri) {
  if (uri == NULL || uri[0] == '\0') return 0;
  GError* err = NULL;
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (bus == NULL) {
    if (err != NULL) g_error_free(err);
    return 0;
  }
  GVariantBuilder opts;
  g_variant_builder_init(&opts, G_VARIANT_TYPE_VARDICT);
  g_variant_builder_add(&opts, "{sv}", "ask", g_variant_new_boolean(TRUE));
  GVariant* params = g_variant_new("(ssa{sv})", "", uri, &opts);
  GVariant* reply = g_dbus_connection_call_sync(
      bus,
      "org.freedesktop.portal.Desktop",
      "/org/freedesktop/portal/desktop",
      "org.freedesktop.portal.OpenURI",
      "OpenURI",
      params,
      G_VARIANT_TYPE("(o)"),
      G_DBUS_CALL_FLAGS_NONE,
      3000,
      NULL,
      &err);
  g_object_unref(bus);
  if (reply != NULL) {
    g_variant_unref(reply);
    return 1;
  }
  if (err != NULL) g_error_free(err);
  return 0;
}

static int nv_share_linux_try_portal_open_file(const char* file_path) {
  if (file_path == NULL || file_path[0] == '\0') return 0;
  const char* local_path = file_path;
  if (strncmp(file_path, "file://", 7u) == 0) {
    local_path = file_path + 7u;
  }
  int fd = open(local_path, O_RDONLY | O_CLOEXEC);
  if (fd < 0) return 0;

  GError* err = NULL;
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (bus == NULL) {
    if (err != NULL) g_error_free(err);
    (void)close(fd);
    return 0;
  }
  GUnixFDList* fd_list = g_unix_fd_list_new();
  int handle_idx = g_unix_fd_list_append(fd_list, fd, &err);
  (void)close(fd);
  if (handle_idx < 0) {
    if (err != NULL) g_error_free(err);
    g_object_unref(fd_list);
    g_object_unref(bus);
    return 0;
  }
  GVariantBuilder opts;
  g_variant_builder_init(&opts, G_VARIANT_TYPE_VARDICT);
  g_variant_builder_add(&opts, "{sv}", "ask", g_variant_new_boolean(TRUE));
  GVariant* params = g_variant_new("(sha{sv})", "", (gint32)handle_idx, &opts);
  GVariant* reply = g_dbus_connection_call_with_unix_fd_list_sync(
      bus,
      "org.freedesktop.portal.Desktop",
      "/org/freedesktop/portal/desktop",
      "org.freedesktop.portal.OpenURI",
      "OpenFile",
      params,
      G_VARIANT_TYPE("(o)"),
      G_DBUS_CALL_FLAGS_NONE,
      3000,
      fd_list,
      NULL,
      NULL,
      &err);
  g_object_unref(fd_list);
  g_object_unref(bus);
  if (reply != NULL) {
    g_variant_unref(reply);
    return 1;
  }
  if (err != NULL) g_error_free(err);
  return 0;
}

#endif

NvShareLinuxHost* nv_share_linux_create(void) {
  NvShareLinuxHost* host = (NvShareLinuxHost*)calloc(1u, sizeof(*host));
  if (host != NULL) {
    host->initialized = 1;
  }
  return host;
}

void nv_share_linux_destroy(NvShareLinuxHost* host) {
  free(host);
}

int32_t nv_share_linux_can_share(NvShareLinuxHost* host, uint8_t* out_can) {
  if (out_can == NULL) return NV_SHARE_LINUX_INVALID_ARG;
  *out_can = 0u;
  if (host == NULL) return NV_SHARE_LINUX_OK;

#if defined(__unix__) || defined(__APPLE__)
  if (!nv_share_linux_has_display()) {
    return NV_SHARE_LINUX_OK;
  }
#if defined(NV_SHARE_LINUX_HAS_GIO)
  GError* err = NULL;
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (bus != NULL) {
    g_object_unref(bus);
    *out_can = 1u;
    return NV_SHARE_LINUX_OK;
  }
  if (err != NULL) g_error_free(err);
#endif
  char* exe = nv_share_linux_find_executable("xdg-email");
  if (exe == NULL) exe = nv_share_linux_find_executable("xdg-open");
  if (exe != NULL) {
    free(exe);
    *out_can = 1u;
  }
#endif
  return NV_SHARE_LINUX_OK;
}

int32_t nv_share_linux_share(
    NvShareLinuxHost* host,
    const NvShareLinuxPayload* payload,
    NvShareLinuxResult* out_res) {
  if (out_res == NULL || payload == NULL) return NV_SHARE_LINUX_INVALID_ARG;
  memset(out_res, 0, sizeof(*out_res));
  out_res->outcome = NV_SHARE_LINUX_OUTCOME_DISMISSED;

  const int has_url_field = (payload->url != NULL) ? 1 : 0;
  if (!nv_share_validate_raw_payload(
          payload->title, payload->title_len,
          payload->text, payload->text_len,
          payload->url, payload->url_len, has_url_field,
          payload->subject, payload->subject_len,
          payload->file_ptrs, payload->file_lens, payload->file_count)) {
    return NV_SHARE_LINUX_INVALID_ARG;
  }
  if (host == NULL) return NV_SHARE_LINUX_UNSUPPORTED;

#if defined(__unix__) || defined(__APPLE__)
  if (!nv_share_linux_has_display()) {
    return NV_SHARE_LINUX_UNSUPPORTED;
  }

  char* url_str = nv_share_linux_dup_str(payload->url, payload->url_len);
  char* text_str = nv_share_linux_dup_str(payload->text, payload->text_len);
  char* subject_str = nv_share_linux_dup_str(payload->subject, payload->subject_len);
  if (subject_str == NULL) {
    subject_str = nv_share_linux_dup_str(payload->title, payload->title_len);
  }

  char* first_file = NULL;
  if (payload->file_count > 0u) {
    first_file = nv_share_linux_dup_str(payload->file_ptrs[0], payload->file_lens[0]);
  }

#if defined(NV_SHARE_LINUX_HAS_GIO)
  if (first_file != NULL && payload->file_count == 1u && text_str == NULL && url_str == NULL) {
    if (nv_share_linux_try_portal_open_file(first_file)) {
      out_res->outcome = NV_SHARE_LINUX_OUTCOME_COMPLETED;
      nv_share_linux_set_activity(out_res, "org.freedesktop.portal.OpenURI");
      free(first_file);
      free(subject_str);
      return NV_SHARE_LINUX_OK;
    }
  }
  if (url_str != NULL && text_str == NULL && payload->file_count == 0u) {
    if (nv_share_linux_try_portal_open_uri(url_str)) {
      out_res->outcome = NV_SHARE_LINUX_OUTCOME_COMPLETED;
      nv_share_linux_set_activity(out_res, "org.freedesktop.portal.OpenURI");
      free(url_str);
      free(subject_str);
      return NV_SHARE_LINUX_OK;
    }
  }
#endif

  /* Combine text + url when sharing via `xdg-email` so both arrive intact in the composer. */
  char* body_str = NULL;
  if (text_str != NULL && url_str != NULL) {
    size_t tlen = strlen(text_str);
    size_t ulen = strlen(url_str);
    body_str = (char*)malloc(tlen + 1u + ulen + 1u);
    if (body_str != NULL) {
      memcpy(body_str, text_str, tlen);
      body_str[tlen] = '\n';
      memcpy(body_str + tlen + 1u, url_str, ulen + 1u);
    }
  } else if (text_str != NULL) {
    body_str = nv_share_linux_dup_str((const uint8_t*)text_str, strlen(text_str));
  } else if (url_str != NULL) {
    body_str = nv_share_linux_dup_str((const uint8_t*)url_str, strlen(url_str));
  }

  int rc = NV_SHARE_LINUX_UNSUPPORTED;
  char* xdg_email = nv_share_linux_find_executable("xdg-email");
  if (xdg_email != NULL) {
    char* argv[8 + (NV_MAX_SHARE_FILE_PATHS * 2u)];
    size_t argc = 0u;
    argv[argc++] = xdg_email;
    if (subject_str != NULL && subject_str[0] != '\0') {
      argv[argc++] = (char*)"--subject";
      argv[argc++] = subject_str;
    }
    if (body_str != NULL && body_str[0] != '\0') {
      argv[argc++] = (char*)"--body";
      argv[argc++] = body_str;
    }
    char* owned_files[NV_MAX_SHARE_FILE_PATHS];
    size_t owned_count = 0u;
    for (size_t i = 0u; i < payload->file_count && i < (size_t)NV_MAX_SHARE_FILE_PATHS; ++i) {
      char* fp = nv_share_linux_dup_str(payload->file_ptrs[i], payload->file_lens[i]);
      if (fp != NULL) {
        owned_files[owned_count++] = fp;
        argv[argc++] = (char*)"--attach";
        argv[argc++] = fp;
      }
    }
    argv[argc++] = (char*)"mailto:";
    argv[argc] = NULL;

    int spawn_ok = nv_share_linux_spawn_and_wait(argv);
    for (size_t i = 0u; i < owned_count; ++i) {
      free(owned_files[i]);
    }
    free(xdg_email);
    if (spawn_ok == 0) {
      out_res->outcome = NV_SHARE_LINUX_OUTCOME_COMPLETED;
      nv_share_linux_set_activity(out_res, "xdg-email");
      rc = NV_SHARE_LINUX_OK;
    } else {
      rc = NV_SHARE_LINUX_IO_ERROR;
    }
  } else {
    char* xdg_open = nv_share_linux_find_executable("xdg-open");
    const char* target = url_str != NULL ? url_str : first_file;
    if (xdg_open != NULL && target != NULL) {
      char* argv[3];
      argv[0] = xdg_open;
      argv[1] = (char*)target;
      argv[2] = NULL;
      int spawn_ok = nv_share_linux_spawn_and_wait(argv);
      free(xdg_open);
      if (spawn_ok == 0) {
        out_res->outcome = NV_SHARE_LINUX_OUTCOME_COMPLETED;
        nv_share_linux_set_activity(out_res, "xdg-open");
        rc = NV_SHARE_LINUX_OK;
      } else {
        rc = NV_SHARE_LINUX_IO_ERROR;
      }
    } else {
      free(xdg_open);
    }
  }

  free(body_str);
  free(first_file);
  free(subject_str);
  free(text_str);
  free(url_str);
  return rc;
#else
  return NV_SHARE_LINUX_UNSUPPORTED;
#endif
}
