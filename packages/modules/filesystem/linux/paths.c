#define _POSIX_C_SOURCE 200809L
#include <nv/filesystem/linux/core.h>
#include "../cxx/include/nv/filesystem/helpers_c.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__unix__) || defined(__APPLE__)
#include <pwd.h>
#include <unistd.h>
#endif

static const char* nv_linux_nonempty_env(const char* name) {
  const char* v = getenv(name);
  return (v != NULL && v[0] != '\0') ? v : NULL;
}

static char* nv_linux_read_small_file(const char* path) {
  FILE* f = fopen(path, "rb");
  if (f == NULL) return NULL;
  const size_t kMaxBytes = 32768u;
  char* buf = (char*)malloc(kMaxBytes + 1u);
  if (buf == NULL) {
    fclose(f);
    return NULL;
  }
  size_t n = fread(buf, 1u, kMaxBytes, f);
  fclose(f);
  buf[n] = '\0';
  return buf;
}

static void nv_linux_emit_trimmed(const char* path, size_t len, nv_fs_linux_str_cb on_path, void* ctx) {
  len = nv_fs_c_strip_trailing_slash_len(path, len);
  on_path(ctx, (const uint8_t*)path, len);
}

static int nv_linux_emit_joined(
    const char* base,
    const char* suffix,
    nv_fs_linux_str_cb on_path,
    void* ctx) {
  size_t blen = nv_fs_c_strip_trailing_slash_len(base, strlen(base));
  size_t slen = strlen(suffix);
  size_t total = blen + slen;
  char stack_buf[1024];
  char* out = (total + 1u <= sizeof(stack_buf)) ? stack_buf : (char*)malloc(total + 1u);
  if (out == NULL) return 0;
  memcpy(out, base, blen);
  memcpy(out + blen, suffix, slen);
  out[total] = '\0';
  nv_linux_emit_trimmed(out, total, on_path, ctx);
  if (out != stack_buf) free(out);
  return 1;
}

uint8_t nv_fs_linux_parse_user_dir(
    const char* content,
    const char* key,
    const char* home,
    nv_fs_linux_str_cb on_path,
    void* ctx) {
  if (content == NULL || key == NULL || on_path == NULL) return 0u;
  size_t key_len = strlen(key);
  if (key_len == 0u) return 0u;

  const char* p = content;
  while (*p != '\0') {
    const char* nl = strchr(p, '\n');
    size_t line_len = nl != NULL ? (size_t)(nl - p) : strlen(p);
    size_t s = 0u;
    size_t e = line_len;
    while (s < e && (p[s] == ' ' || p[s] == '\t' || p[s] == '\r')) ++s;
    while (e > s && (p[e - 1u] == ' ' || p[e - 1u] == '\t' || p[e - 1u] == '\r')) --e;
    if (e - s > key_len + 1u && p[s] != '#' &&
        memcmp(p + s, key, key_len) == 0 && p[s + key_len] == '=') {
      const char* v = p + s + key_len + 1u;
      size_t vlen = (p + e) - v;
      if (vlen >= 2u && v[0] == '"' && v[vlen - 1u] == '"') {
        ++v;
        vlen -= 2u;
      }
      if (vlen > 0u) {
        char* unesc = (char*)malloc(vlen + 1u);
        if (unesc == NULL) return 0u;
        size_t ulen = 0u;
        for (size_t i = 0u; i < vlen; ++i) {
          if (v[i] == '\\' && i + 1u < vlen) ++i;
          unesc[ulen++] = v[i];
        }
        unesc[ulen] = '\0';
        uint8_t ok = 0u;
        if (ulen >= 5u && memcmp(unesc, "$HOME", 5u) == 0 &&
            (ulen == 5u || unesc[5] == '/')) {
          if (home != NULL && home[0] != '\0') {
            ok = (uint8_t)nv_linux_emit_joined(home, unesc + 5u, on_path, ctx);
          }
        } else if (unesc[0] == '/') {
          nv_linux_emit_trimmed(unesc, ulen, on_path, ctx);
          ok = 1u;
        }
        free(unesc);
        if (ok != 0u) return 1u;
      }
    }
    if (nl == NULL) break;
    p = nl + 1;
  }
  return 0u;
}

static int nv_linux_resolve_user_dir(
    const char* env_key,
    const char* home,
    const char* fallback_suffix,
    nv_fs_linux_str_cb on_path,
    void* ctx) {
  const char* direct = nv_linux_nonempty_env(env_key);
  if (direct != NULL && direct[0] == '/') {
    nv_linux_emit_trimmed(direct, strlen(direct), on_path, ctx);
    return 1;
  }
  const char* cfg = nv_linux_nonempty_env("XDG_CONFIG_HOME");
  char path_buf[1024];
  int wrote = 0;
  if (cfg != NULL && cfg[0] == '/') {
    size_t clen = nv_fs_c_strip_trailing_slash_len(cfg, strlen(cfg));
    wrote = snprintf(path_buf, sizeof(path_buf), "%.*s/user-dirs.dirs", (int)clen, cfg);
  } else {
    size_t hlen = nv_fs_c_strip_trailing_slash_len(home, strlen(home));
    wrote = snprintf(path_buf, sizeof(path_buf), "%.*s/.config/user-dirs.dirs", (int)hlen, home);
  }
  if (wrote > 0 && (size_t)wrote < sizeof(path_buf)) {
    char* content = nv_linux_read_small_file(path_buf);
    if (content != NULL) {
      uint8_t parsed = nv_fs_linux_parse_user_dir(content, env_key, home, on_path, ctx);
      free(content);
      if (parsed != 0u) return 1;
    }
  }
  return nv_linux_emit_joined(home, fallback_suffix, on_path, ctx);
}

int32_t nv_fs_linux_standard_path(uint8_t kind, nv_fs_linux_str_cb on_path, void* ctx) {
  if (on_path == NULL) return NV_FS_LINUX_INVALID_ARG;
  if (kind == NV_FS_STD_TEMP) {
    const char* tmp = nv_linux_nonempty_env("TMPDIR");
    if (tmp == NULL) tmp = "/tmp";
    nv_linux_emit_trimmed(tmp, strlen(tmp), on_path, ctx);
    return NV_FS_LINUX_OK;
  }

  const char* home = nv_linux_nonempty_env("HOME");
#if defined(__unix__) || defined(__APPLE__)
  char pwd_home[1024];
  if (home == NULL) {
    struct passwd pw;
    struct passwd* res = NULL;
    char pbuf[4096];
    if (getpwuid_r(getuid(), &pw, pbuf, sizeof(pbuf), &res) == 0 &&
        res != NULL && res->pw_dir != NULL && res->pw_dir[0] != '\0') {
      size_t n = strlen(res->pw_dir);
      if (n < sizeof(pwd_home)) {
        memcpy(pwd_home, res->pw_dir, n + 1u);
        home = pwd_home;
      }
    }
  }
#endif
  if (home == NULL) return NV_FS_LINUX_IO_ERROR;

  const char* xdg = NULL;
  switch (kind) {
    case NV_FS_STD_DATA:
      xdg = nv_linux_nonempty_env("XDG_DATA_HOME");
      if (xdg != NULL && xdg[0] == '/') {
        nv_linux_emit_trimmed(xdg, strlen(xdg), on_path, ctx);
        return NV_FS_LINUX_OK;
      }
      return nv_linux_emit_joined(home, "/.local/share", on_path, ctx) ? NV_FS_LINUX_OK
                                                                        : NV_FS_LINUX_IO_ERROR;
    case NV_FS_STD_CACHE:
      xdg = nv_linux_nonempty_env("XDG_CACHE_HOME");
      if (xdg != NULL && xdg[0] == '/') {
        nv_linux_emit_trimmed(xdg, strlen(xdg), on_path, ctx);
        return NV_FS_LINUX_OK;
      }
      return nv_linux_emit_joined(home, "/.cache", on_path, ctx) ? NV_FS_LINUX_OK
                                                                  : NV_FS_LINUX_IO_ERROR;
    case NV_FS_STD_CONFIG:
      xdg = nv_linux_nonempty_env("XDG_CONFIG_HOME");
      if (xdg != NULL && xdg[0] == '/') {
        nv_linux_emit_trimmed(xdg, strlen(xdg), on_path, ctx);
        return NV_FS_LINUX_OK;
      }
      return nv_linux_emit_joined(home, "/.config", on_path, ctx) ? NV_FS_LINUX_OK
                                                                   : NV_FS_LINUX_IO_ERROR;
    case NV_FS_STD_DOCUMENTS:
      return nv_linux_resolve_user_dir("XDG_DOCUMENTS_DIR", home, "/Documents", on_path, ctx)
                 ? NV_FS_LINUX_OK
                 : NV_FS_LINUX_IO_ERROR;
    case NV_FS_STD_DOWNLOADS:
      return nv_linux_resolve_user_dir("XDG_DOWNLOAD_DIR", home, "/Downloads", on_path, ctx)
                 ? NV_FS_LINUX_OK
                 : NV_FS_LINUX_IO_ERROR;
    default:
      return NV_FS_LINUX_INVALID_ARG;
  }
}
