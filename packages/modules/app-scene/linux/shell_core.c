/* Canonical pure-GIO / POSIX C11 Linux app-scene OS helpers (ZERO GTK3/GTK4 UI dependency). */
#include <nv/app_scene/linux/shell_core.h>

#include <stdlib.h>
#include <string.h>

#if defined(__linux__)
#include <unistd.h>
#endif

#if defined(NV_APP_SCENE_LINUX_HAS_GIO) && NV_APP_SCENE_LINUX_HAS_GIO
#include <gio/gio.h>
#endif

#define NV_AS_LINUX_MAX_BADGE_BYTES 64u
#define NV_AS_LINUX_MAX_BADGE_COUNT 999999

static uint8_t nv_as_linux_validate_badge(const uint8_t* ptr, size_t len) {
  size_t i;
  if (len > NV_AS_LINUX_MAX_BADGE_BYTES) {
    return 0u;
  }
  if (len > 0u && ptr == NULL) {
    return 0u;
  }
  for (i = 0u; i < len; ++i) {
    if (ptr[i] < 0x20u || ptr[i] == 0x7Fu) {
      return 0u;
    }
  }
  return 1u;
}

uint8_t nv_as_linux_is_wayland(void) {
  const char* wl = getenv("WAYLAND_DISPLAY");
  const char* st = getenv("XDG_SESSION_TYPE");
  if (wl != NULL && wl[0] != '\0') {
    return 1u;
  }
  if (st != NULL && strcmp(st, "wayland") == 0) {
    return 1u;
  }
  return 0u;
}

uint8_t nv_as_linux_has_session_bus(void) {
  const char* addr = getenv("DBUS_SESSION_BUS_ADDRESS");
  if (addr != NULL && addr[0] != '\0') {
    return 1u;
  }
#if defined(__linux__)
  {
    const char* rt = getenv("XDG_RUNTIME_DIR");
    if (rt != NULL && rt[0] != '\0') {
      size_t rlen = strlen(rt);
      if (rlen + 5u <= 512u) {
        char path[512];
        memcpy(path, rt, rlen);
        memcpy(path + rlen, "/bus", 5u);
        if (access(path, R_OK) == 0) {
          return 1u;
        }
      }
    }
  }
#endif
  return 0u;
}

uint8_t nv_as_linux_supports_app_badge(void) {
#if defined(NV_APP_SCENE_LINUX_HAS_GIO) && NV_APP_SCENE_LINUX_HAS_GIO
  return nv_as_linux_has_session_bus();
#else
  return 0u;
#endif
}

uint8_t nv_as_linux_parse_badge_count(const uint8_t* ptr, size_t len, int64_t* out_count) {
  int64_t acc = 0;
  size_t i;
  if (out_count != NULL) *out_count = 0;
  if (ptr == NULL || len == 0u) return 0u;
  for (i = 0u; i < len; ++i) {
    if (ptr[i] < (uint8_t)'0' || ptr[i] > (uint8_t)'9') {
      return 0u;
    }
    if (acc >= NV_AS_LINUX_MAX_BADGE_COUNT) {
      acc = NV_AS_LINUX_MAX_BADGE_COUNT;
    } else {
      acc = acc * 10 + (int64_t)(ptr[i] - (uint8_t)'0');
      if (acc > NV_AS_LINUX_MAX_BADGE_COUNT) {
        acc = NV_AS_LINUX_MAX_BADGE_COUNT;
      }
    }
  }
  if (out_count != NULL) *out_count = acc;
  return 1u;
}

#if defined(NV_APP_SCENE_LINUX_HAS_GIO) && NV_APP_SCENE_LINUX_HAS_GIO
/* LauncherEntry has only one urgency bit for badges and progress. Publish an ordered
 * snapshot per desktop id, coalescing changes while a session bus connection is pending.
 * A worker also serves non-GLib event loops (Qt and winit). */
typedef struct {
  gint64 count;
  gboolean numeric, attention, visible, failed;
  guint8 percent;
} LauncherState;

typedef struct {
  char* uri;
  LauncherState state;
  gboolean scheduled;
} Launcher;

static GMutex launcher_lock;
static GHashTable* launchers;
static GThreadPool* sender;

static GDBusConnection* connection;
static gboolean exiting;

/* Only the process exit hook waits. Neither a window closing nor a progress update
 * waits on a D-Bus round trip. Drain the queue before flushing its last signal. */
static void drain_launcher(void) {
  GThreadPool* pool;
  GDBusConnection* bus;
  g_mutex_lock(&launcher_lock);
  exiting = TRUE;
  pool = sender;
  sender = NULL;
  g_mutex_unlock(&launcher_lock);
  if (pool) g_thread_pool_free(pool, FALSE, TRUE);
  g_mutex_lock(&launcher_lock);
  bus = connection;
  connection = NULL;
  g_clear_pointer(&launchers, g_hash_table_unref);
  g_mutex_unlock(&launcher_lock);
  if (bus) {
    (void)g_dbus_connection_flush_sync(bus, NULL, NULL);
    g_object_unref(bus);
  }
}

static gboolean valid_text(const char* text) {
  if (!text || !*text || !g_utf8_validate(text, -1, NULL)) return FALSE;
  for (const char* ch = text; *ch; ch = g_utf8_next_char(ch)) {
    if (g_unichar_iscntrl(g_utf8_get_char(ch))) return FALSE;
  }
  return TRUE;
}

static gboolean valid_id(const char* name) {
  return valid_text(name) && !strchr(name, '/') && !g_str_equal(name, ".") && !g_str_equal(name, "..");
}

/* NULL selects the process desktop entry. Explicit malformed ids never fall back
 * to a different application. The returned URI is borrowed, except for *owned. */
static const char* launcher_uri(const char* uri, char** owned) {
  const char* prefix = "application://";
  if (uri) {
    return g_str_has_prefix(uri, prefix) && valid_id(uri + strlen(prefix)) ? uri : NULL;
  }
  const char* file = g_getenv("GIO_LAUNCHED_DESKTOP_FILE");
  if (!file) return "application://io.github.nativeview.App.desktop";
  if (!valid_text(file)) return NULL;
  const char* slash = strrchr(file, '/');
  const char* name = slash ? slash + 1 : file;
  if (!valid_id(name)) return NULL;
  *owned = g_strconcat(prefix, name, NULL);
  return *owned;
}

/* Caller holds launcher_lock. */
static Launcher* launcher_for(const char* uri) {
  if (exiting) return NULL;
  if (!launchers) {
    if (atexit(drain_launcher) != 0) return NULL;
    launchers = g_hash_table_new_full(g_str_hash, g_str_equal, g_free, g_free);
  }
  Launcher* entry = g_hash_table_lookup(launchers, uri);
  if (!entry) {
    entry = g_new0(Launcher, 1);
    entry->uri = g_strdup(uri);
    g_hash_table_insert(launchers, entry->uri, entry);
  }
  return entry;
}

static void release_idle(Launcher* entry) {
  const LauncherState* s = &entry->state;
  if (!entry->scheduled && !s->visible && !s->numeric && !s->attention)
    g_hash_table_remove(launchers, entry->uri);
}

/* Both operations publish the combined state in order. emit_signal only queues
 * the message. Opening the bus and flushing it happen outside launcher_lock. */
static gboolean emit_locked(GDBusConnection* bus, const char* uri, LauncherState s) {
  GVariantBuilder props;
  if (!bus) return FALSE;
  if (connection != bus) g_set_object(&connection, bus);
  g_variant_builder_init(&props, G_VARIANT_TYPE_VARDICT);
  g_variant_builder_add(&props, "{sv}", "count", g_variant_new_int64(s.count));
  g_variant_builder_add(&props, "{sv}", "count-visible", g_variant_new_boolean(s.numeric));
  g_variant_builder_add(&props, "{sv}", "urgent", g_variant_new_boolean(s.attention || s.failed));
  g_variant_builder_add(&props, "{sv}", "progress", g_variant_new_double(s.percent / 100.0));
  g_variant_builder_add(&props, "{sv}", "progress-visible", g_variant_new_boolean(s.visible));
  return g_dbus_connection_emit_signal(bus, NULL, "/io/github/nativeview/LauncherEntry",
      "com.canonical.Unity.LauncherEntry", "Update",
      g_variant_new("(sa{sv})", uri, &props), NULL);
}

static void publish(gpointer data, gpointer unused) {
  Launcher* entry = data;
  GDBusConnection* bus = nv_as_linux_has_session_bus()
      ? g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, NULL) : NULL;
  (void)unused;
  g_mutex_lock(&launcher_lock);
  entry->scheduled = FALSE;
  (void)emit_locked(bus, entry->uri, entry->state);
  const gboolean clear = !entry->state.visible;
  release_idle(entry);
  g_mutex_unlock(&launcher_lock);
  if (clear && bus) (void)g_dbus_connection_flush_sync(bus, NULL, NULL);
  g_clear_object(&bus);
}
#endif

void nv_as_linux_set_progress(const char* app_uri, uint8_t visible, uint8_t failed, uint8_t percent) {
#if defined(NV_APP_SCENE_LINUX_HAS_GIO) && NV_APP_SCENE_LINUX_HAS_GIO
  char* owned = NULL;
  const char* uri = launcher_uri(app_uri, &owned);
  if (!uri) return;
  g_mutex_lock(&launcher_lock);
  Launcher* entry = launcher_for(uri);
  if (entry) {
    entry->state.visible = visible != 0u;
    entry->state.failed = visible && failed;
    entry->state.percent = !visible ? 0u : MIN(percent, 100u);
    if (!sender) sender = g_thread_pool_new(publish, NULL, 1, FALSE, NULL);
    if (sender && !entry->scheduled) {
      /* GLib keeps a pushed item queued even if starting a worker fails. */
      entry->scheduled = TRUE;
      (void)g_thread_pool_push(sender, entry, NULL);
    }
    release_idle(entry);
  }
  g_mutex_unlock(&launcher_lock);
  g_free(owned);
#else
  (void)app_uri; (void)visible; (void)failed; (void)percent;
#endif
}

int32_t nv_as_linux_set_app_badge(
    const char* app_uri, const uint8_t* utf8_label, size_t label_len, uint8_t has_label) {
  if (has_label && !nv_as_linux_validate_badge(utf8_label, label_len)) return NV_AS_LINUX_INVALID_ARG;
#if defined(NV_APP_SCENE_LINUX_HAS_GIO) && NV_APP_SCENE_LINUX_HAS_GIO
  char* owned = NULL;
  const char* uri = launcher_uri(app_uri, &owned);
  if (!uri) return NV_AS_LINUX_INVALID_ARG;
  int32_t result = NV_AS_LINUX_UNSUPPORTED;
  GDBusConnection* bus = nv_as_linux_has_session_bus()
      ? g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, NULL) : NULL;
  if (bus) {
    g_mutex_lock(&launcher_lock);
    Launcher* entry = launcher_for(uri);
    if (entry) {
      LauncherState next = entry->state;
      const gboolean present = has_label && label_len;
      int64_t count = 0;
      next.numeric = present && nv_as_linux_parse_badge_count(utf8_label, label_len, &count);
      next.count = count;
      next.attention = present && !next.numeric;
      if (emit_locked(bus, uri, next)) {
        entry->state = next;
        result = NV_AS_LINUX_OK;
      }
      release_idle(entry);
    }
    g_mutex_unlock(&launcher_lock);
    g_object_unref(bus);
  }
  g_free(owned);
  return result;
#else
  (void)app_uri;
  return NV_AS_LINUX_UNSUPPORTED;
#endif
}

#ifndef NV_APP_SCENE_LINUX_RUST_BUILD
void nv_app_scene_linux_autoregister_anchor(void) {}
#endif
