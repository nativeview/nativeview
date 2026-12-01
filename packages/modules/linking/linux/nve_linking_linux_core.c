#define _POSIX_C_SOURCE 200809L
#include "nve_linking_linux_core.h"
#include "../cxx/include/nve/linking/url_validate_c.h"

#include <stdlib.h>
#include <string.h>

#if defined(NVE_LINKING_LINUX_HAS_GIO)
#include <gio/gio.h>
#elif defined(__unix__) || defined(__APPLE__)
#include <errno.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>
#endif

#if defined(NVE_LINKING_LINUX_HAS_GIO)

static int nve_linux_is_sandboxed_portal(void) {
  if (g_file_test("/.flatpak-info", G_FILE_TEST_EXISTS) != FALSE) return 1;
  const char* p = g_getenv("GTK_USE_PORTAL");
  return (p != NULL && p[0] == '1') ? 1 : 0;
}

static int nve_linux_gio_has_scheme_handler(const uint8_t* scheme_ptr, size_t scheme_len) {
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

int32_t nve_linking_linux_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_LINUX_INVALID_ARG;
  }
  const uint8_t* valid = url + start;
  if (!nve_linux_is_sandboxed_portal() && !nve_linux_gio_has_scheme_handler(valid, colon)) {
    return NVE_LINKING_LINUX_IO_ERROR;
  }
  char* uri = (char*)malloc(len + 1u);
  if (uri == NULL) return NVE_LINKING_LINUX_INTERNAL_ERROR;
  memcpy(uri, valid, len);
  uri[len] = '\0';

  GError* err = NULL;
  gboolean ok = g_app_info_launch_default_for_uri(uri, NULL, &err);
  free(uri);
  if (ok == FALSE) {
    if (err != NULL) g_error_free(err);
    return NVE_LINKING_LINUX_IO_ERROR;
  }
  return NVE_LINKING_LINUX_OK;
}

int32_t nve_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NVE_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_LINUX_INVALID_ARG;
  }
  *out_can = nve_linux_gio_has_scheme_handler(url + start, colon) ? 1u : 0u;
  return NVE_LINKING_LINUX_OK;
}

#elif defined(__unix__) || defined(__APPLE__)

static char* nve_linux_find_xdg_open(void) {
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

int32_t nve_linking_linux_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_LINUX_INVALID_ARG;
  }
  char* xdg_open = nve_linux_find_xdg_open();
  if (xdg_open == NULL) return NVE_LINKING_LINUX_UNSUPPORTED;

  char* uri = (char*)malloc(len + 1u);
  if (uri == NULL) {
    free(xdg_open);
    return NVE_LINKING_LINUX_INTERNAL_ERROR;
  }
  memcpy(uri, url + start, len);
  uri[len] = '\0';

  pid_t pid = fork();
  if (pid < 0) {
    free(uri);
    free(xdg_open);
    return NVE_LINKING_LINUX_IO_ERROR;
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
    if (errno != EINTR) return NVE_LINKING_LINUX_IO_ERROR;
  }
  return (WIFEXITED(status) && WEXITSTATUS(status) == 0)
             ? NVE_LINKING_LINUX_OK
             : NVE_LINKING_LINUX_IO_ERROR;
}

int32_t nve_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NVE_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_LINUX_INVALID_ARG;
  }
  char* xdg_open = nve_linux_find_xdg_open();
  if (xdg_open != NULL) {
    free(xdg_open);
    *out_can = 1u;
  }
  return NVE_LINKING_LINUX_OK;
}

#else

int32_t nve_linking_linux_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_LINUX_INVALID_ARG;
  }
  return NVE_LINKING_LINUX_UNSUPPORTED;
}

int32_t nve_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NVE_LINKING_LINUX_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u, len = 0u, colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_LINUX_INVALID_ARG;
  }
  return NVE_LINKING_LINUX_UNSUPPORTED;
}

#endif
