#define _POSIX_C_SOURCE 200809L
#include "nve_system_env_linux_core.h"
#include "../cxx/include/nve/system_env/theme_helpers_c.h"

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__unix__) || defined(__APPLE__)
#include <langinfo.h>
#include <pthread.h>
#include <unistd.h>
#endif

#if defined(NVE_SYSTEM_ENV_LINUX_HAS_GIO)
#include <gio/gio.h>
#endif

static const uint32_t kNveDefaultLinuxAccentRgba = 0x3584E4FFu;

static int nve_linux_ascii_iequals_n(const char* a, size_t a_len, const char* lit) {
  size_t lit_len = strlen(lit);
  if (a_len != lit_len) return 0;
  for (size_t i = 0u; i < a_len; ++i) {
    if (tolower((unsigned char)a[i]) != tolower((unsigned char)lit[i])) return 0;
  }
  return 1;
}

static int nve_linux_contains_dark(const char* s) {
  if (s == NULL) return 0;
  size_t len = strlen(s);
  if (len < 4u) return 0;
  for (size_t i = 0u; i + 4u <= len; ++i) {
    if (nve_linux_ascii_iequals_n(s + i, 4u, "dark")) return 1;
  }
  return 0;
}

static int nve_linux_parse_pos_double(const char* raw, double* out_val) {
  if (raw == NULL) return 0;
  while (*raw != '\0' && isspace((unsigned char)*raw)) ++raw;
  if (*raw == '\0') return 0;
  char* end = NULL;
  double v = strtod(raw, &end);
  if (end == raw) return 0;
  while (*end != '\0' && isspace((unsigned char)*end)) ++end;
  if (*end != '\0' || !isfinite(v) || v <= 0.0) return 0;
  *out_val = v;
  return 1;
}

uint16_t nve_system_env_linux_parse_text_scale(
    const char* env_nve,
    const char* env_gtk,
    const char* settings_ini) {
  double v = 0.0;
  if (nve_linux_parse_pos_double(env_nve, &v)) return nve_sysenv_c_clamp_font_scale_x1000(v);
  if (nve_linux_parse_pos_double(env_gtk, &v)) return nve_sysenv_c_clamp_font_scale_x1000(v);
  if (settings_ini == NULL) return 1000u;

  int in_settings = 0;
  const char* p = settings_ini;
  while (*p != '\0') {
    const char* nl = strchr(p, '\n');
    size_t line_len = nl != NULL ? (size_t)(nl - p) : strlen(p);
    const char* s = p;
    size_t e = line_len;
    while (e > 0u && isspace((unsigned char)s[e - 1u])) --e;
    while (e > 0u && isspace((unsigned char)*s)) {
      ++s;
      --e;
    }
    if (e > 0u && s[0] != '#' && s[0] != ';') {
      if (s[0] == '[' && s[e - 1u] == ']') {
        const char* sec = s + 1u;
        size_t sec_len = e - 2u;
        while (sec_len > 0u && isspace((unsigned char)*sec)) {
          ++sec;
          --sec_len;
        }
        while (sec_len > 0u && isspace((unsigned char)sec[sec_len - 1u])) --sec_len;
        in_settings = nve_linux_ascii_iequals_n(sec, sec_len, "Settings");
      } else if (in_settings) {
        const char* eq = (const char*)memchr(s, '=', e);
        if (eq != NULL) {
          const char* k = s;
          size_t k_len = (size_t)(eq - s);
          while (k_len > 0u && isspace((unsigned char)k[k_len - 1u])) --k_len;
          if (nve_linux_ascii_iequals_n(k, k_len, "gtk-xft-dpi")) {
            const char* val_start = eq + 1u;
            size_t val_len = e - (size_t)(val_start - s);
            for (size_t i = 0u; i < val_len; ++i) {
              if (val_start[i] == '#' || val_start[i] == ';') {
                val_len = i;
                break;
              }
            }
            char tmp[64];
            if (val_len > 0u && val_len < sizeof(tmp)) {
              memcpy(tmp, val_start, val_len);
              tmp[val_len] = '\0';
              if (nve_linux_parse_pos_double(tmp, &v)) {
                return nve_sysenv_c_clamp_font_scale_x1000(v / (1024.0 * 96.0));
              }
            }
          }
        }
      }
    }
    if (nl == NULL) break;
    p = nl + 1;
  }
  return 1000u;
}

static char* nve_linux_read_file_small(const char* path) {
  FILE* f = fopen(path, "rb");
  if (f == NULL) return NULL;
  char* buf = NULL;
  if (fseek(f, 0, SEEK_END) == 0) {
    long sz = ftell(f);
    if (sz > 0 && sz <= 65536 && fseek(f, 0, SEEK_SET) == 0) {
      buf = (char*)malloc((size_t)sz + 1u);
      if (buf != NULL) buf[fread(buf, 1u, (size_t)sz, f)] = '\0';
    }
  }
  fclose(f);
  return buf;
}

static char* nve_linux_read_gtk_settings_ini(void) {
  char path[1024];
  const char* xdg = getenv("XDG_CONFIG_HOME");
  if (xdg != NULL && xdg[0] != '\0') {
    int n = snprintf(path, sizeof(path), "%s/gtk-3.0/settings.ini", xdg);
    if (n > 0 && (size_t)n < sizeof(path)) {
      char* contents = nve_linux_read_file_small(path);
      if (contents != NULL) return contents;
    }
  }
  const char* home = getenv("HOME");
  if (home != NULL && home[0] != '\0') {
    int n = snprintf(path, sizeof(path), "%s/.config/gtk-3.0/settings.ini", home);
    if (n > 0 && (size_t)n < sizeof(path)) return nve_linux_read_file_small(path);
  }
  return NULL;
}

static uint8_t nve_linux_detect_posix_24h_clock(void) {
#if defined(__unix__) || defined(__APPLE__)
  const char* fmt = nl_langinfo(T_FMT);
  if (fmt != NULL && fmt[0] != '\0') {
    if (strstr(fmt, "%I") != NULL || strstr(fmt, "%r") != NULL || strstr(fmt, "%l") != NULL) {
      return 0u;
    }
    if (strstr(fmt, "%H") != NULL || strstr(fmt, "%k") != NULL ||
        strstr(fmt, "%R") != NULL || strstr(fmt, "%T") != NULL) {
      return 1u;
    }
  }
#endif
  return 1u;
}

#if defined(NVE_SYSTEM_ENV_LINUX_HAS_GIO)

static const char* const kPortalBus = "org.freedesktop.portal.Desktop";
static const char* const kPortalPath = "/org/freedesktop/portal/desktop";
static const char* const kPortalIface = "org.freedesktop.portal.Settings";
static const char* const kAppearanceNs = "org.freedesktop.appearance";
static const gint kPortalAsyncTimeoutMs = 1500;
static const gint kPortalSyncTimeoutMs = 500;

static int nve_linux_has_session_dbus(void) {
  const char* addr = g_getenv("DBUS_SESSION_BUS_ADDRESS");
  if (addr != NULL && addr[0] != '\0') return 1;
  const char* rt = g_getenv("XDG_RUNTIME_DIR");
  if (rt != NULL && rt[0] != '\0') {
    char* bus = g_build_filename(rt, "bus", NULL);
    int exists = (bus != NULL && g_file_test(bus, G_FILE_TEST_EXISTS) != FALSE) ? 1 : 0;
    g_free(bus);
    return exists;
  }
  return 0;
}

static GVariant* nve_linux_unwrap_variants(GVariant* v) {
  GVariant* cur = v;
  while (cur != NULL && g_variant_is_of_type(cur, G_VARIANT_TYPE_VARIANT) != FALSE) {
    GVariant* next = g_variant_get_variant(cur);
    if (cur != v) g_variant_unref(cur);
    cur = next;
  }
  return cur;
}

static void nve_linux_apply_portal_value(
    NveSystemEnvLinuxPortalState* st,
    const char* key,
    GVariant* value) {
  GVariant* inner = nve_linux_unwrap_variants(value);
  if (inner == NULL) return;
  if (strcmp(key, "color-scheme") == 0 &&
      g_variant_is_of_type(inner, G_VARIANT_TYPE_UINT32) != FALSE) {
    guint32 scheme = g_variant_get_uint32(inner);
    if (scheme == 1u) {
      st->has_color_scheme = 1u;
      st->color_scheme = 2u; /* Dark */
    } else if (scheme == 2u) {
      st->has_color_scheme = 1u;
      st->color_scheme = 1u; /* Light */
    } else {
      st->has_color_scheme = 0u;
    }
  } else if (strcmp(key, "contrast") == 0 &&
             g_variant_is_of_type(inner, G_VARIANT_TYPE_UINT32) != FALSE) {
    guint32 contrast = g_variant_get_uint32(inner);
    st->has_contrast = 1u;
    st->contrast = (contrast == 1u) ? 1u : 0u;
  } else if (strcmp(key, "accent-color") == 0 &&
             g_variant_is_of_type(inner, G_VARIANT_TYPE("(ddd)")) != FALSE) {
    double r = 0.0, g = 0.0, b = 0.0;
    g_variant_get(inner, "(ddd)", &r, &g, &b);
    if (isfinite(r) && isfinite(g) && isfinite(b) &&
        r >= 0.0 && r <= 1.0 && g >= 0.0 && g <= 1.0 && b >= 0.0 && b <= 1.0) {
      st->has_accent = 1u;
      st->accent_rgba = nve_sysenv_c_pack_rgba_norm(r, g, b, 1.0);
    }
  }
  if (inner != value) g_variant_unref(inner);
}

static void nve_linux_query_portal_sync(NveSystemEnvLinuxPortalState* out) {
  memset(out, 0, sizeof(*out));
  if (!nve_linux_has_session_dbus()) return;
  GError* err = NULL;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (err != NULL) {
    g_error_free(err);
    if (conn != NULL) g_object_unref(conn);
    return;
  }
  if (conn == NULL) return;

  static const char* const kKeys[] = {"color-scheme", "contrast", "accent-color"};
  int use_v1 = 0;
  for (size_t i = 0u; i < 3u; ++i) {
    GError* call_err = NULL;
    GVariant* reply = g_dbus_connection_call_sync(
        conn, kPortalBus, kPortalPath, kPortalIface, use_v1 ? "Read" : "ReadOne",
        g_variant_new("(ss)", kAppearanceNs, kKeys[i]), G_VARIANT_TYPE("(v)"),
        G_DBUS_CALL_FLAGS_NONE, kPortalSyncTimeoutMs, NULL, &call_err);
    if (call_err != NULL) {
      int unknown = g_error_matches(call_err, G_DBUS_ERROR, G_DBUS_ERROR_UNKNOWN_METHOD) != FALSE;
      g_error_free(call_err);
      if (reply != NULL) g_variant_unref(reply);
      if (!use_v1 && unknown) {
        use_v1 = 1;
        GError* v1_err = NULL;
        reply = g_dbus_connection_call_sync(
            conn, kPortalBus, kPortalPath, kPortalIface, "Read",
            g_variant_new("(ss)", kAppearanceNs, kKeys[i]), G_VARIANT_TYPE("(v)"),
            G_DBUS_CALL_FLAGS_NONE, kPortalSyncTimeoutMs, NULL, &v1_err);
        if (v1_err != NULL) {
          g_error_free(v1_err);
          if (reply != NULL) g_variant_unref(reply);
          continue;
        }
      } else {
        continue;
      }
    }
    if (reply != NULL) {
      GVariant* val = NULL;
      g_variant_get(reply, "(v)", &val);
      if (val != NULL) {
        nve_linux_apply_portal_value(out, kKeys[i], val);
        g_variant_unref(val);
      }
      g_variant_unref(reply);
    }
  }
  g_object_unref(conn);
}

typedef struct NvePortalWatcherShared {
  pthread_mutex_t mu;
  int refcount;
  int watching;
  nve_system_env_linux_change_cb on_change;
  void* ctx;
  NveSystemEnvLinuxPortalState portal;
  GDBusConnection* dbus_conn;
  guint sub_id;
  GCancellable* cancellable;
} NvePortalWatcherShared;

static NvePortalWatcherShared* nve_pw_ref(NvePortalWatcherShared* s) {
  pthread_mutex_lock(&s->mu);
  s->refcount += 1;
  pthread_mutex_unlock(&s->mu);
  return s;
}

static void nve_pw_unref(NvePortalWatcherShared* s) {
  if (s == NULL) return;
  pthread_mutex_lock(&s->mu);
  int left = --s->refcount;
  pthread_mutex_unlock(&s->mu);
  if (left == 0) {
    pthread_mutex_destroy(&s->mu);
    free(s);
  }
}

static void nve_pw_notify_destroy(gpointer user_data) {
  nve_pw_unref((NvePortalWatcherShared*)user_data);
}

static void nve_pw_fire_change(NvePortalWatcherShared* s) {
  pthread_mutex_lock(&s->mu);
  int active = s->watching;
  nve_system_env_linux_change_cb cb = s->on_change;
  void* ctx = s->ctx;
  pthread_mutex_unlock(&s->mu);
  if (active && cb != NULL) cb(ctx);
}

static void on_portal_setting_changed(
    GDBusConnection* conn, const gchar* sender, const gchar* obj_path, const gchar* iface,
    const gchar* sig, GVariant* parameters, gpointer user_data) {
  (void)conn; (void)sender; (void)obj_path; (void)iface; (void)sig;
  NvePortalWatcherShared* s = (NvePortalWatcherShared*)user_data;
  if (s == NULL || parameters == NULL ||
      g_variant_is_of_type(parameters, G_VARIANT_TYPE("(ssv)")) == FALSE) {
    return;
  }
  const char *ns = NULL, *key = NULL;
  GVariant* val = NULL;
  g_variant_get(parameters, "(&s&sv)", &ns, &key, &val);
  if (ns != NULL && key != NULL && strcmp(ns, kAppearanceNs) == 0 && val != NULL) {
    pthread_mutex_lock(&s->mu);
    int active = s->watching;
    if (active) nve_linux_apply_portal_value(&s->portal, key, val);
    pthread_mutex_unlock(&s->mu);
    if (active) nve_pw_fire_change(s);
  }
  if (val != NULL) g_variant_unref(val);
}

typedef struct NvePortalReadCtx {
  NvePortalWatcherShared* shared;
  const char* key;
  int tried_v1;
  GCancellable* cancellable;
} NvePortalReadCtx;

static void nve_pw_start_read(
    GDBusConnection* conn, NvePortalWatcherShared* shared, GCancellable* cancellable,
    const char* key, int use_v1);

static void on_portal_read_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  NvePortalReadCtx* ctx = (NvePortalReadCtx*)user_data;
  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_finish(G_DBUS_CONNECTION(source), res, &err);
  if (err != NULL) {
    int unknown = g_error_matches(err, G_DBUS_ERROR, G_DBUS_ERROR_UNKNOWN_METHOD) != FALSE;
    int cancelled = g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    g_error_free(err);
    if (reply != NULL) g_variant_unref(reply);
    if (!cancelled && unknown && !ctx->tried_v1) {
      pthread_mutex_lock(&ctx->shared->mu);
      int watching = ctx->shared->watching && ctx->shared->cancellable == ctx->cancellable;
      pthread_mutex_unlock(&ctx->shared->mu);
      if (watching) {
        nve_pw_start_read(G_DBUS_CONNECTION(source), ctx->shared, ctx->cancellable, ctx->key, 1);
      }
    }
  } else if (reply != NULL) {
    GVariant* val = NULL;
    g_variant_get(reply, "(v)", &val);
    if (val != NULL) {
      pthread_mutex_lock(&ctx->shared->mu);
      int active = ctx->shared->watching;
      if (active) nve_linux_apply_portal_value(&ctx->shared->portal, ctx->key, val);
      pthread_mutex_unlock(&ctx->shared->mu);
      g_variant_unref(val);
      if (active) nve_pw_fire_change(ctx->shared);
    }
    g_variant_unref(reply);
  }
  if (ctx->cancellable != NULL) g_object_unref(ctx->cancellable);
  nve_pw_unref(ctx->shared);
  free(ctx);
}

static void nve_pw_start_read(
    GDBusConnection* conn, NvePortalWatcherShared* shared, GCancellable* cancellable,
    const char* key, int use_v1) {
  NvePortalReadCtx* ctx = (NvePortalReadCtx*)calloc(1u, sizeof(NvePortalReadCtx));
  if (ctx == NULL) return;
  ctx->shared = nve_pw_ref(shared);
  ctx->key = key;
  ctx->tried_v1 = use_v1;
  ctx->cancellable = cancellable != NULL ? G_CANCELLABLE(g_object_ref(cancellable)) : NULL;
  g_dbus_connection_call(
      conn, kPortalBus, kPortalPath, kPortalIface, use_v1 ? "Read" : "ReadOne",
      g_variant_new("(ss)", kAppearanceNs, key), G_VARIANT_TYPE("(v)"),
      G_DBUS_CALL_FLAGS_NONE, kPortalAsyncTimeoutMs, cancellable, &on_portal_read_ready, ctx);
}

typedef struct NveBusGetCtx {
  NvePortalWatcherShared* shared;
  GCancellable* cancellable;
} NveBusGetCtx;

static void on_session_bus_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  (void)source;
  NveBusGetCtx* ctx = (NveBusGetCtx*)user_data;
  GError* err = NULL;
  GDBusConnection* conn = g_bus_get_finish(res, &err);
  if (err != NULL) {
    g_error_free(err);
    if (conn != NULL) { g_object_unref(conn); conn = NULL; }
  }
  if (conn != NULL) {
    int attach = 0;
    pthread_mutex_lock(&ctx->shared->mu);
    if (ctx->shared->watching && ctx->shared->cancellable == ctx->cancellable &&
        ctx->shared->dbus_conn == NULL) {
      ctx->shared->dbus_conn = G_DBUS_CONNECTION(g_object_ref(conn));
      attach = 1;
    }
    pthread_mutex_unlock(&ctx->shared->mu);
    if (attach) {
      guint sub_id = g_dbus_connection_signal_subscribe(
          conn, kPortalBus, kPortalIface, "SettingChanged", kPortalPath, kAppearanceNs,
          G_DBUS_SIGNAL_FLAGS_NONE, &on_portal_setting_changed, nve_pw_ref(ctx->shared),
          &nve_pw_notify_destroy);
      pthread_mutex_lock(&ctx->shared->mu);
      int keep_sub = ctx->shared->watching && ctx->shared->dbus_conn == conn;
      if (keep_sub) ctx->shared->sub_id = sub_id;
      pthread_mutex_unlock(&ctx->shared->mu);
      if (!keep_sub) {
        g_dbus_connection_signal_unsubscribe(conn, sub_id);
      } else {
        static const char* const kKeys[] = {"color-scheme", "contrast", "accent-color"};
        for (size_t i = 0u; i < 3u; ++i) {
          nve_pw_start_read(conn, ctx->shared, ctx->cancellable, kKeys[i], 0);
        }
      }
    }
    g_object_unref(conn);
  }
  if (ctx->cancellable != NULL) g_object_unref(ctx->cancellable);
  nve_pw_unref(ctx->shared);
  free(ctx);
}

struct NveSystemEnvLinuxPortalWatcher {
  NvePortalWatcherShared* shared;
};

NveSystemEnvLinuxPortalWatcher* nve_system_env_linux_portal_watcher_create(
    nve_system_env_linux_change_cb on_change,
    void* ctx) {
  NvePortalWatcherShared* s =
      (NvePortalWatcherShared*)calloc(1u, sizeof(NvePortalWatcherShared));
  if (s == NULL) return NULL;
  if (pthread_mutex_init(&s->mu, NULL) != 0) {
    free(s);
    return NULL;
  }
  s->refcount = 1;
  s->on_change = on_change;
  s->ctx = ctx;

  NveSystemEnvLinuxPortalWatcher* w =
      (NveSystemEnvLinuxPortalWatcher*)calloc(1u, sizeof(NveSystemEnvLinuxPortalWatcher));
  if (w == NULL) {
    nve_pw_unref(s);
    return NULL;
  }
  w->shared = s;
  return w;
}

void nve_system_env_linux_portal_watcher_start(NveSystemEnvLinuxPortalWatcher* watcher) {
  if (watcher == NULL || watcher->shared == NULL) return;
  nve_system_env_linux_portal_watcher_stop(watcher);

  NvePortalWatcherShared* s = watcher->shared;
  GCancellable* cancel = NULL;
  pthread_mutex_lock(&s->mu);
  s->watching = 1;
  if (nve_linux_has_session_dbus()) {
    s->cancellable = g_cancellable_new();
    cancel = G_CANCELLABLE(g_object_ref(s->cancellable));
  }
  pthread_mutex_unlock(&s->mu);

  if (cancel != NULL) {
    NveBusGetCtx* ctx = (NveBusGetCtx*)calloc(1u, sizeof(NveBusGetCtx));
    if (ctx != NULL) {
      ctx->shared = nve_pw_ref(s);
      ctx->cancellable = cancel;
      g_bus_get(G_BUS_TYPE_SESSION, cancel, &on_session_bus_ready, ctx);
    } else {
      g_object_unref(cancel);
    }
  }
}

void nve_system_env_linux_portal_watcher_stop(NveSystemEnvLinuxPortalWatcher* watcher) {
  if (watcher == NULL || watcher->shared == NULL) return;
  NvePortalWatcherShared* s = watcher->shared;
  GDBusConnection* conn = NULL;
  guint sub_id = 0u;
  GCancellable* cancel = NULL;
  pthread_mutex_lock(&s->mu);
  s->watching = 0;
  conn = s->dbus_conn;
  s->dbus_conn = NULL;
  sub_id = s->sub_id;
  s->sub_id = 0u;
  cancel = s->cancellable;
  s->cancellable = NULL;
  pthread_mutex_unlock(&s->mu);

  if (cancel != NULL) {
    g_cancellable_cancel(cancel);
    g_object_unref(cancel);
  }
  if (conn != NULL) {
    if (sub_id != 0u) g_dbus_connection_signal_unsubscribe(conn, sub_id);
    g_object_unref(conn);
  }
}

void nve_system_env_linux_portal_watcher_destroy(NveSystemEnvLinuxPortalWatcher* watcher) {
  if (watcher == NULL) return;
  nve_system_env_linux_portal_watcher_stop(watcher);
  if (watcher->shared != NULL) {
    pthread_mutex_lock(&watcher->shared->mu);
    watcher->shared->on_change = NULL;
    watcher->shared->ctx = NULL;
    pthread_mutex_unlock(&watcher->shared->mu);
    nve_pw_unref(watcher->shared);
    watcher->shared = NULL;
  }
  free(watcher);
}

void nve_system_env_linux_portal_watcher_snapshot(
    const NveSystemEnvLinuxPortalWatcher* watcher,
    NveSystemEnvLinuxPortalState* out_state) {
  if (out_state == NULL) return;
  memset(out_state, 0, sizeof(*out_state));
  if (watcher == NULL || watcher->shared == NULL) return;
  NvePortalWatcherShared* s = watcher->shared;
  pthread_mutex_lock(&s->mu);
  *out_state = s->portal;
  pthread_mutex_unlock(&s->mu);
}

#else
NveSystemEnvLinuxPortalWatcher* nve_system_env_linux_portal_watcher_create(
    nve_system_env_linux_change_cb on_change, void* ctx) { (void)on_change; (void)ctx; return NULL; }
void nve_system_env_linux_portal_watcher_start(NveSystemEnvLinuxPortalWatcher* w) { (void)w; }
void nve_system_env_linux_portal_watcher_stop(NveSystemEnvLinuxPortalWatcher* w) { (void)w; }
void nve_system_env_linux_portal_watcher_destroy(NveSystemEnvLinuxPortalWatcher* w) { (void)w; }
void nve_system_env_linux_portal_watcher_snapshot(
    const NveSystemEnvLinuxPortalWatcher* w, NveSystemEnvLinuxPortalState* out) {
  (void)w;
  if (out != NULL) memset(out, 0, sizeof(*out));
}
#endif

void nve_system_env_linux_get_theme(double scale_factor, NveSystemEnvLinuxTheme* out_theme) {
  if (out_theme == NULL) return;
  out_theme->color_scheme = nve_linux_contains_dark(getenv("GTK_THEME")) ? 2u : 1u;
  out_theme->contrast = 0u;
  out_theme->reduced_motion = 0u;
  out_theme->reduced_transparency = 0u;
  out_theme->accent_rgba = kNveDefaultLinuxAccentRgba;

  const char* env_nve = getenv("NVE_TEXT_SCALE");
  const char* env_gtk = getenv("GTK_TEXT_SCALE");
  char* ini = (env_nve == NULL && env_gtk == NULL) ? nve_linux_read_gtk_settings_ini() : NULL;
  out_theme->font_scale_x1000 = nve_system_env_linux_parse_text_scale(env_nve, env_gtk, ini);
  free(ini);

  out_theme->scale_factor_x100 =
      nve_sysenv_c_clamp_scale_factor_x100(scale_factor > 0.0 ? scale_factor : 1.0);

#if defined(NVE_SYSTEM_ENV_LINUX_HAS_GIO)
  NveSystemEnvLinuxPortalState portal;
  nve_linux_query_portal_sync(&portal);
  if (portal.has_color_scheme) out_theme->color_scheme = portal.color_scheme;
  if (portal.has_contrast) out_theme->contrast = portal.contrast;
  if (portal.has_accent) out_theme->accent_rgba = portal.accent_rgba;
#endif
}

void nve_system_env_linux_get_locale(nve_system_env_linux_locale_cb cb, void* ctx) {
  if (cb == NULL) return;
  const char* raw = getenv("LC_ALL");
  if (raw == NULL || raw[0] == '\0') raw = getenv("LC_MESSAGES");
  if (raw == NULL || raw[0] == '\0') raw = getenv("LANG");
#if defined(NVE_SYSTEM_ENV_LINUX_HAS_GIO)
  if (raw == NULL || raw[0] == '\0') {
    const char* const* langs = g_get_language_names();
    if (langs != NULL && langs[0] != NULL && langs[0][0] != '\0') raw = langs[0];
  }
#endif
  if (raw == NULL || raw[0] == '\0') raw = "en_US.UTF-8";

  const char* tz = getenv("TZ");
#if defined(NVE_SYSTEM_ENV_LINUX_HAS_GIO)
  GTimeZone* local_tz = NULL;
  if (tz == NULL || tz[0] == '\0') {
    local_tz = g_time_zone_new_local();
    if (local_tz != NULL) {
      const char* id = g_time_zone_get_identifier(local_tz);
      if (id != NULL && id[0] != '\0') tz = id;
    }
  }
#endif
  if (tz == NULL || tz[0] == '\0') tz = "UTC";

  cb(ctx,
     (const uint8_t*)raw,
     strlen(raw),
     (const uint8_t*)tz,
     strlen(tz),
     nve_linux_detect_posix_24h_clock());

#if defined(NVE_SYSTEM_ENV_LINUX_HAS_GIO)
  if (local_tz != NULL) g_time_zone_unref(local_tz);
#endif
}
