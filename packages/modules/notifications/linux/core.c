#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/notifications/linux/core.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)
#include <gio/gio.h>
#include <pthread.h>

#define NV_LINUX_MAX_TRACKED 64u
#define NV_LINUX_DBUS_BUS "org.freedesktop.Notifications"
#define NV_LINUX_DBUS_PATH "/org/freedesktop/Notifications"
#define NV_LINUX_DBUS_IFACE "org.freedesktop.Notifications"
#define NV_LINUX_ACTION_PREFIX "action_"

typedef struct NvLinuxTrackedEntry {
  uint32_t dbus_id;
  char* id;
  size_t id_len;
} NvLinuxTrackedEntry;

struct NvNotificationsLinuxHost {
  pthread_mutex_t mu;
  GDBusConnection* bus;
  guint action_sub_id;
  guint closed_sub_id;
  nv_notifications_linux_event_cb on_event;
  void* ctx;
  NvLinuxTrackedEntry entries[NV_LINUX_MAX_TRACKED];
  size_t count;
};

static char* nv_linux_dup_bytes(const uint8_t* ptr, size_t len) {
  char* out = (char*)malloc(len + 1u);
  if (out == NULL) return NULL;
  if (len > 0u && ptr != NULL) memcpy(out, ptr, len);
  out[len] = '\0';
  return out;
}

static uint32_t nv_linux_find_dbus_id_locked(
    const NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len) {
  for (size_t i = 0u; i < host->count; ++i) {
    if (host->entries[i].id_len == id_len &&
        memcmp(host->entries[i].id, id, id_len) == 0) {
      return host->entries[i].dbus_id;
    }
  }
  return 0u;
}

static void nv_linux_upsert_locked(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len,
    uint32_t dbus_id) {
  for (size_t i = 0u; i < host->count; ++i) {
    if (host->entries[i].id_len == id_len &&
        memcmp(host->entries[i].id, id, id_len) == 0) {
      host->entries[i].dbus_id = dbus_id;
      return;
    }
  }
  char* copy = nv_linux_dup_bytes(id, id_len);
  if (copy == NULL) return;
  if (host->count >= NV_LINUX_MAX_TRACKED) {
    free(host->entries[0].id);
    memmove(&host->entries[0], &host->entries[1],
            (NV_LINUX_MAX_TRACKED - 1u) * sizeof(NvLinuxTrackedEntry));
    host->count = NV_LINUX_MAX_TRACKED - 1u;
  }
  host->entries[host->count].dbus_id = dbus_id;
  host->entries[host->count].id = copy;
  host->entries[host->count].id_len = id_len;
  host->count += 1u;
}

static uint32_t nv_linux_remove_by_id_locked(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len) {
  for (size_t i = 0u; i < host->count; ++i) {
    if (host->entries[i].id_len == id_len &&
        memcmp(host->entries[i].id, id, id_len) == 0) {
      uint32_t dbus_id = host->entries[i].dbus_id;
      free(host->entries[i].id);
      if (i + 1u < host->count) {
        memmove(&host->entries[i], &host->entries[i + 1u],
                (host->count - i - 1u) * sizeof(NvLinuxTrackedEntry));
      }
      host->count -= 1u;
      return dbus_id;
    }
  }
  return 0u;
}

static char* nv_linux_lookup_id_by_dbus_locked(
    NvNotificationsLinuxHost* host,
    uint32_t dbus_id,
    int remove_entry,
    size_t* out_len) {
  for (size_t i = 0u; i < host->count; ++i) {
    if (host->entries[i].dbus_id == dbus_id) {
      char* copy = nv_linux_dup_bytes((const uint8_t*)host->entries[i].id, host->entries[i].id_len);
      *out_len = host->entries[i].id_len;
      if (remove_entry) {
        free(host->entries[i].id);
        if (i + 1u < host->count) {
          memmove(&host->entries[i], &host->entries[i + 1u],
                  (host->count - i - 1u) * sizeof(NvLinuxTrackedEntry));
        }
        host->count -= 1u;
      }
      return copy;
    }
  }
  *out_len = 0u;
  return NULL;
}

static void nv_linux_on_action_invoked(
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
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  if (host == NULL || parameters == NULL) return;

  guint32 dbus_id = 0u;
  const gchar* action_key = NULL;
  g_variant_get(parameters, "(u&s)", &dbus_id, &action_key);

  uint32_t action_index = NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX;
  if (action_key != NULL && strncmp(action_key, NV_LINUX_ACTION_PREFIX, 7u) == 0) {
    char* endp = NULL;
    unsigned long idx = strtoul(action_key + 7, &endp, 10);
    if (endp != action_key + 7 && idx < 16ul) {
      action_index = (uint32_t)idx;
    }
  }

  size_t id_len = 0u;
  pthread_mutex_lock(&host->mu);
  char* id_copy = nv_linux_lookup_id_by_dbus_locked(host, dbus_id, 0, &id_len);
  nv_notifications_linux_event_cb cb = host->on_event;
  void* ctx = host->ctx;
  pthread_mutex_unlock(&host->mu);

  if (cb != NULL && id_copy != NULL && id_len > 0u) {
    cb(ctx, NV_NOTIFICATIONS_LINUX_EVENT_CLICKED, (const uint8_t*)id_copy, id_len, action_index);
  }
  free(id_copy);
}

static void nv_linux_on_notification_closed(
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
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  if (host == NULL || parameters == NULL) return;

  guint32 dbus_id = 0u;
  guint32 reason = 0u;
  g_variant_get(parameters, "(uu)", &dbus_id, &reason);
  (void)reason;

  size_t id_len = 0u;
  pthread_mutex_lock(&host->mu);
  char* id_copy = nv_linux_lookup_id_by_dbus_locked(host, dbus_id, 1, &id_len);
  nv_notifications_linux_event_cb cb = host->on_event;
  void* ctx = host->ctx;
  pthread_mutex_unlock(&host->mu);

  if (cb != NULL && id_copy != NULL && id_len > 0u) {
    cb(ctx, NV_NOTIFICATIONS_LINUX_EVENT_DISMISSED, (const uint8_t*)id_copy, id_len,
       NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX);
  }
  free(id_copy);
}

static GDBusConnection* nv_linux_ensure_bus_locked(NvNotificationsLinuxHost* host) {
  if (host->bus != NULL) return host->bus;
  GError* err = NULL;
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (err != NULL) g_error_free(err);
  if (bus == NULL) return NULL;
  host->bus = bus;
  host->action_sub_id = g_dbus_connection_signal_subscribe(
      bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_IFACE, "ActionInvoked",
      NV_LINUX_DBUS_PATH, NULL, G_DBUS_SIGNAL_FLAGS_NONE,
      nv_linux_on_action_invoked, host, NULL);
  host->closed_sub_id = g_dbus_connection_signal_subscribe(
      bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_IFACE, "NotificationClosed",
      NV_LINUX_DBUS_PATH, NULL, G_DBUS_SIGNAL_FLAGS_NONE,
      nv_linux_on_notification_closed, host, NULL);
  return host->bus;
}

NvNotificationsLinuxHost* nv_notifications_linux_create(
    nv_notifications_linux_event_cb on_event,
    void* ctx) {
  NvNotificationsLinuxHost* host =
      (NvNotificationsLinuxHost*)calloc(1u, sizeof(NvNotificationsLinuxHost));
  if (host == NULL) return NULL;
  if (pthread_mutex_init(&host->mu, NULL) != 0) {
    free(host);
    return NULL;
  }
  host->on_event = on_event;
  host->ctx = ctx;
  return host;
}

void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host) {
  if (host == NULL) return;
  pthread_mutex_lock(&host->mu);
  host->on_event = NULL;
  host->ctx = NULL;
  if (host->bus != NULL) {
    if (host->action_sub_id != 0u) {
      g_dbus_connection_signal_unsubscribe(host->bus, host->action_sub_id);
      host->action_sub_id = 0u;
    }
    if (host->closed_sub_id != 0u) {
      g_dbus_connection_signal_unsubscribe(host->bus, host->closed_sub_id);
      host->closed_sub_id = 0u;
    }
    g_object_unref(host->bus);
    host->bus = NULL;
  }
  for (size_t i = 0u; i < host->count; ++i) {
    free(host->entries[i].id);
  }
  host->count = 0u;
  pthread_mutex_unlock(&host->mu);
  pthread_mutex_destroy(&host->mu);
  free(host);
}

int32_t nv_notifications_linux_check_permission(
    NvNotificationsLinuxHost* host,
    uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;

  pthread_mutex_lock(&host->mu);
  GDBusConnection* bus = nv_linux_ensure_bus_locked(host);
  if (bus != NULL) g_object_ref(bus);
  pthread_mutex_unlock(&host->mu);

  if (bus == NULL) {
    return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  }

  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
      "NameHasOwner", g_variant_new("(s)", NV_LINUX_DBUS_BUS), G_VARIANT_TYPE("(b)"),
      G_DBUS_CALL_FLAGS_NONE, 1500, NULL, &err);
  g_object_unref(bus);

  if (reply == NULL) {
    if (err != NULL) g_error_free(err);
    *out_perm = NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;
    return NV_NOTIFICATIONS_LINUX_OK;
  }
  gboolean has_owner = FALSE;
  g_variant_get(reply, "(b)", &has_owner);
  g_variant_unref(reply);
  *out_perm = has_owner ? NV_NOTIFICATIONS_LINUX_PERM_GRANTED
                        : NV_NOTIFICATIONS_LINUX_PERM_DENIED;
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_show(
    NvNotificationsLinuxHost* host,
    const NvNotificationsLinuxShowRequest* req) {
  if (host == NULL || req == NULL || req->id == NULL || req->id_len == 0u ||
      req->title == NULL || req->title_len == 0u) {
    return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  }

  pthread_mutex_lock(&host->mu);
  GDBusConnection* bus = nv_linux_ensure_bus_locked(host);
  uint32_t replaces_id = nv_linux_find_dbus_id_locked(host, req->id, req->id_len);
  if (bus != NULL) g_object_ref(bus);
  pthread_mutex_unlock(&host->mu);

  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;

  char* title = nv_linux_dup_bytes(req->title, req->title_len);
  char* body = nv_linux_dup_bytes(req->body, req->body_len);
  if (title == NULL || body == NULL) {
    free(title);
    free(body);
    g_object_unref(bus);
    return NV_NOTIFICATIONS_LINUX_INTERNAL_ERROR;
  }

  /* If a subtitle is provided, prepend it cleanly to the body since freedesktop has summary + body. */
  char* full_body = body;
  if (req->subtitle != NULL && req->subtitle_len > 0u) {
    size_t combined_len = req->subtitle_len + (req->body_len > 0u ? 1u + req->body_len : 0u);
    char* combined = (char*)malloc(combined_len + 1u);
    if (combined != NULL) {
      memcpy(combined, req->subtitle, req->subtitle_len);
      if (req->body_len > 0u) {
        combined[req->subtitle_len] = '\n';
        memcpy(combined + req->subtitle_len + 1u, req->body, req->body_len);
      }
      combined[combined_len] = '\0';
      free(body);
      full_body = combined;
    }
  }

  GVariantBuilder actions;
  g_variant_builder_init(&actions, G_VARIANT_TYPE("as"));
  g_variant_builder_add(&actions, "s", "default");
  g_variant_builder_add(&actions, "s", "");
  for (size_t i = 0u;
       i < req->action_count && req->action_ptrs != NULL && req->action_lens != NULL;
       ++i) {
    char key[32];
    (void)snprintf(key, sizeof(key), "%s%zu", NV_LINUX_ACTION_PREFIX, i);
    char* label = nv_linux_dup_bytes(req->action_ptrs[i], req->action_lens[i]);
    if (label != NULL) {
      g_variant_builder_add(&actions, "s", key);
      g_variant_builder_add(&actions, "s", label);
      free(label);
    }
  }

  GVariantBuilder hints;
  g_variant_builder_init(&hints, G_VARIANT_TYPE("a{sv}"));
  guchar urgency = (req->urgency <= 2u) ? (guchar)req->urgency : (guchar)1u;
  g_variant_builder_add(&hints, "{sv}", "urgency", g_variant_new_byte(urgency));
  if (req->silent != 0u) {
    g_variant_builder_add(&hints, "{sv}", "suppress-sound", g_variant_new_boolean(TRUE));
  }
  if (req->tag != NULL && req->tag_len > 0u) {
    char* tag = nv_linux_dup_bytes(req->tag, req->tag_len);
    if (tag != NULL) {
      g_variant_builder_add(&hints, "{sv}", "x-nv-tag", g_variant_new_string(tag));
      free(tag);
    }
  }

  const char* app_name = g_get_prgname();
  if (app_name == NULL || app_name[0] == '\0') app_name = "NativeView";

  GVariant* params = g_variant_new(
      "(susssasa{sv}i)", app_name, (guint32)replaces_id, "", title, full_body,
      &actions, &hints, (gint32)-1);

  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_PATH, NV_LINUX_DBUS_IFACE,
      "Notify", params, G_VARIANT_TYPE("(u)"), G_DBUS_CALL_FLAGS_NONE, 2000, NULL, &err);

  free(title);
  free(full_body);
  g_object_unref(bus);

  if (reply == NULL) {
    if (err != NULL) g_error_free(err);
    return NV_NOTIFICATIONS_LINUX_IO_ERROR;
  }
  guint32 new_dbus_id = 0u;
  g_variant_get(reply, "(u)", &new_dbus_id);
  g_variant_unref(reply);

  if (new_dbus_id != 0u) {
    pthread_mutex_lock(&host->mu);
    nv_linux_upsert_locked(host, req->id, req->id_len, (uint32_t)new_dbus_id);
    pthread_mutex_unlock(&host->mu);
  }
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_cancel(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len) {
  if (host == NULL || id == NULL || id_len == 0u) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;

  pthread_mutex_lock(&host->mu);
  uint32_t dbus_id = nv_linux_remove_by_id_locked(host, id, id_len);
  GDBusConnection* bus = host->bus;
  if (bus != NULL) g_object_ref(bus);
  pthread_mutex_unlock(&host->mu);

  if (dbus_id == 0u || bus == NULL) {
    if (bus != NULL) g_object_unref(bus);
    return NV_NOTIFICATIONS_LINUX_OK;
  }

  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_PATH, NV_LINUX_DBUS_IFACE,
      "CloseNotification", g_variant_new("(u)", (guint32)dbus_id), NULL,
      G_DBUS_CALL_FLAGS_NONE, 1500, NULL, &err);
  g_object_unref(bus);
  if (reply != NULL) g_variant_unref(reply);
  if (err != NULL) {
    g_error_free(err);
    return NV_NOTIFICATIONS_LINUX_IO_ERROR;
  }
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;

  uint32_t ids[NV_LINUX_MAX_TRACKED];
  size_t count = 0u;
  pthread_mutex_lock(&host->mu);
  GDBusConnection* bus = host->bus;
  if (bus != NULL) g_object_ref(bus);
  for (size_t i = 0u; i < host->count; ++i) {
    ids[count++] = host->entries[i].dbus_id;
    free(host->entries[i].id);
  }
  host->count = 0u;
  pthread_mutex_unlock(&host->mu);

  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_OK;
  for (size_t i = 0u; i < count; ++i) {
    GError* err = NULL;
    GVariant* reply = g_dbus_connection_call_sync(
        bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_PATH, NV_LINUX_DBUS_IFACE,
        "CloseNotification", g_variant_new("(u)", (guint32)ids[i]), NULL,
        G_DBUS_CALL_FLAGS_NONE, 1500, NULL, &err);
    if (reply != NULL) g_variant_unref(reply);
    if (err != NULL) g_error_free(err);
  }
  g_object_unref(bus);
  return NV_NOTIFICATIONS_LINUX_OK;
}

#else

struct NvNotificationsLinuxHost {
  int unused;
};

NvNotificationsLinuxHost* nv_notifications_linux_create(
    nv_notifications_linux_event_cb on_event,
    void* ctx) {
  (void)on_event;
  (void)ctx;
  return (NvNotificationsLinuxHost*)calloc(1u, sizeof(NvNotificationsLinuxHost));
}

void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host) {
  free(host);
}

int32_t nv_notifications_linux_check_permission(
    NvNotificationsLinuxHost* host,
    uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_show(
    NvNotificationsLinuxHost* host,
    const NvNotificationsLinuxShowRequest* req) {
  (void)host;
  (void)req;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_cancel(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len) {
  (void)host;
  (void)id;
  (void)id_len;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host) {
  (void)host;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

#endif
