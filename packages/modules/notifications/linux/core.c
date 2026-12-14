/* Linux notifications core lifecycle: the dedicated GLib worker thread (session bus, backend
 * probing, signal routing, scheduler timer) plus capability / permission queries. */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <nv/notifications/linux/core.h>

#include <stdlib.h>
#include <string.h>

#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)
#include <stdatomic.h>

#include "internal.h"

#define NV_LINUX_PROBE_TIMEOUT_MS 1500

static GVariant* nv_linux_call_dbus(GDBusConnection* bus, const char* method, GVariant* params,
                                    const char* reply_type, GCancellable* cancel) {
  return g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", method, params,
      G_VARIANT_TYPE(reply_type), G_DBUS_CALL_FLAGS_NONE, NV_LINUX_PROBE_TIMEOUT_MS, cancel, NULL);
}

static int nv_linux_name_available(GDBusConnection* bus, const char* name, GCancellable* cancel) {
  GVariant* reply =
      nv_linux_call_dbus(bus, "NameHasOwner", g_variant_new("(s)", name), "(b)", cancel);
  gboolean owned = FALSE;
  if (reply != NULL) {
    g_variant_get(reply, "(b)", &owned);
    g_variant_unref(reply);
  }
  if (owned) return 1;
  reply = nv_linux_call_dbus(bus, "ListActivatableNames", NULL, "(as)", cancel);
  if (reply == NULL) return 0;
  int found = 0;
  GVariantIter* iter = NULL;
  const gchar* candidate = NULL;
  g_variant_get(reply, "(as)", &iter);
  while (!found && g_variant_iter_next(iter, "&s", &candidate)) found = (strcmp(candidate, name) == 0);
  g_variant_iter_free(iter);
  g_variant_unref(reply);
  return found;
}

/* Reads a portal `Notification` property (new reference), or NULL. */
static GVariant* nv_linux_portal_property(GDBusConnection* bus, const char* name,
                                          GCancellable* cancel) {
  GVariant* reply = g_dbus_connection_call_sync(
      bus, NV_LINUX_PORTAL_BUS, NV_LINUX_PORTAL_PATH, "org.freedesktop.DBus.Properties", "Get",
      g_variant_new("(ss)", NV_LINUX_PORTAL_IFACE, name), G_VARIANT_TYPE("(v)"),
      G_DBUS_CALL_FLAGS_NONE, NV_LINUX_PROBE_TIMEOUT_MS, cancel, NULL);
  if (reply == NULL) return NULL;
  GVariant* value = NULL;
  g_variant_get(reply, "(v)", &value);
  g_variant_unref(reply);
  return value;
}

static uint32_t nv_linux_portal_version(GDBusConnection* bus, GCancellable* cancel) {
  GVariant* value = nv_linux_portal_property(bus, "version", cancel);
  if (value == NULL) return 0u;
  const uint32_t version = g_variant_is_of_type(value, G_VARIANT_TYPE_UINT32)
                               ? g_variant_get_uint32(value) : 0u;
  g_variant_unref(value);
  return version;
}

/* Chooses the delivery backend: sandboxed apps prefer the portal, classic desktops prefer
 * `org.freedesktop.Notifications`, each falling back to the other when absent. */
static void nv_linux_probe(NvNotificationsLinuxHost* host, GDBusConnection* bus) {
  GCancellable* cancel = host->bus_cancel;
  const int fdo = nv_linux_name_available(bus, NV_LINUX_FDO_BUS, cancel);
  host->portal.version = nv_linux_name_available(bus, NV_LINUX_PORTAL_BUS, cancel)
                             ? nv_linux_portal_version(bus, cancel) : 0u;
  const int portal = host->portal.version > 0u;
  if (host->prefer_portal) {
    host->backend = portal ? NV_NOTIFICATIONS_LINUX_BACKEND_PORTAL
                           : (fdo ? NV_NOTIFICATIONS_LINUX_BACKEND_FREEDESKTOP
                                  : NV_NOTIFICATIONS_LINUX_BACKEND_NONE);
  } else {
    host->backend = fdo ? NV_NOTIFICATIONS_LINUX_BACKEND_FREEDESKTOP
                        : (portal ? NV_NOTIFICATIONS_LINUX_BACKEND_PORTAL
                                  : NV_NOTIFICATIONS_LINUX_BACKEND_NONE);
  }
  if (host->backend == NV_NOTIFICATIONS_LINUX_BACKEND_PORTAL && host->portal.version >= 2u) {
    GVariant* options = nv_linux_portal_property(bus, "SupportedOptions", cancel);
    host->portal.inline_reply = nv_linux_portal_parse_supported(options);
    if (options != NULL) g_variant_unref(options);
  }
  if (host->backend == NV_NOTIFICATIONS_LINUX_BACKEND_FREEDESKTOP) {
    GVariant* caps = g_dbus_connection_call_sync(
        bus, NV_LINUX_FDO_BUS, NV_LINUX_FDO_PATH, NV_LINUX_FDO_IFACE, "GetCapabilities", NULL,
        G_VARIANT_TYPE("(as)"), G_DBUS_CALL_FLAGS_NONE, NV_LINUX_PROBE_TIMEOUT_MS, cancel, NULL);
    nv_linux_fdo_parse_caps(caps, &host->fdo_actions, &host->fdo_body_markup);
    if (caps != NULL) g_variant_unref(caps);
  }
}

void nv_linux_emit_event(NvNotificationsLinuxHost* host, const NvNotifCEvent* event) {
  pthread_mutex_lock(&host->mu);
  NvNotifCEventCb cb = host->shutting_down ? NULL : host->cbs.on_event;
  void* ctx = host->cbs.ctx;
  pthread_mutex_unlock(&host->mu);
  if (cb != NULL) cb(ctx, event);
}

/* Emits the activation of `key` (with an optional inline `reply`) on tracked entry `idx`. When
 * `take`, the entry is removed afterwards; otherwise it is marked activated. */
static void nv_linux_emit_activation_locked_then_unlock(NvNotificationsLinuxHost* host, long idx,
                                                        const char* key, GVariant* reply,
                                                        int take) {
  NvLinuxOwnedRequest copy;
  uint32_t action_index = 0u;
  int ok = 0;
  if (idx >= 0 && nv_linux_parse_action_key(key, host->tracker.entries[idx].owned.req.action_count,
                                            &action_index)) {
    if (take) {
      NvLinuxTracked taken;
      nv_linux_tracker_take(&host->tracker, (size_t)idx, &taken);
      copy = taken.owned;
      ok = 1;
    } else {
      host->tracker.entries[idx].activated = 1u;
      ok = nv_linux_request_dup(&host->tracker.entries[idx].owned, &copy);
    }
  }
  pthread_mutex_unlock(&host->mu);
  if (!ok) return;
  gsize reply_len = 0u;
  const gchar* text = reply != NULL ? g_variant_get_string(reply, &reply_len) : NULL;
  uint8_t reply_buf[NV_LINUX_REPLY_CAP];
  NvNotifCEvent ev;
  nv_linux_make_activation(&copy, action_index, (const uint8_t*)text, (size_t)reply_len, reply_buf,
                           &ev);
  nv_linux_emit_event(host, &ev);
  nv_linux_request_free(&copy);
}

static void nv_linux_on_fdo_action(GDBusConnection* conn, const gchar* sender, const gchar* path,
                                   const gchar* iface, const gchar* signal, GVariant* params,
                                   gpointer user_data) {
  (void)conn; (void)sender; (void)path; (void)iface; (void)signal;
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  if (!g_variant_is_of_type(params, G_VARIANT_TYPE("(us)"))) return;
  guint32 server_id = 0u;
  const gchar* key = NULL;
  g_variant_get(params, "(u&s)", &server_id, &key);
  pthread_mutex_lock(&host->mu);
  nv_linux_emit_activation_locked_then_unlock(
      host, nv_linux_tracker_find_server(&host->tracker, server_id), key, NULL, 0);
}

static void nv_linux_on_fdo_closed(GDBusConnection* conn, const gchar* sender, const gchar* path,
                                   const gchar* iface, const gchar* signal, GVariant* params,
                                   gpointer user_data) {
  (void)conn; (void)sender; (void)path; (void)iface; (void)signal;
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  if (!g_variant_is_of_type(params, G_VARIANT_TYPE("(uu)"))) return;
  guint32 server_id = 0u;
  guint32 reason = 0u;
  g_variant_get(params, "(uu)", &server_id, &reason);
  pthread_mutex_lock(&host->mu);
  const long idx = nv_linux_tracker_find_server(&host->tracker, server_id);
  NvLinuxTracked taken;
  memset(&taken, 0, sizeof(taken));
  if (idx >= 0) nv_linux_tracker_take(&host->tracker, (size_t)idx, &taken);
  pthread_mutex_unlock(&host->mu);
  if (idx < 0) return;
  /* Only an explicit user dismissal is `Dismissed`: expiry (1) and `CloseNotification` (3) are
   * not, and servers close a notification after an action fired (already reported as a click). */
  if (reason == NV_LINUX_FDO_CLOSED_DISMISSED && !taken.activated) {
    NvNotifCEvent ev;
    nv_linux_make_event(&taken.owned, NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED,
                        NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX, &ev);
    nv_linux_emit_event(host, &ev);
  }
  nv_linux_request_free(&taken.owned);
}

static void nv_linux_on_portal_action(GDBusConnection* conn, const gchar* sender,
                                      const gchar* path, const gchar* iface, const gchar* signal,
                                      GVariant* params, gpointer user_data) {
  (void)conn; (void)sender; (void)path; (void)iface; (void)signal;
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  const char* id = NULL;
  const char* action = NULL;
  GVariant* reply = NULL;
  if (nv_linux_portal_parse_action(params, &id, &action, &reply)) {
    pthread_mutex_lock(&host->mu);
    long idx = nv_linux_tracker_find(&host->tracker, (const uint8_t*)id, strlen(id));
    if (idx >= 0 && !host->tracker.entries[idx].via_portal) idx = -1;
    /* The portal withdraws an activated notification and has no close signal: stop tracking. */
    nv_linux_emit_activation_locked_then_unlock(host, idx, action, reply, 1);
  }
  if (reply != NULL) g_variant_unref(reply);
}

static guint nv_linux_subscribe(NvNotificationsLinuxHost* host, GDBusConnection* bus,
                                const char* sender, const char* iface, const char* member,
                                const char* path, GDBusSignalCallback cb) {
  return g_dbus_connection_signal_subscribe(bus, sender, iface, member, path, NULL,
                                            G_DBUS_SIGNAL_FLAGS_NONE, cb, host, NULL);
}

/* Dedicated GLib worker owning `main_ctx`: connects, probes, subscribes, and iterates the context
 * until `destroy` sets `shutting_down`; unsubscribes before exiting so zero callbacks run after
 * join, then drops its host reference. */
static void* nv_linux_worker_thread(void* arg) {
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)arg;
  g_main_context_push_thread_default(host->main_ctx);
  /* A private session-bus connection rather than the process-wide singleton: it is closed
   * cleanly on destroy (no last-reference finalization racing GDBus's I/O thread), never takes the
   * app down with exit-on-close, and keeps our signal subscriptions off the app's connection. */
  gchar* address = g_dbus_address_get_for_bus_sync(G_BUS_TYPE_SESSION, host->bus_cancel, NULL);
  GDBusConnection* bus =
      address == NULL ? NULL
                      : g_dbus_connection_new_for_address_sync(
                            address,
                            G_DBUS_CONNECTION_FLAGS_AUTHENTICATION_CLIENT |
                                G_DBUS_CONNECTION_FLAGS_MESSAGE_BUS_CONNECTION,
                            NULL, host->bus_cancel, NULL);
  g_free(address);
  if (bus != NULL) {
    nv_linux_probe(host, bus);
    host->fdo_action_sub = nv_linux_subscribe(host, bus, NV_LINUX_FDO_BUS, NV_LINUX_FDO_IFACE,
                                              "ActionInvoked", NV_LINUX_FDO_PATH,
                                              nv_linux_on_fdo_action);
    host->fdo_closed_sub = nv_linux_subscribe(host, bus, NV_LINUX_FDO_BUS, NV_LINUX_FDO_IFACE,
                                              "NotificationClosed", NV_LINUX_FDO_PATH,
                                              nv_linux_on_fdo_closed);
    host->portal_action_sub = nv_linux_subscribe(host, bus, NV_LINUX_PORTAL_BUS,
                                                 NV_LINUX_PORTAL_IFACE, "ActionInvoked",
                                                 NV_LINUX_PORTAL_PATH, nv_linux_on_portal_action);
    nv_linux_push_init(host, bus);
  }

  pthread_mutex_lock(&host->mu);
  host->bus = bus;
  host->worker_ready = 1;
  pthread_cond_broadcast(&host->cond);
  pthread_mutex_unlock(&host->mu);

  /* `destroy` sets `shutting_down` and wakes the context, so there is no lost-quit window between
   * startup and the first iteration (unlike `g_main_loop_quit` before `g_main_loop_run`). */
  while (bus != NULL && !nv_linux_stopping(host)) g_main_context_iteration(host->main_ctx, TRUE);

  nv_linux_timer_stop(host);
  if (bus != NULL) {
    nv_linux_push_shutdown(host, bus);
    g_dbus_connection_signal_unsubscribe(bus, host->fdo_action_sub);
    g_dbus_connection_signal_unsubscribe(bus, host->fdo_closed_sub);
    g_dbus_connection_signal_unsubscribe(bus, host->portal_action_sub);
    while (g_main_context_iteration(host->main_ctx, FALSE)) {}
  }
  pthread_mutex_lock(&host->mu);
  host->bus = NULL;
  pthread_mutex_unlock(&host->mu);
  if (bus != NULL) {
    (void)g_dbus_connection_close_sync(bus, NULL, NULL);
    g_object_unref(bus);
  }
  g_main_context_pop_thread_default(host->main_ctx);
  nv_linux_host_release(host);
  return NULL;
}

GDBusConnection* nv_linux_acquire_bus(NvNotificationsLinuxHost* host) {
  pthread_mutex_lock(&host->mu);
  while (!host->worker_ready && !host->shutting_down) pthread_cond_wait(&host->cond, &host->mu);
  GDBusConnection* bus = (!host->shutting_down) ? host->bus : NULL;
  if (bus != NULL) g_object_ref(bus);
  pthread_mutex_unlock(&host->mu);
  return bus;
}

static void nv_linux_host_free(NvNotificationsLinuxHost* host) {
  nv_linux_tracker_clear(&host->tracker);
  nv_linux_schedule_clear(&host->schedule);
  g_free(host->desktop_id);
  g_free(host->app_name);
  if (host->bus_cancel != NULL) g_object_unref(host->bus_cancel);
  if (host->main_ctx != NULL) g_main_context_unref(host->main_ctx);
  pthread_cond_destroy(&host->cond);
  pthread_mutex_destroy(&host->mu);
  pthread_mutex_destroy(&host->op_mu);
  free(host);
}

NvNotificationsLinuxHost* nv_notifications_linux_create(const NvNotifCHostCallbacks* callbacks) {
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
  if (callbacks != NULL) host->cbs = *callbacks;
  /* Read the environment on the creating thread (never concurrently with `setenv`). */
  const char* pref = g_getenv("NV_NOTIFICATIONS_BACKEND");
  host->prefer_portal = (pref != NULL && strcmp(pref, "portal") == 0) ||
                        ((pref == NULL || strcmp(pref, "freedesktop") != 0) &&
                         nv_linux_is_sandboxed());
  host->desktop_id = nv_linux_desktop_id();
  const char* name = g_get_application_name();
  host->app_name = g_strdup(name != NULL && name[0] != '\0' && g_utf8_validate(name, -1, NULL)
                                ? name : "NativeView");
  host->main_ctx = g_main_context_new();
  host->bus_cancel = g_cancellable_new();
  /* One reference for the caller, one for the worker; the last release frees the host. */
  atomic_init(&host->refs, 2);
  if (host->main_ctx == NULL || host->bus_cancel == NULL ||
      pthread_create(&host->worker, NULL, nv_linux_worker_thread, host) != 0) {
    nv_linux_host_free(host);
    return NULL;
  }
  return host;
}

void nv_linux_host_release(NvNotificationsLinuxHost* host) {
  if (atomic_fetch_sub(&host->refs, 1) == 1) nv_linux_host_free(host);
}

int nv_linux_stopping(NvNotificationsLinuxHost* host) {
  pthread_mutex_lock(&host->mu);
  const int stopping = host->shutting_down;
  pthread_mutex_unlock(&host->mu);
  return stopping;
}

void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host) {
  if (host == NULL) return;
  pthread_mutex_lock(&host->mu);
  host->shutting_down = 1;
  memset(&host->cbs, 0, sizeof(host->cbs)); /* Zero callbacks once `destroy` returns. */
  pthread_cond_broadcast(&host->cond);
  pthread_mutex_unlock(&host->mu);
  g_cancellable_cancel(host->bus_cancel);
  g_main_context_wakeup(host->main_ctx);
  if (pthread_equal(pthread_self(), host->worker)) {
    /* Called from a callback on the worker: it finishes its teardown and frees the host. */
    (void)pthread_detach(host->worker);
  } else {
    (void)pthread_join(host->worker, NULL);
  }
  nv_linux_host_release(host);
}

int32_t nv_notifications_linux_capabilities(
    NvNotificationsLinuxHost* host, NvHybridNotificationsCapabilities* out_caps) {
  if (host == NULL || out_caps == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  memset(out_caps, 0, sizeof(*out_caps));
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_OK;
  if (host->backend != NV_NOTIFICATIONS_LINUX_BACKEND_NONE) {
    const int portal = host->backend == NV_NOTIFICATIONS_LINUX_BACKEND_PORTAL;
    out_caps->supports_scheduling = 1u;
    out_caps->supports_repeating_schedule = 1u;
    out_caps->supports_action_buttons = (portal || host->fdo_actions) ? 1u : 0u;
    out_caps->max_actions =
        out_caps->supports_action_buttons ? (uint8_t)NV_MAX_NOTIFICATION_ACTIONS : 0u;
    out_caps->supports_attachments = 1u;
    out_caps->max_attachments = 1u;
    out_caps->supports_sandboxed_portal = portal ? 1u : 0u;
    out_caps->supports_inline_reply = (portal && host->portal.inline_reply) ? 1u : 0u;
    out_caps->live_surface = NV_HYBRID_LIVE_SURFACE_KIND_FREEDESKTOP_NOTIFICATION;
    out_caps->supports_live_promoted = false;
    out_caps->supports_live_progress = true;
    out_caps->supports_live_timer = false;
  }
  out_caps->supports_app_badge = host->desktop_id != NULL ? 1u : 0u;
  gchar* distributor = nv_linux_push_distributor(host, bus);
  out_caps->supports_remote_push = distributor != NULL;
  out_caps->push_transport = distributor != NULL ? NV_HYBRID_PUSH_TRANSPORT_KIND_UNIFIED_PUSH
                                                 : NV_HYBRID_PUSH_TRANSPORT_KIND_NONE;
  g_free(distributor);
  g_object_unref(bus);
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_check_permission(NvNotificationsLinuxHost* host, uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  if (host->backend != NV_NOTIFICATIONS_LINUX_BACKEND_NONE) {
    *out_perm = NV_NOTIFICATIONS_LINUX_PERM_GRANTED;
  }
  g_object_unref(bus);
  return NV_NOTIFICATIONS_LINUX_OK;
}

#else /* !NV_NOTIFICATIONS_LINUX_HAS_GIO: headless builds report Unsupported after validation. */

#include <nv/notifications/linux/model.h>

struct NvNotificationsLinuxHost { int unused; };

NvNotificationsLinuxHost* nv_notifications_linux_create(const NvNotifCHostCallbacks* callbacks) {
  (void)callbacks;
  return (NvNotificationsLinuxHost*)calloc(1u, sizeof(NvNotificationsLinuxHost));
}

void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host) { free(host); }

int32_t nv_notifications_linux_capabilities(
    NvNotificationsLinuxHost* host, NvHybridNotificationsCapabilities* out_caps) {
  if (host == NULL || out_caps == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  memset(out_caps, 0, sizeof(*out_caps));
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_check_permission(NvNotificationsLinuxHost* host, uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_show(NvNotificationsLinuxHost* host, const NvNotifCShowRequest* req) {
  if (host == NULL || !nv_linux_request_validate(req)) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_cancel(NvNotificationsLinuxHost* host, const uint8_t* id,
                                      size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host) {
  return host == NULL ? NV_NOTIFICATIONS_LINUX_INVALID_ARG : NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_list_pending(NvNotificationsLinuxHost* host, NvNotifCPendingCb visit,
                                            void* ctx) {
  (void)ctx;
  return (host == NULL || visit == NULL) ? NV_NOTIFICATIONS_LINUX_INVALID_ARG
                                         : NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_list_delivered(NvNotificationsLinuxHost* host, NvNotifCIdCb visit,
                                              void* ctx) {
  (void)ctx;
  return (host == NULL || visit == NULL) ? NV_NOTIFICATIONS_LINUX_INVALID_ARG
                                         : NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_set_badge(NvNotificationsLinuxHost* host, uint32_t count,
                                         uint8_t visible) {
  (void)count; (void)visible;
  return host == NULL ? NV_NOTIFICATIONS_LINUX_INVALID_ARG : NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_register_push(NvNotificationsLinuxHost* host, const uint8_t* vapid,
                                             size_t vapid_len, NvNotifCPushEndpointCb on_done,
                                             void* ctx) {
  (void)vapid; (void)vapid_len; (void)ctx;
  return (host == NULL || on_done == NULL) ? NV_NOTIFICATIONS_LINUX_INVALID_ARG
                                           : NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_unregister_push(NvNotificationsLinuxHost* host,
                                               NvNotifCPushEndpointCb on_done, void* ctx) {
  (void)ctx;
  return (host == NULL || on_done == NULL) ? NV_NOTIFICATIONS_LINUX_INVALID_ARG
                                           : NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
}

int32_t nv_notifications_linux_current_push(NvNotificationsLinuxHost* host,
                                            NvNotifCPushEndpointCb visit, void* ctx) {
  (void)ctx;
  return (host == NULL || visit == NULL) ? NV_NOTIFICATIONS_LINUX_INVALID_ARG
                                         : NV_NOTIFICATIONS_LINUX_NOT_FOUND;
}

#endif
