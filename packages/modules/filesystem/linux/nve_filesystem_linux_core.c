#define _POSIX_C_SOURCE 200809L
#include "nve_filesystem_linux_core.h"
#include "../cxx/include/nve/filesystem/filesystem_helpers_c.h"

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__unix__) || defined(__APPLE__)
#include <pthread.h>
#include <pwd.h>
#include <unistd.h>
#endif

#if defined(NVE_FILESYSTEM_LINUX_HAS_GIO)
#include <gio/gio.h>
#endif

static const char* nve_linux_nonempty_env(const char* name) {
  const char* v = getenv(name);
  return (v != NULL && v[0] != '\0') ? v : NULL;
}

static char* nve_linux_read_small_file(const char* path) {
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

static void nve_linux_emit_trimmed(const char* path, size_t len, nve_fs_linux_str_cb on_path, void* ctx) {
  len = nve_fs_c_strip_trailing_slash_len(path, len);
  on_path(ctx, (const uint8_t*)path, len);
}

static int nve_linux_emit_joined(
    const char* base,
    const char* suffix,
    nve_fs_linux_str_cb on_path,
    void* ctx) {
  size_t blen = nve_fs_c_strip_trailing_slash_len(base, strlen(base));
  size_t slen = strlen(suffix);
  size_t total = blen + slen;
  char stack_buf[1024];
  char* out = (total + 1u <= sizeof(stack_buf)) ? stack_buf : (char*)malloc(total + 1u);
  if (out == NULL) return 0;
  memcpy(out, base, blen);
  memcpy(out + blen, suffix, slen);
  out[total] = '\0';
  nve_linux_emit_trimmed(out, total, on_path, ctx);
  if (out != stack_buf) free(out);
  return 1;
}

uint8_t nve_fs_linux_parse_user_dir(
    const char* content,
    const char* key,
    const char* home,
    nve_fs_linux_str_cb on_path,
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
            ok = (uint8_t)nve_linux_emit_joined(home, unesc + 5u, on_path, ctx);
          }
        } else if (unesc[0] == '/') {
          nve_linux_emit_trimmed(unesc, ulen, on_path, ctx);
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

static int nve_linux_resolve_user_dir(
    const char* env_key,
    const char* home,
    const char* fallback_suffix,
    nve_fs_linux_str_cb on_path,
    void* ctx) {
  const char* direct = nve_linux_nonempty_env(env_key);
  if (direct != NULL && direct[0] == '/') {
    nve_linux_emit_trimmed(direct, strlen(direct), on_path, ctx);
    return 1;
  }
  const char* cfg = nve_linux_nonempty_env("XDG_CONFIG_HOME");
  char path_buf[1024];
  int wrote = 0;
  if (cfg != NULL && cfg[0] == '/') {
    size_t clen = nve_fs_c_strip_trailing_slash_len(cfg, strlen(cfg));
    wrote = snprintf(path_buf, sizeof(path_buf), "%.*s/user-dirs.dirs", (int)clen, cfg);
  } else {
    size_t hlen = nve_fs_c_strip_trailing_slash_len(home, strlen(home));
    wrote = snprintf(path_buf, sizeof(path_buf), "%.*s/.config/user-dirs.dirs", (int)hlen, home);
  }
  if (wrote > 0 && (size_t)wrote < sizeof(path_buf)) {
    char* content = nve_linux_read_small_file(path_buf);
    if (content != NULL) {
      uint8_t parsed = nve_fs_linux_parse_user_dir(content, env_key, home, on_path, ctx);
      free(content);
      if (parsed != 0u) return 1;
    }
  }
  return nve_linux_emit_joined(home, fallback_suffix, on_path, ctx);
}

int32_t nve_fs_linux_standard_path(uint8_t kind, nve_fs_linux_str_cb on_path, void* ctx) {
  if (on_path == NULL) return NVE_FS_LINUX_INVALID_ARG;
  if (kind == NVE_FS_STD_TEMP) {
    const char* tmp = nve_linux_nonempty_env("TMPDIR");
    if (tmp == NULL) tmp = "/tmp";
    nve_linux_emit_trimmed(tmp, strlen(tmp), on_path, ctx);
    return NVE_FS_LINUX_OK;
  }

  const char* home = nve_linux_nonempty_env("HOME");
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
  if (home == NULL) return NVE_FS_LINUX_IO_ERROR;

  const char* xdg = NULL;
  switch (kind) {
    case NVE_FS_STD_DATA:
      xdg = nve_linux_nonempty_env("XDG_DATA_HOME");
      if (xdg != NULL && xdg[0] == '/') {
        nve_linux_emit_trimmed(xdg, strlen(xdg), on_path, ctx);
        return NVE_FS_LINUX_OK;
      }
      return nve_linux_emit_joined(home, "/.local/share", on_path, ctx) ? NVE_FS_LINUX_OK
                                                                        : NVE_FS_LINUX_IO_ERROR;
    case NVE_FS_STD_CACHE:
      xdg = nve_linux_nonempty_env("XDG_CACHE_HOME");
      if (xdg != NULL && xdg[0] == '/') {
        nve_linux_emit_trimmed(xdg, strlen(xdg), on_path, ctx);
        return NVE_FS_LINUX_OK;
      }
      return nve_linux_emit_joined(home, "/.cache", on_path, ctx) ? NVE_FS_LINUX_OK
                                                                  : NVE_FS_LINUX_IO_ERROR;
    case NVE_FS_STD_CONFIG:
      xdg = nve_linux_nonempty_env("XDG_CONFIG_HOME");
      if (xdg != NULL && xdg[0] == '/') {
        nve_linux_emit_trimmed(xdg, strlen(xdg), on_path, ctx);
        return NVE_FS_LINUX_OK;
      }
      return nve_linux_emit_joined(home, "/.config", on_path, ctx) ? NVE_FS_LINUX_OK
                                                                   : NVE_FS_LINUX_IO_ERROR;
    case NVE_FS_STD_DOCUMENTS:
      return nve_linux_resolve_user_dir("XDG_DOCUMENTS_DIR", home, "/Documents", on_path, ctx)
                 ? NVE_FS_LINUX_OK
                 : NVE_FS_LINUX_IO_ERROR;
    case NVE_FS_STD_DOWNLOADS:
      return nve_linux_resolve_user_dir("XDG_DOWNLOAD_DIR", home, "/Downloads", on_path, ctx)
                 ? NVE_FS_LINUX_OK
                 : NVE_FS_LINUX_IO_ERROR;
    default:
      return NVE_FS_LINUX_INVALID_ARG;
  }
}

struct NveFsLinuxCancel {
#if defined(__unix__) || defined(__APPLE__)
  pthread_mutex_t mu;
#endif
  int cancelled;
#if defined(NVE_FILESYSTEM_LINUX_HAS_GIO)
  GCancellable* cancellable;
  GDBusConnection* conn;
  GMainContext* main_ctx;
  GMainLoop* loop;
  char* request_path;
#endif
};

NveFsLinuxCancel* nve_fs_linux_cancel_create(void) {
  NveFsLinuxCancel* c = (NveFsLinuxCancel*)calloc(1u, sizeof(NveFsLinuxCancel));
  if (c == NULL) return NULL;
#if defined(__unix__) || defined(__APPLE__)
  pthread_mutex_init(&c->mu, NULL);
#endif
#if defined(NVE_FILESYSTEM_LINUX_HAS_GIO)
  c->cancellable = g_cancellable_new();
#endif
  return c;
}

#if defined(NVE_FILESYSTEM_LINUX_HAS_GIO)
static gboolean nve_linux_quit_loop_cb(gpointer data) {
  GMainLoop* loop = (GMainLoop*)data;
  g_main_loop_quit(loop);
  g_main_loop_unref(loop);
  return G_SOURCE_REMOVE;
}
#endif

void nve_fs_linux_cancel_trigger(NveFsLinuxCancel* c) {
  if (c == NULL) return;
#if defined(NVE_FILESYSTEM_LINUX_HAS_GIO)
  GDBusConnection* conn = NULL;
  char* req_path = NULL;
  GMainContext* mctx = NULL;
  GMainLoop* loop = NULL;
  GCancellable* cancellable = NULL;

  pthread_mutex_lock(&c->mu);
  c->cancelled = 1;
  if (c->cancellable != NULL) cancellable = (GCancellable*)g_object_ref(c->cancellable);
  if (c->conn != NULL && c->request_path != NULL) {
    conn = (GDBusConnection*)g_object_ref(c->conn);
    req_path = g_strdup(c->request_path);
  }
  if (c->main_ctx != NULL && c->loop != NULL) {
    mctx = g_main_context_ref(c->main_ctx);
    loop = g_main_loop_ref(c->loop);
  }
  pthread_mutex_unlock(&c->mu);

  if (cancellable != NULL) {
    g_cancellable_cancel(cancellable);
    g_object_unref(cancellable);
  }
  if (conn != NULL && req_path != NULL) {
    g_dbus_connection_call(
        conn, "org.freedesktop.portal.Desktop", req_path, "org.freedesktop.portal.Request",
        "Close", NULL, NULL, G_DBUS_CALL_FLAGS_NONE, 2000, NULL, NULL, NULL);
    g_free(req_path);
    g_object_unref(conn);
  }
  if (mctx != NULL && loop != NULL) {
    g_main_context_invoke(mctx, nve_linux_quit_loop_cb, loop);
    g_main_context_unref(mctx);
  }
#elif defined(__unix__) || defined(__APPLE__)
  pthread_mutex_lock(&c->mu);
  c->cancelled = 1;
  pthread_mutex_unlock(&c->mu);
#else
  c->cancelled = 1;
#endif
}

void nve_fs_linux_cancel_destroy(NveFsLinuxCancel* c) {
  if (c == NULL) return;
#if defined(NVE_FILESYSTEM_LINUX_HAS_GIO)
  if (c->cancellable != NULL) g_object_unref(c->cancellable);
  if (c->conn != NULL) g_object_unref(c->conn);
  if (c->main_ctx != NULL) g_main_context_unref(c->main_ctx);
  if (c->loop != NULL) g_main_loop_unref(c->loop);
  g_free(c->request_path);
#endif
#if defined(__unix__) || defined(__APPLE__)
  pthread_mutex_destroy(&c->mu);
#endif
  free(c);
}

#if defined(NVE_FILESYSTEM_LINUX_HAS_GIO)

static uint64_t nve_linux_next_token_seq(void) {
  static pthread_mutex_t seq_mu = PTHREAD_MUTEX_INITIALIZER;
  static uint64_t seq = 0u;
  pthread_mutex_lock(&seq_mu);
  uint64_t v = ++seq;
  pthread_mutex_unlock(&seq_mu);
  return v;
}

static char* nve_linux_strndup_safe(const char* s, size_t len) {
  if (s == NULL || len == 0u) return g_strdup("");
  return g_strndup(s, len);
}

static GVariant* nve_linux_build_filters_variant(
    const NveFsLinuxFilter* filters,
    size_t filter_count) {
  if (filters == NULL || filter_count == 0u) return NULL;
  GVariantBuilder outer;
  g_variant_builder_init(&outer, G_VARIANT_TYPE("a(sa(us))"));
  size_t added_filters = 0u;

  for (size_t i = 0u; i < filter_count; ++i) {
    const NveFsLinuxFilter* f = &filters[i];
    GVariantBuilder patterns;
    g_variant_builder_init(&patterns, G_VARIANT_TYPE("a(us)"));
    size_t added_pats = 0u;
    for (size_t j = 0u; j < f->extension_count; ++j) {
      const char* raw = f->extensions != NULL ? f->extensions[j] : NULL;
      size_t raw_len = f->extension_lens != NULL ? f->extension_lens[j] : 0u;
      if (raw == NULL || raw_len == 0u) continue;
      if (nve_fs_c_is_wildcard_ext(raw, raw_len) != 0u) {
        g_variant_builder_add(&patterns, "(us)", (guint32)0u, "*");
        ++added_pats;
        continue;
      }
      size_t start = 0u;
      size_t elen = 0u;
      if (nve_fs_c_sanitize_extension(raw, raw_len, &start, &elen) == 0u) continue;
      char* pat = (char*)malloc(elen + 3u);
      if (pat == NULL) continue;
      pat[0] = '*';
      pat[1] = '.';
      memcpy(pat + 2u, raw + start, elen);
      pat[elen + 2u] = '\0';
      g_variant_builder_add(&patterns, "(us)", (guint32)0u, pat);
      free(pat);
      ++added_pats;
    }
    if (added_pats > 0u) {
      char* label = (f->name != NULL && f->name_len > 0u)
                        ? g_strndup(f->name, f->name_len)
                        : g_strdup("Files");
      g_variant_builder_add(&outer, "(sa(us))", label, &patterns);
      g_free(label);
      ++added_filters;
    } else {
      g_variant_builder_clear(&patterns);
    }
  }
  if (added_filters == 0u) {
    g_variant_builder_clear(&outer);
    return NULL;
  }
  return g_variant_builder_end(&outer);
}

typedef struct NvePortalResponseState {
  GMainLoop* loop;
  int got_response;
  guint32 response_code;
  char** paths;
  size_t path_count;
} NvePortalResponseState;

static void nve_portal_free_paths(char** paths, size_t count) {
  if (paths == NULL) return;
  for (size_t i = 0u; i < count; ++i) g_free(paths[i]);
  free(paths);
}

static void nve_portal_on_response(
    GDBusConnection* conn,
    const gchar* sender_name,
    const gchar* object_path,
    const gchar* interface_name,
    const gchar* signal_name,
    GVariant* parameters,
    gpointer user_data) {
  (void)conn;
  (void)sender_name;
  (void)object_path;
  (void)interface_name;
  (void)signal_name;
  NvePortalResponseState* st = (NvePortalResponseState*)user_data;
  if (st->got_response) return;

  guint32 resp = 2u;
  GVariant* results = NULL;
  g_variant_get(parameters, "(u@a{sv})", &resp, &results);
  st->response_code = resp;
  st->got_response = 1;

  if (resp == 0u && results != NULL) {
    GVariant* uris_var = g_variant_lookup_value(results, "uris", G_VARIANT_TYPE_STRING_ARRAY);
    if (uris_var != NULL) {
      gsize count = g_variant_n_children(uris_var);
      if (count > 0u) {
        st->paths = (char**)calloc((size_t)count, sizeof(char*));
        if (st->paths != NULL) {
          for (gsize i = 0u; i < count; ++i) {
            const gchar* uri = NULL;
            g_variant_get_child(uris_var, i, "&s", &uri);
            if (uri == NULL || uri[0] == '\0') continue;
            gchar* local = g_filename_from_uri(uri, NULL, NULL);
            st->paths[st->path_count++] = local != NULL ? local : g_strdup(uri);
          }
        }
      }
      g_variant_unref(uris_var);
    }
  }
  if (results != NULL) g_variant_unref(results);
  g_main_loop_quit(st->loop);
}

static int32_t nve_linux_run_portal_chooser(
    const char* method_name,
    const char* parent_window,
    size_t parent_window_len,
    const char* title,
    size_t title_len,
    GVariant* options_dict,
    const char* handle_token,
    NveFsLinuxCancel* cancel,
    char*** out_paths,
    size_t* out_count) {
  *out_paths = NULL;
  *out_count = 0u;

  GCancellable* cancellable = NULL;
  if (cancel != NULL) {
    pthread_mutex_lock(&cancel->mu);
    int already = cancel->cancelled;
    if (!already && cancel->cancellable != NULL) {
      cancellable = (GCancellable*)g_object_ref(cancel->cancellable);
    }
    pthread_mutex_unlock(&cancel->mu);
    if (already) {
      g_variant_unref(g_variant_ref_sink(options_dict));
      return NVE_FS_LINUX_CANCELLED;
    }
  }

  GError* err = NULL;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, cancellable, &err);
  if (conn == NULL) {
    int was_cancelled = (err != NULL && g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED));
    if (err != NULL) g_error_free(err);
    if (cancellable != NULL) g_object_unref(cancellable);
    g_variant_unref(g_variant_ref_sink(options_dict));
    return was_cancelled ? NVE_FS_LINUX_CANCELLED : NVE_FS_LINUX_UNSUPPORTED;
  }

  const gchar* unique = g_dbus_connection_get_unique_name(conn);
  char sender_sanitized[128];
  size_t sidx = 0u;
  if (unique != NULL) {
    for (const gchar* q = unique; *q != '\0' && sidx + 1u < sizeof(sender_sanitized); ++q) {
      if (*q == ':') continue;
      sender_sanitized[sidx++] = (*q == '.') ? '_' : *q;
    }
  }
  sender_sanitized[sidx] = '\0';
  gchar* predicted_path = g_strdup_printf(
      "/org/freedesktop/portal/desktop/request/%s/%s", sender_sanitized, handle_token);

  GMainContext* mctx = g_main_context_new();
  g_main_context_push_thread_default(mctx);
  GMainLoop* loop = g_main_loop_new(mctx, FALSE);
  NvePortalResponseState resp_state = {loop, 0, 2u, NULL, 0u};

  guint sub_id = g_dbus_connection_signal_subscribe(
      conn, "org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request", "Response",
      predicted_path, NULL, G_DBUS_SIGNAL_FLAGS_NO_MATCH_RULE, nve_portal_on_response,
      &resp_state, NULL);

  char* parent_s = nve_linux_strndup_safe(parent_window, parent_window_len);
  char* title_s = nve_linux_strndup_safe(title, title_len);
  GVariant* params = g_variant_new("(ss@a{sv})", parent_s, title_s, options_dict);
  g_free(parent_s);
  g_free(title_s);

  GVariant* reply = g_dbus_connection_call_sync(
      conn, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
      "org.freedesktop.portal.FileChooser", method_name, params, G_VARIANT_TYPE("(o)"),
      G_DBUS_CALL_FLAGS_NONE, 10000, cancellable, &err);
  if (reply == NULL) {
    int was_cancelled = (err != NULL && g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED));
    if (err != NULL) g_error_free(err);
    g_dbus_connection_signal_unsubscribe(conn, sub_id);
    g_main_loop_unref(loop);
    g_main_context_pop_thread_default(mctx);
    g_main_context_unref(mctx);
    g_free(predicted_path);
    g_object_unref(conn);
    if (cancellable != NULL) g_object_unref(cancellable);
    return was_cancelled ? NVE_FS_LINUX_CANCELLED : NVE_FS_LINUX_UNSUPPORTED;
  }

  const gchar* actual_path_borrowed = NULL;
  g_variant_get(reply, "(&o)", &actual_path_borrowed);
  gchar* actual_path = g_strdup(actual_path_borrowed != NULL ? actual_path_borrowed : predicted_path);
  g_variant_unref(reply);

  if (strcmp(actual_path, predicted_path) != 0) {
    g_dbus_connection_signal_unsubscribe(conn, sub_id);
    sub_id = g_dbus_connection_signal_subscribe(
        conn, "org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request", "Response",
        actual_path, NULL, G_DBUS_SIGNAL_FLAGS_NO_MATCH_RULE, nve_portal_on_response,
        &resp_state, NULL);
  }
  g_free(predicted_path);

  int cancelled_before_run = 0;
  if (cancel != NULL) {
    pthread_mutex_lock(&cancel->mu);
    if (cancel->cancelled) {
      cancelled_before_run = 1;
    } else {
      cancel->conn = (GDBusConnection*)g_object_ref(conn);
      cancel->main_ctx = g_main_context_ref(mctx);
      cancel->loop = g_main_loop_ref(loop);
      cancel->request_path = g_strdup(actual_path);
    }
    pthread_mutex_unlock(&cancel->mu);
  }

  if (cancelled_before_run) {
    g_dbus_connection_call(
        conn, "org.freedesktop.portal.Desktop", actual_path, "org.freedesktop.portal.Request",
        "Close", NULL, NULL, G_DBUS_CALL_FLAGS_NONE, 2000, NULL, NULL, NULL);
  } else if (!resp_state.got_response) {
    g_main_loop_run(loop);
  }

  int was_cancelled = cancelled_before_run;
  if (cancel != NULL) {
    pthread_mutex_lock(&cancel->mu);
    was_cancelled = cancel->cancelled;
    if (cancel->conn != NULL) {
      g_object_unref(cancel->conn);
      cancel->conn = NULL;
    }
    if (cancel->main_ctx != NULL) {
      g_main_context_unref(cancel->main_ctx);
      cancel->main_ctx = NULL;
    }
    if (cancel->loop != NULL) {
      g_main_loop_unref(cancel->loop);
      cancel->loop = NULL;
    }
    g_free(cancel->request_path);
    cancel->request_path = NULL;
    pthread_mutex_unlock(&cancel->mu);
  }

  g_dbus_connection_signal_unsubscribe(conn, sub_id);
  g_main_loop_unref(loop);
  g_main_context_pop_thread_default(mctx);
  g_main_context_unref(mctx);
  g_free(actual_path);
  g_object_unref(conn);
  if (cancellable != NULL) g_object_unref(cancellable);

  if (was_cancelled) {
    nve_portal_free_paths(resp_state.paths, resp_state.path_count);
    return NVE_FS_LINUX_CANCELLED;
  }
  if (!resp_state.got_response) {
    nve_portal_free_paths(resp_state.paths, resp_state.path_count);
    return NVE_FS_LINUX_IO_ERROR;
  }
  if (resp_state.response_code == 0u) {
    *out_paths = resp_state.paths;
    *out_count = resp_state.path_count;
    return NVE_FS_LINUX_OK;
  }
  /* Portal response 1 (user dismissed) or 2 (ended without selection) -> empty Ok. */
  nve_portal_free_paths(resp_state.paths, resp_state.path_count);
  return NVE_FS_LINUX_OK;
}

int32_t nve_fs_linux_pick_files(
    const NveFsLinuxPickOpts* opts,
    NveFsLinuxCancel* cancel,
    nve_fs_linux_pick_done_cb on_done,
    void* ctx) {
  if (opts == NULL) {
    if (on_done != NULL) on_done(ctx, NVE_FS_LINUX_INVALID_ARG, NULL, NULL, 0u);
    return NVE_FS_LINUX_INVALID_ARG;
  }
  char token[64];
  snprintf(token, sizeof(token), "nve_fs_%lu_%llu", (unsigned long)getpid(),
           (unsigned long long)nve_linux_next_token_seq());

  GVariantBuilder ob;
  g_variant_builder_init(&ob, G_VARIANT_TYPE_VARDICT);
  g_variant_builder_add(&ob, "{sv}", "handle_token", g_variant_new_string(token));
  g_variant_builder_add(&ob, "{sv}", "multiple", g_variant_new_boolean(opts->allow_multiple != 0u));
  g_variant_builder_add(&ob, "{sv}", "directory", g_variant_new_boolean(opts->pick_directories != 0u));
  if (opts->initial_dir != NULL && opts->initial_dir_len > 0u) {
    char* dir_z = g_strndup(opts->initial_dir, opts->initial_dir_len);
    g_variant_builder_add(
        &ob, "{sv}", "current_folder",
        g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, dir_z, opts->initial_dir_len + 1u, 1u));
    g_free(dir_z);
  }
  if (opts->pick_directories == 0u) {
    GVariant* filters_var = nve_linux_build_filters_variant(opts->filters, opts->filter_count);
    if (filters_var != NULL) {
      g_variant_builder_add(&ob, "{sv}", "filters", filters_var);
    }
  }

  char** paths = NULL;
  size_t count = 0u;
  int32_t rc = nve_linux_run_portal_chooser(
      "OpenFile", opts->parent_window, opts->parent_window_len, opts->title, opts->title_len,
      g_variant_builder_end(&ob), token, cancel, &paths, &count);

  if (on_done != NULL) {
    if (rc == NVE_FS_LINUX_OK && count > 0u) {
      const uint8_t** ptrs = (const uint8_t**)malloc(count * sizeof(const uint8_t*));
      size_t* lens = (size_t*)malloc(count * sizeof(size_t));
      if (ptrs != NULL && lens != NULL) {
        for (size_t i = 0u; i < count; ++i) {
          ptrs[i] = (const uint8_t*)paths[i];
          lens[i] = strlen(paths[i]);
        }
        on_done(ctx, NVE_FS_LINUX_OK, ptrs, lens, count);
      } else {
        rc = NVE_FS_LINUX_IO_ERROR;
        on_done(ctx, rc, NULL, NULL, 0u);
      }
      free(ptrs);
      free(lens);
    } else {
      on_done(ctx, rc, NULL, NULL, 0u);
    }
  }
  nve_portal_free_paths(paths, count);
  return rc;
}

int32_t nve_fs_linux_save_file(
    const NveFsLinuxSaveOpts* opts,
    NveFsLinuxCancel* cancel,
    nve_fs_linux_save_done_cb on_done,
    void* ctx) {
  if (opts == NULL) {
    if (on_done != NULL) on_done(ctx, NVE_FS_LINUX_INVALID_ARG, NULL, 0u, 0u);
    return NVE_FS_LINUX_INVALID_ARG;
  }
  char token[64];
  snprintf(token, sizeof(token), "nve_fs_%lu_%llu", (unsigned long)getpid(),
           (unsigned long long)nve_linux_next_token_seq());

  GVariantBuilder ob;
  g_variant_builder_init(&ob, G_VARIANT_TYPE_VARDICT);
  g_variant_builder_add(&ob, "{sv}", "handle_token", g_variant_new_string(token));
  if (opts->default_name != NULL && opts->default_name_len > 0u) {
    char* name_z = g_strndup(opts->default_name, opts->default_name_len);
    g_variant_builder_add(&ob, "{sv}", "current_name", g_variant_new_string(name_z));
    g_free(name_z);
  }
  if (opts->initial_dir != NULL && opts->initial_dir_len > 0u) {
    char* dir_z = g_strndup(opts->initial_dir, opts->initial_dir_len);
    g_variant_builder_add(
        &ob, "{sv}", "current_folder",
        g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, dir_z, opts->initial_dir_len + 1u, 1u));
    g_free(dir_z);
  }
  GVariant* filters_var = nve_linux_build_filters_variant(opts->filters, opts->filter_count);
  if (filters_var != NULL) {
    g_variant_builder_add(&ob, "{sv}", "filters", filters_var);
  }

  char** paths = NULL;
  size_t count = 0u;
  int32_t rc = nve_linux_run_portal_chooser(
      "SaveFile", opts->parent_window, opts->parent_window_len, opts->title, opts->title_len,
      g_variant_builder_end(&ob), token, cancel, &paths, &count);

  if (on_done != NULL) {
    if (rc == NVE_FS_LINUX_OK && count > 0u && paths[0] != NULL && paths[0][0] != '\0') {
      on_done(ctx, NVE_FS_LINUX_OK, (const uint8_t*)paths[0], strlen(paths[0]), 1u);
    } else {
      on_done(ctx, rc, NULL, 0u, 0u);
    }
  }
  nve_portal_free_paths(paths, count);
  return rc;
}

#else

int32_t nve_fs_linux_pick_files(
    const NveFsLinuxPickOpts* opts,
    NveFsLinuxCancel* cancel,
    nve_fs_linux_pick_done_cb on_done,
    void* ctx) {
  (void)opts;
  int cancelled = (cancel != NULL && cancel->cancelled != 0);
  int32_t rc = cancelled ? NVE_FS_LINUX_CANCELLED : NVE_FS_LINUX_UNSUPPORTED;
  if (on_done != NULL) on_done(ctx, rc, NULL, NULL, 0u);
  return rc;
}

int32_t nve_fs_linux_save_file(
    const NveFsLinuxSaveOpts* opts,
    NveFsLinuxCancel* cancel,
    nve_fs_linux_save_done_cb on_done,
    void* ctx) {
  (void)opts;
  int cancelled = (cancel != NULL && cancel->cancelled != 0);
  int32_t rc = cancelled ? NVE_FS_LINUX_CANCELLED : NVE_FS_LINUX_UNSUPPORTED;
  if (on_done != NULL) on_done(ctx, rc, NULL, 0u, 0u);
  return rc;
}

#endif
