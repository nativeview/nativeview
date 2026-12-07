#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/notifications/linux/core.h>
#include <nv/notifications/validation.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)
#include <gio/gio.h>
#include <pthread.h>

#define NV_LINUX_DBUS_BUS "org.freedesktop.Notifications"
#define NV_LINUX_DBUS_PATH "/org/freedesktop/Notifications"
#define NV_LINUX_DBUS_IFACE "org.freedesktop.Notifications"
#define NV_LINUX_ACTION_PREFIX "action_"
#define NV_LINUX_CLOSED_BY_CALL 3u

typedef struct NvLinuxTrackedEntry {
  uint32_t dbus_id;
  gchar* id;
  size_t id_len;
} NvLinuxTrackedEntry;

struct NvNotificationsLinuxHost {
  /* Serializes outgoing D-Bus mutations (`show`, `cancel`, `cancel_all`) to prevent TOCTOU
   * duplicate notifications for concurrent `show()` on the same `id` without blocking signals. */
  pthread_mutex_t op_mu;
  /* Protects in-memory state (`entries`, `on_event`, `ctx`, `bus`, lifecycle flags). */
  pthread_mutex_t mu;
  pthread_cond_t cond;
  pthread_t worker;
  int worker_started;
  int worker_ready;
  int shutting_down;
  GMainContext* main_ctx;
  GMainLoop* main_loop;
  GCancellable* bus_cancel;
  GDBusConnection* bus;
  guint action_sub_id;
  guint closed_sub_id;
  nv_notifications_linux_event_cb on_event;
  void* ctx;
  NvLinuxTrackedEntry entries[NV_MAX_NOTIFICATION_PENDING_EVENTS];
  size_t count;
};

/* Strict ASCII-digit parser bounded by `NV_MAX_NOTIFICATION_ACTION_LABELS`. */
static int nv_linux_parse_action_index(const char* s, uint32_t* out_idx) {
  if (s == NULL || s[0] == '\0') return 0;
  uint32_t val = 0u;
  for (const char* p = s; *p != '\0'; ++p) {
    if (*p < '0' || *p > '9') return 0;
    val = val * 10u + (uint32_t)(*p - '0');
    if (val >= (uint32_t)NV_MAX_NOTIFICATION_ACTION_LABELS) return 0;
  }
  *out_idx = val;
  return 1;
}

static void nv_linux_erase_entry_locked(NvNotificationsLinuxHost* host, size_t idx) {
  g_free(host->entries[idx].id);
  if (idx + 1u < host->count) {
    memmove(&host->entries[idx], &host->entries[idx + 1u],
            (host->count - idx - 1u) * sizeof(NvLinuxTrackedEntry));
  }
  host->count -= 1u;
}

static uint32_t nv_linux_find_or_remove_id_locked(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len,
    int remove_entry) {
  for (size_t i = 0u; i < host->count; ++i) {
    if (host->entries[i].id_len == id_len && memcmp(host->entries[i].id, id, id_len) == 0) {
      uint32_t dbus_id = host->entries[i].dbus_id;
      if (remove_entry) nv_linux_erase_entry_locked(host, i);
      return dbus_id;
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
    if (host->entries[i].id_len == id_len && memcmp(host->entries[i].id, id, id_len) == 0) {
      host->entries[i].dbus_id = dbus_id;
      return;
    }
  }
  gchar* copy = g_strndup((const gchar*)id, (gsize)id_len);
  if (copy == NULL) return;
  if (host->count >= (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS) {
    nv_linux_erase_entry_locked(host, 0u);
  }
  host->entries[host->count].dbus_id = dbus_id;
  host->entries[host->count].id = copy;
  host->entries[host->count].id_len = id_len;
  host->count += 1u;
}

static gchar* nv_linux_lookup_id_by_dbus_locked(
    NvNotificationsLinuxHost* host,
    uint32_t dbus_id,
    int remove_entry,
    size_t* out_len) {
  for (size_t i = 0u; i < host->count; ++i) {
    if (host->entries[i].dbus_id == dbus_id) {
      gchar* copy = g_strndup(host->entries[i].id, (gsize)host->entries[i].id_len);
      *out_len = host->entries[i].id_len;
      if (remove_entry) nv_linux_erase_entry_locked(host, i);
      return copy;
    }
  }
  *out_len = 0u;
  return NULL;
}

static void nv_linux_on_action_invoked(
    GDBusConnection* conn, const gchar* sender_name, const gchar* object_path,
    const gchar* interface_name, const gchar* signal_name, GVariant* parameters,
    gpointer user_data) {
  (void)conn; (void)sender_name; (void)object_path; (void)interface_name; (void)signal_name;
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  if (host == NULL || parameters == NULL) return;
  if (!g_variant_is_of_type(parameters, G_VARIANT_TYPE("(us)"))) return;

  guint32 dbus_id = 0u;
  const gchar* action_key = NULL;
  g_variant_get(parameters, "(u&s)", &dbus_id, &action_key);

  uint32_t action_index = NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX;
  if (action_key != NULL && strncmp(action_key, NV_LINUX_ACTION_PREFIX, 7u) == 0) {
    uint32_t parsed = 0u;
    if (nv_linux_parse_action_index(action_key + 7, &parsed)) action_index = parsed;
  }

  size_t id_len = 0u;
  pthread_mutex_lock(&host->mu);
  gchar* id_copy = nv_linux_lookup_id_by_dbus_locked(host, dbus_id, 0, &id_len);
  nv_notifications_linux_event_cb cb = host->on_event;
  void* ctx = host->ctx;
  pthread_mutex_unlock(&host->mu);

  if (cb != NULL && id_copy != NULL && id_len > 0u) {
    cb(ctx, NV_NOTIFICATIONS_LINUX_EVENT_CLICKED, (const uint8_t*)id_copy, id_len, action_index);
  }
  g_free(id_copy);
}

static void nv_linux_on_notification_closed(
    GDBusConnection* conn, const gchar* sender_name, const gchar* object_path,
    const gchar* interface_name, const gchar* signal_name, GVariant* parameters,
    gpointer user_data) {
  (void)conn; (void)sender_name; (void)object_path; (void)interface_name; (void)signal_name;
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  if (host == NULL || parameters == NULL) return;
  if (!g_variant_is_of_type(parameters, G_VARIANT_TYPE("(uu)"))) return;

  guint32 dbus_id = 0u;
  guint32 reason = 0u;
  g_variant_get(parameters, "(uu)", &dbus_id, &reason);

  size_t id_len = 0u;
  pthread_mutex_lock(&host->mu);
  gchar* id_copy = nv_linux_lookup_id_by_dbus_locked(host, dbus_id, 1, &id_len);
  nv_notifications_linux_event_cb cb = host->on_event;
  void* ctx = host->ctx;
  pthread_mutex_unlock(&host->mu);

  /* Reason 3 means closed programmatically via `CloseNotification`; suppress spurious Dismissed. */
  if (reason != NV_LINUX_CLOSED_BY_CALL && cb != NULL && id_copy != NULL && id_len > 0u) {
    cb(ctx, NV_NOTIFICATIONS_LINUX_EVENT_DISMISSED, (const uint8_t*)id_copy, id_len,
       NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX);
  }
  g_free(id_copy);
}

/* Dedicated GLib worker thread owning `host->main_ctx` and `host->main_loop`. Connects to session
 * D-Bus outside `host->mu`, subscribes signals on `main_ctx`, pumps `main_loop` until `destroy`
 * quits it, and unsubscribes before exiting so zero callbacks run after `pthread_join`. */
static void* nv_linux_worker_thread(void* arg) {
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)arg;
  g_main_context_push_thread_default(host->main_ctx);

  GError* err = NULL;
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, host->bus_cancel, &err);
  if (err != NULL) g_error_free(err);

  guint action_sub = 0u;
  guint closed_sub = 0u;
  if (bus != NULL) {
    action_sub = g_dbus_connection_signal_subscribe(
        bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_IFACE, "ActionInvoked",
        NV_LINUX_DBUS_PATH, NULL, G_DBUS_SIGNAL_FLAGS_NONE,
        nv_linux_on_action_invoked, host, NULL);
    closed_sub = g_dbus_connection_signal_subscribe(
        bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_IFACE, "NotificationClosed",
        NV_LINUX_DBUS_PATH, NULL, G_DBUS_SIGNAL_FLAGS_NONE,
        nv_linux_on_notification_closed, host, NULL);
  }

  pthread_mutex_lock(&host->mu);
  host->bus = bus;
  host->action_sub_id = action_sub;
  host->closed_sub_id = closed_sub;
  host->worker_ready = 1;
  int should_run = (!host->shutting_down && bus != NULL);
  pthread_cond_broadcast(&host->cond);
  pthread_mutex_unlock(&host->mu);

  if (should_run) g_main_loop_run(host->main_loop);

  if (bus != NULL) {
    if (action_sub != 0u) g_dbus_connection_signal_unsubscribe(bus, action_sub);
    if (closed_sub != 0u) g_dbus_connection_signal_unsubscribe(bus, closed_sub);
    while (g_main_context_iteration(host->main_ctx, FALSE)) {}
  }

  pthread_mutex_lock(&host->mu);
  host->action_sub_id = 0u;
  host->closed_sub_id = 0u;
  GDBusConnection* drop_bus = host->bus;
  host->bus = NULL;
  pthread_mutex_unlock(&host->mu);
  if (drop_bus != NULL) g_object_unref(drop_bus);

  g_main_context_pop_thread_default(host->main_ctx);
  return NULL;
}

static GDBusConnection* nv_linux_acquire_bus(NvNotificationsLinuxHost* host) {
  pthread_mutex_lock(&host->mu);
  while (!host->worker_ready && !host->shutting_down) {
    pthread_cond_wait(&host->cond, &host->mu);
  }
  GDBusConnection* bus = (!host->shutting_down) ? host->bus : NULL;
  if (bus != NULL) g_object_ref(bus);
  pthread_mutex_unlock(&host->mu);
  return bus;
}

NvNotificationsLinuxHost* nv_notifications_linux_create(
    nv_notifications_linux_event_cb on_event,
    void* ctx) {
  NvNotificationsLinuxHost* host =
      (NvNotificationsLinuxHost*)calloc(1u, sizeof(NvNotificationsLinuxHost));
  if (host == NULL) return NULL;
  if (pthread_mutex_init(&host->op_mu, NULL) != 0) { free(host); return NULL; }
  if (pthread_mutex_init(&host->mu, NULL) != 0) {
    pthread_mutex_destroy(&host->op_mu);
    free(host);
    return NULL;
  }
  if (pthread_cond_init(&host->cond, NULL) != 0) {
    pthread_mutex_destroy(&host->mu);
    pthread_mutex_destroy(&host->op_mu);
    free(host);
    return NULL;
  }
  host->main_ctx = g_main_context_new();
  host->main_loop = (host->main_ctx != NULL) ? g_main_loop_new(host->main_ctx, FALSE) : NULL;
  host->bus_cancel = g_cancellable_new();
  host->on_event = on_event;
  host->ctx = ctx;

  if (host->main_ctx == NULL || host->main_loop == NULL || host->bus_cancel == NULL ||
      pthread_create(&host->worker, NULL, nv_linux_worker_thread, host) != 0) {
    if (host->bus_cancel != NULL) g_object_unref(host->bus_cancel);
    if (host->main_loop != NULL) g_main_loop_unref(host->main_loop);
    if (host->main_ctx != NULL) g_main_context_unref(host->main_ctx);
    pthread_cond_destroy(&host->cond);
    pthread_mutex_destroy(&host->mu);
    pthread_mutex_destroy(&host->op_mu);
    free(host);
    return NULL;
  }
  host->worker_started = 1;
  return host;
}

void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host) {
  if (host == NULL) return;
  pthread_mutex_lock(&host->mu);
  host->shutting_down = 1;
  host->on_event = NULL;
  host->ctx = NULL;
  pthread_cond_broadcast(&host->cond);
  pthread_mutex_unlock(&host->mu);

  if (host->bus_cancel != NULL) g_cancellable_cancel(host->bus_cancel);
  if (host->main_loop != NULL) g_main_loop_quit(host->main_loop);
  if (host->worker_started && !pthread_equal(pthread_self(), host->worker)) {
    (void)pthread_join(host->worker, NULL);
    host->worker_started = 0;
  }

  for (size_t i = 0u; i < host->count; ++i) g_free(host->entries[i].id);
  host->count = 0u;
  if (host->bus_cancel != NULL) g_object_unref(host->bus_cancel);
  if (host->main_loop != NULL) g_main_loop_unref(host->main_loop);
  if (host->main_ctx != NULL) g_main_context_unref(host->main_ctx);
  pthread_cond_destroy(&host->cond);
  pthread_mutex_destroy(&host->mu);
  pthread_mutex_destroy(&host->op_mu);
  free(host);
}

static int nv_linux_is_activatable(GDBusConnection* bus) {
  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
      "ListActivatableNames", NULL, G_VARIANT_TYPE("(as)"),
      G_DBUS_CALL_FLAGS_NONE, 1500, NULL, &err);
  if (err != NULL) g_error_free(err);
  if (reply == NULL) return 0;

  int found = 0;
  if (g_variant_is_of_type(reply, G_VARIANT_TYPE("(as)"))) {
    GVariantIter* iter = NULL;
    const gchar* name = NULL;
    g_variant_get(reply, "(as)", &iter);
    if (iter != NULL) {
      while (g_variant_iter_next(iter, "&s", &name)) {
        if (name != NULL && strcmp(name, NV_LINUX_DBUS_BUS) == 0) { found = 1; break; }
      }
      g_variant_iter_free(iter);
    }
  }
  g_variant_unref(reply);
  return found;
}

int32_t nv_notifications_linux_check_permission(
    NvNotificationsLinuxHost* host,
    uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;

  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;

  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
      "NameHasOwner", g_variant_new("(s)", NV_LINUX_DBUS_BUS), G_VARIANT_TYPE("(b)"),
      G_DBUS_CALL_FLAGS_NONE, 1500, NULL, &err);
  if (err != NULL) g_error_free(err);
  if (reply == NULL) {
    g_object_unref(bus);
    return NV_NOTIFICATIONS_LINUX_OK;
  }

  gboolean has_owner = FALSE;
  if (g_variant_is_of_type(reply, G_VARIANT_TYPE("(b)"))) g_variant_get(reply, "(b)", &has_owner);
  g_variant_unref(reply);

  *out_perm = (has_owner || nv_linux_is_activatable(bus))
                  ? NV_NOTIFICATIONS_LINUX_PERM_GRANTED
                  : NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;
  g_object_unref(bus);
  return NV_NOTIFICATIONS_LINUX_OK;
}

static gchar* nv_linux_build_body(
    const uint8_t* sub, size_t sub_len, const uint8_t* body, size_t body_len) {
  if (sub == NULL || sub_len == 0u) {
    return (body_len > 0u) ? g_strndup((const gchar*)body, (gsize)body_len) : g_strdup("");
  }
  size_t combined_len = sub_len + (body_len > 0u ? 1u + body_len : 0u);
  gchar* out = (gchar*)g_try_malloc(combined_len + 1u);
  if (out == NULL) return NULL;
  memcpy(out, sub, sub_len);
  if (body_len > 0u) {
    out[sub_len] = '\n';
    memcpy(out + sub_len + 1u, body, body_len);
  }
  out[combined_len] = '\0';
  return out;
}

int32_t nv_notifications_linux_show(
    NvNotificationsLinuxHost* host,
    const NvNotificationsLinuxShowRequest* req) {
  if (host == NULL || req == NULL ||
      (req->action_count > 0u && (req->action_ptrs == NULL || req->action_lens == NULL)) ||
      !nv_notif_validate_show_fields(
          req->id, req->id_len, req->title, req->title_len, req->body, req->body_len,
          req->subtitle, req->subtitle_len, req->tag, req->tag_len,
          req->action_ptrs, req->action_lens, req->action_count)) {
    return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  }
  uint8_t title_buf[NV_MAX_NOTIFICATION_TITLE_BYTES];
  uint8_t body_buf[NV_MAX_NOTIFICATION_BODY_BYTES];
  uint8_t sub_buf[NV_MAX_NOTIFICATION_SUBTITLE_BYTES];
  size_t title_len = 0u, body_len = 0u, sub_len = 0u;
  if (!nv_notif_sanitize_single_line(req->title, req->title_len, title_buf, sizeof(title_buf), &title_len) ||
      !nv_notif_sanitize_body(req->body, req->body_len, body_buf, sizeof(body_buf), &body_len) ||
      !nv_notif_sanitize_single_line(req->subtitle, req->subtitle_len, sub_buf, sizeof(sub_buf), &sub_len)) {
    return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  }
  if (!nv_notif_has_visible_content(sub_buf, sub_len)) sub_len = 0u;

  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;

  gchar* title = g_strndup((const gchar*)title_buf, (gsize)title_len);
  gchar* full_body = nv_linux_build_body(sub_buf, sub_len, body_buf, body_len);
  if (title == NULL || full_body == NULL) {
    g_free(title);
    g_free(full_body);
    g_object_unref(bus);
    return NV_NOTIFICATIONS_LINUX_INTERNAL_ERROR;
  }

  GVariantBuilder actions;
  g_variant_builder_init(&actions, G_VARIANT_TYPE("as"));
  g_variant_builder_add(&actions, "s", "default");
  g_variant_builder_add(&actions, "s", "");
  for (size_t i = 0u; i < req->action_count; ++i) {
    char key[32];
    uint8_t act_buf[NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES];
    size_t act_len = 0u;
    if (!nv_notif_sanitize_single_line(
            req->action_ptrs[i], req->action_lens[i], act_buf, sizeof(act_buf), &act_len)) {
      g_variant_builder_clear(&actions);
      g_free(title);
      g_free(full_body);
      g_object_unref(bus);
      return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
    }
    (void)snprintf(key, sizeof(key), "%s%zu", NV_LINUX_ACTION_PREFIX, i);
    gchar* label = g_strndup((const gchar*)act_buf, (gsize)act_len);
    if (label != NULL) {
      g_variant_builder_add(&actions, "s", key);
      g_variant_builder_add(&actions, "s", label);
      g_free(label);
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
    gchar* tag = g_strndup((const gchar*)req->tag, (gsize)req->tag_len);
    if (tag != NULL) {
      g_variant_builder_add(&hints, "{sv}", "x-nv-tag", g_variant_new_string(tag));
      g_free(tag);
    }
  }

  const char* app_name = g_get_prgname();
  if (app_name == NULL || app_name[0] == '\0') app_name = "NativeView";

  /* Hold `op_mu` across lookup + `Notify` + upsert to prevent TOCTOU duplicate notifications. */
  pthread_mutex_lock(&host->op_mu);
  pthread_mutex_lock(&host->mu);
  uint32_t replaces_id = nv_linux_find_or_remove_id_locked(host, req->id, req->id_len, 0);
  pthread_mutex_unlock(&host->mu);

  GVariant* params = g_variant_new(
      "(susssasa{sv}i)", app_name, (guint32)replaces_id, "", title, full_body,
      &actions, &hints, (gint32)-1);

  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_PATH, NV_LINUX_DBUS_IFACE,
      "Notify", params, G_VARIANT_TYPE("(u)"), G_DBUS_CALL_FLAGS_NONE, 2000, NULL, &err);

  int32_t rc = NV_NOTIFICATIONS_LINUX_IO_ERROR;
  if (reply != NULL) {
    guint32 new_dbus_id = 0u;
    if (g_variant_is_of_type(reply, G_VARIANT_TYPE("(u)"))) g_variant_get(reply, "(u)", &new_dbus_id);
    g_variant_unref(reply);
    if (new_dbus_id != 0u) {
      pthread_mutex_lock(&host->mu);
      nv_linux_upsert_locked(host, req->id, req->id_len, (uint32_t)new_dbus_id);
      pthread_mutex_unlock(&host->mu);
    }
    rc = NV_NOTIFICATIONS_LINUX_OK;
  } else if (err != NULL) {
    g_error_free(err);
  }
  pthread_mutex_unlock(&host->op_mu);
  g_free(title);
  g_free(full_body);
  g_object_unref(bus);
  return rc;
}

int32_t nv_notifications_linux_cancel(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) {
    return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  }

  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;

  pthread_mutex_lock(&host->op_mu);
  pthread_mutex_lock(&host->mu);
  uint32_t dbus_id = nv_linux_find_or_remove_id_locked(host, id, id_len, 1);
  pthread_mutex_unlock(&host->mu);

  int32_t rc = NV_NOTIFICATIONS_LINUX_OK;
  if (dbus_id != 0u) {
    GError* err = NULL;
    GVariant* reply = g_dbus_connection_call_sync(
        bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_PATH, NV_LINUX_DBUS_IFACE,
        "CloseNotification", g_variant_new("(u)", (guint32)dbus_id), NULL,
        G_DBUS_CALL_FLAGS_NONE, 1500, NULL, &err);
    if (reply != NULL) g_variant_unref(reply);
    if (err != NULL) { g_error_free(err); rc = NV_NOTIFICATIONS_LINUX_IO_ERROR; }
  }
  pthread_mutex_unlock(&host->op_mu);
  g_object_unref(bus);
  return rc;
}

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;

  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;

  uint32_t ids[NV_MAX_NOTIFICATION_PENDING_EVENTS];
  size_t count = 0u;
  pthread_mutex_lock(&host->op_mu);
  pthread_mutex_lock(&host->mu);
  for (size_t i = 0u; i < host->count; ++i) {
    ids[count++] = host->entries[i].dbus_id;
    g_free(host->entries[i].id);
  }
  host->count = 0u;
  pthread_mutex_unlock(&host->mu);

  for (size_t i = 0u; i < count; ++i) {
    GError* err = NULL;
    GVariant* reply = g_dbus_connection_call_sync(
        bus, NV_LINUX_DBUS_BUS, NV_LINUX_DBUS_PATH, NV_LINUX_DBUS_IFACE,
        "CloseNotification", g_variant_new("(u)", (guint32)ids[i]), NULL,
        G_DBUS_CALL_FLAGS_NONE, 1500, NULL, &err);
    if (reply != NULL) g_variant_unref(reply);
    if (err != NULL) g_error_free(err);
  }
  pthread_mutex_unlock(&host->op_mu);
  g_object_unref(bus);
  return NV_NOTIFICATIONS_LINUX_OK;
}

#else

struct NvNotificationsLinuxHost { int unused; };

NvNotificationsLinuxHost* nv_notifications_linux_create(
    nv_notifications_linux_event_cb on_event, void* ctx) {
  (void)on_event; (void)ctx;
  return (NvNotificationsLinuxHost*)calloc(1u, sizeof(NvNotificationsLinuxHost));
}

void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host) { free(host); }

int32_t nv_notifications_linux_check_permission(NvNotificationsLinuxHost* host, uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_show(
    NvNotificationsLinuxHost* host, const NvNotificationsLinuxShowRequest* req) {
  if (host == NULL || req == NULL ||
      (req->action_count > 0u && (req->action_ptrs == NULL || req->action_lens == NULL)) ||
      !nv_notif_validate_show_fields(
          req->id, req->id_len, req->title, req->title_len, req->body, req->body_len,
          req->subtitle, req->subtitle_len, req->tag, req->tag_len,
          req->action_ptrs, req->action_lens, req->action_count)) {
    return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  }
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_cancel(
    NvNotificationsLinuxHost* host, const uint8_t* id, size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) {
    return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  }
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

#endif
