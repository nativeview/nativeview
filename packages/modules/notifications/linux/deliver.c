/* Delivery, cancellation, listing, launcher badge, and the scheduler timer of the Linux core. */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)
#include "internal.h"

#include <string.h>

#define NV_LINUX_CALL_TIMEOUT_MS 2000

static int64_t nv_linux_now_ms(void) { return g_get_real_time() / 1000; }

static int nv_linux_call(NvNotificationsLinuxHost* host, GDBusConnection* bus, const char* name,
                         const char* path, const char* iface, const char* method,
                         GVariant* params, const char* reply_type, GVariant** out_reply) {
  GVariant* reply = g_dbus_connection_call_sync(
      bus, name, path, iface, method, params, reply_type ? G_VARIANT_TYPE(reply_type) : NULL,
      G_DBUS_CALL_FLAGS_NONE, NV_LINUX_CALL_TIMEOUT_MS, host->bus_cancel, NULL);
  if (reply == NULL) return 0;
  if (out_reply != NULL) {
    *out_reply = reply;
  } else {
    g_variant_unref(reply);
  }
  return 1;
}

static int32_t nv_linux_emit_badge(NvNotificationsLinuxHost* host, GDBusConnection* bus,
                                   uint32_t count, int visible) {
  if (host->desktop_id == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  gchar* path = nv_linux_launcher_path(host->desktop_id);
  const gboolean ok = g_dbus_connection_emit_signal(
      bus, NULL, path, NV_LINUX_LAUNCHER_IFACE, "Update",
      nv_linux_launcher_build_update(host->desktop_id, count, visible), NULL);
  g_free(path);
  return ok ? NV_NOTIFICATIONS_LINUX_OK : NV_NOTIFICATIONS_LINUX_IO_ERROR;
}

/* Closes a tracked notification on the server it was delivered through. */
static void nv_linux_withdraw(NvNotificationsLinuxHost* host, GDBusConnection* bus,
                              const NvLinuxTracked* t) {
  if (t->via_portal) {
    gchar* id = g_strndup((const gchar*)t->owned.req.id.ptr, (gsize)t->owned.req.id.len);
    (void)nv_linux_call(host, bus, NV_LINUX_PORTAL_BUS, NV_LINUX_PORTAL_PATH, NV_LINUX_PORTAL_IFACE,
                        "RemoveNotification", g_variant_new("(s)", id), NULL, NULL);
    g_free(id);
  } else if (t->server_id != 0u) {
    (void)nv_linux_call(host, bus, NV_LINUX_FDO_BUS, NV_LINUX_FDO_PATH, NV_LINUX_FDO_IFACE,
                        "CloseNotification", g_variant_new("(u)", (guint32)t->server_id), NULL,
                        NULL);
  }
}

/* Delivers `r` now through the probed backend and tracks it. Caller holds `op_mu`. */
static int32_t nv_linux_deliver(NvNotificationsLinuxHost* host, GDBusConnection* bus,
                                const NvLinuxOwnedRequest* r) {
  const NvNotifCShowRequest* req = &r->req;
  uint32_t server_id = 0u;
  int delivered = 0;
  if (req->live != NULL) {
    pthread_mutex_lock(&host->mu);
    const int stale = nv_linux_tracker_is_stale_live(&host->tracker, req);
    pthread_mutex_unlock(&host->mu);
    if (stale) return NV_NOTIFICATIONS_LINUX_OK;
  }
  if (host->backend == NV_NOTIFICATIONS_LINUX_BACKEND_FREEDESKTOP) {
    pthread_mutex_lock(&host->mu);
    const long idx = nv_linux_tracker_find(&host->tracker, req->id.ptr, req->id.len);
    const NvLinuxFdoOptions opts = {
        host->app_name, host->desktop_id,
        (idx >= 0 && !host->tracker.entries[idx].via_portal) ? host->tracker.entries[idx].server_id
                                                             : 0u,
        host->fdo_body_markup};
    pthread_mutex_unlock(&host->mu);
    GVariant* reply = NULL;
    if (nv_linux_call(host, bus, NV_LINUX_FDO_BUS, NV_LINUX_FDO_PATH, NV_LINUX_FDO_IFACE, "Notify",
                      nv_linux_fdo_build_notify(req, &opts), "(u)", &reply)) {
      g_variant_get(reply, "(u)", &server_id);
      g_variant_unref(reply);
      delivered = server_id != 0u;
    }
  } else if (host->backend == NV_NOTIFICATIONS_LINUX_BACKEND_PORTAL) {
    GBytes* icon = nv_linux_load_icon(req->image_uri);
    delivered = nv_linux_call(host, bus, NV_LINUX_PORTAL_BUS, NV_LINUX_PORTAL_PATH,
                              NV_LINUX_PORTAL_IFACE, "AddNotification",
                              nv_linux_portal_build_add(req, &host->portal, icon), NULL,
                              NULL);
    if (icon != NULL) g_bytes_unref(icon);
  } else {
    return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  }
  if (!delivered) return NV_NOTIFICATIONS_LINUX_IO_ERROR;

  NvLinuxOwnedRequest copy;
  if (nv_linux_request_dup(r, &copy)) {
    NvLinuxTracked evicted;
    pthread_mutex_lock(&host->mu);
    const int had_evicted = nv_linux_tracker_upsert(
        &host->tracker, &copy, server_id,
        host->backend == NV_NOTIFICATIONS_LINUX_BACKEND_PORTAL ? 1u : 0u, &evicted);
    pthread_mutex_unlock(&host->mu);
    if (had_evicted) nv_linux_request_free(&evicted.owned);
  }
  if (req->has_badge) (void)nv_linux_emit_badge(host, bus, req->badge, 1);
  return NV_NOTIFICATIONS_LINUX_OK;
}

/* ---- Scheduler timer (worker thread only) ---- */

static gboolean nv_linux_on_timer(gpointer data);

void nv_linux_timer_stop(NvNotificationsLinuxHost* host) {
  if (host->timer == NULL) return;
  g_source_destroy(host->timer);
  g_source_unref(host->timer);
  host->timer = NULL;
}

static void nv_linux_timer_arm(NvNotificationsLinuxHost* host) {
  nv_linux_timer_stop(host);
  pthread_mutex_lock(&host->mu);
  const int64_t delay = host->shutting_down
                            ? -1 : nv_linux_schedule_arm_delay(&host->schedule, nv_linux_now_ms());
  pthread_mutex_unlock(&host->mu);
  if (delay < 0) return;
  host->timer = g_timeout_source_new((guint)delay);
  g_source_set_callback(host->timer, nv_linux_on_timer, host, NULL);
  g_source_attach(host->timer, host->main_ctx);
}

static gboolean nv_linux_on_timer(gpointer data) {
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)data;
  NvLinuxOwnedRequest due[NV_LINUX_SCHEDULE_CAP];
  /* `op_mu` spans pop + delivery (lock order `op_mu` -> `mu`), so a concurrent `cancel` either
   * removes the schedule before it is popped or closes the notification after it is delivered. */
  pthread_mutex_lock(&host->op_mu);
  pthread_mutex_lock(&host->mu);
  const size_t n =
      nv_linux_schedule_pop_due(&host->schedule, nv_linux_now_ms(), due, NV_LINUX_SCHEDULE_CAP);
  GDBusConnection* bus = host->bus != NULL ? g_object_ref(host->bus) : NULL;
  pthread_mutex_unlock(&host->mu);
  for (size_t i = 0u; i < n; ++i) {
    if (bus != NULL && !nv_linux_stopping(host)) (void)nv_linux_deliver(host, bus, &due[i]);
    nv_linux_request_free(&due[i]);
  }
  pthread_mutex_unlock(&host->op_mu);
  if (bus != NULL) g_object_unref(bus);
  /* Re-arm with a fresh source; this one is finished. */
  g_source_unref(host->timer);
  host->timer = NULL;
  nv_linux_timer_arm(host);
  return G_SOURCE_REMOVE;
}

static gboolean nv_linux_rearm_cb(gpointer data) {
  nv_linux_timer_arm((NvNotificationsLinuxHost*)data);
  return G_SOURCE_REMOVE;
}

static void nv_linux_timer_kick(NvNotificationsLinuxHost* host) {
  g_main_context_invoke(host->main_ctx, nv_linux_rearm_cb, host);
}

/* ---- Public API ---- */

int32_t nv_notifications_linux_show(NvNotificationsLinuxHost* host, const NvNotifCShowRequest* req) {
  NvLinuxOwnedRequest owned;
  if (host == NULL || !nv_linux_request_clone(req, &owned)) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  int32_t rc = NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  if (bus != NULL && host->backend != NV_NOTIFICATIONS_LINUX_BACKEND_NONE) {
    if (nv_linux_schedule_is_deferred(&owned.req)) {
      const int64_t first = nv_linux_schedule_first_fire(&owned.req.trigger, nv_linux_now_ms());
      rc = NV_NOTIFICATIONS_LINUX_INVALID_ARG;
      if (first >= 0) {
        /* Scheduling an id replaces it everywhere: withdraw a delivered notification with it. */
        pthread_mutex_lock(&host->op_mu);
        pthread_mutex_lock(&host->mu);
        const long idx = nv_linux_tracker_find(&host->tracker, owned.req.id.ptr, owned.req.id.len);
        NvLinuxTracked taken;
        if (idx >= 0) nv_linux_tracker_take(&host->tracker, (size_t)idx, &taken);
        nv_linux_schedule_upsert(&host->schedule, &owned, first);
        pthread_mutex_unlock(&host->mu);
        if (idx >= 0) {
          nv_linux_withdraw(host, bus, &taken);
          nv_linux_request_free(&taken.owned);
        }
        pthread_mutex_unlock(&host->op_mu);
        nv_linux_timer_kick(host);
        rc = NV_NOTIFICATIONS_LINUX_OK;
      }
    } else {
      pthread_mutex_lock(&host->op_mu);
      pthread_mutex_lock(&host->mu);
      const int was_pending =
          nv_linux_schedule_remove(&host->schedule, owned.req.id.ptr, owned.req.id.len);
      pthread_mutex_unlock(&host->mu);
      rc = nv_linux_deliver(host, bus, &owned);
      pthread_mutex_unlock(&host->op_mu);
      if (was_pending) nv_linux_timer_kick(host);
    }
  }
  nv_linux_request_free(&owned);
  if (bus != NULL) g_object_unref(bus);
  return rc;
}

int32_t nv_notifications_linux_cancel(NvNotificationsLinuxHost* host, const uint8_t* id,
                                      size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  pthread_mutex_lock(&host->op_mu);
  pthread_mutex_lock(&host->mu);
  const int was_pending = nv_linux_schedule_remove(&host->schedule, id, id_len);
  const long idx = nv_linux_tracker_find(&host->tracker, id, id_len);
  NvLinuxTracked taken;
  if (idx >= 0) nv_linux_tracker_take(&host->tracker, (size_t)idx, &taken);
  pthread_mutex_unlock(&host->mu);
  if (idx >= 0) {
    nv_linux_withdraw(host, bus, &taken);
    nv_linux_request_free(&taken.owned);
  }
  pthread_mutex_unlock(&host->op_mu);
  if (was_pending) nv_linux_timer_kick(host);
  g_object_unref(bus);
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  NvLinuxTracked* taken = (NvLinuxTracked*)g_malloc(sizeof(NvLinuxTracked) * NV_LINUX_TRACKER_CAP);
  pthread_mutex_lock(&host->op_mu);
  pthread_mutex_lock(&host->mu);
  nv_linux_schedule_clear(&host->schedule);
  size_t n = 0u;
  while (host->tracker.count > 0u) nv_linux_tracker_take(&host->tracker, 0u, &taken[n++]);
  pthread_mutex_unlock(&host->mu);
  for (size_t i = 0u; i < n; ++i) {
    nv_linux_withdraw(host, bus, &taken[i]);
    nv_linux_request_free(&taken[i].owned);
  }
  pthread_mutex_unlock(&host->op_mu);
  g_free(taken);
  nv_linux_timer_kick(host);
  g_object_unref(bus);
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_list_pending(NvNotificationsLinuxHost* host, NvNotifCPendingCb visit,
                                            void* ctx) {
  if (host == NULL || visit == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  pthread_mutex_lock(&host->mu);
  for (size_t i = 0u; i < host->schedule.count; ++i) {
    NvNotifCPendingInfo info;
    nv_linux_schedule_info(&host->schedule, i, &info);
    visit(ctx, &info);
  }
  pthread_mutex_unlock(&host->mu);
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_list_delivered(NvNotificationsLinuxHost* host, NvNotifCIdCb visit,
                                              void* ctx) {
  if (host == NULL || visit == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  pthread_mutex_lock(&host->mu);
  for (size_t i = 0u; i < host->tracker.count; ++i) {
    const NvNotifCStr id = host->tracker.entries[i].owned.req.id;
    visit(ctx, id.ptr, id.len);
  }
  pthread_mutex_unlock(&host->mu);
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_set_badge(NvNotificationsLinuxHost* host, uint32_t count,
                                         uint8_t visible) {
  if (host == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  const int32_t rc = nv_linux_emit_badge(host, bus, count, visible != 0u);
  g_object_unref(bus);
  return rc;
}

#endif /* NV_NOTIFICATIONS_LINUX_HAS_GIO */
