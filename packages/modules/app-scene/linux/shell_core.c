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

int32_t nv_as_linux_set_app_badge(
    const char* app_uri,
    const uint8_t* utf8_label,
    size_t label_len,
    uint8_t has_label) {
  if (has_label != 0u && nv_as_linux_validate_badge(utf8_label, label_len) == 0u) {
    return NV_AS_LINUX_INVALID_ARG;
  }
#if defined(NV_APP_SCENE_LINUX_HAS_GIO) && NV_APP_SCENE_LINUX_HAS_GIO
  {
    GDBusConnection* conn;
    GError* err = NULL;
    GVariantBuilder props;
    GVariant* params;
    const char* uri = (app_uri != NULL && app_uri[0] != '\0') ? app_uri : "application://io.github.nativeview.App.desktop";
    int64_t parsed_count = 0;
    uint8_t is_numeric = 0u;

    if (nv_as_linux_has_session_bus() == 0u) {
      return NV_AS_LINUX_UNSUPPORTED;
    }
    conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
    if (conn == NULL) {
      if (err != NULL) {
        g_error_free(err);
      }
      return NV_AS_LINUX_UNSUPPORTED;
    }

    if (has_label != 0u && label_len > 0u) {
      is_numeric = nv_as_linux_parse_badge_count(utf8_label, label_len, &parsed_count);
    }

    g_variant_builder_init(&props, G_VARIANT_TYPE("a{sv}"));
    if (has_label != 0u && label_len > 0u) {
      if (is_numeric != 0u) {
        g_variant_builder_add(&props, "{sv}", "count", g_variant_new_int64(parsed_count));
        g_variant_builder_add(&props, "{sv}", "count-visible", g_variant_new_boolean(TRUE));
        g_variant_builder_add(&props, "{sv}", "urgent", g_variant_new_boolean(FALSE));
      } else {
        g_variant_builder_add(&props, "{sv}", "count", g_variant_new_int64(0));
        g_variant_builder_add(&props, "{sv}", "count-visible", g_variant_new_boolean(FALSE));
        g_variant_builder_add(&props, "{sv}", "urgent", g_variant_new_boolean(TRUE));
      }
    } else {
      g_variant_builder_add(&props, "{sv}", "count", g_variant_new_int64(0));
      g_variant_builder_add(&props, "{sv}", "count-visible", g_variant_new_boolean(FALSE));
      g_variant_builder_add(&props, "{sv}", "urgent", g_variant_new_boolean(FALSE));
    }

    params = g_variant_new("(sa{sv})", uri, &props);
    if (!g_dbus_connection_emit_signal(
            conn,
            NULL,
            "/io/github/nativeview/LauncherEntry",
            "com.canonical.Unity.LauncherEntry",
            "Update",
            params,
            &err)) {
      if (err != NULL) {
        g_error_free(err);
      }
      g_object_unref(conn);
      return NV_AS_LINUX_UNSUPPORTED;
    }
    g_object_unref(conn);
    return NV_AS_LINUX_OK;
  }
#else
  (void)app_uri;
  return NV_AS_LINUX_UNSUPPORTED;
#endif
}

void nv_app_scene_linux_autoregister_anchor(void) {}
