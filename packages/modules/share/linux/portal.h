/* Internal GIO XDG Desktop Portal helpers for `linux/core.c`. */
#ifndef NV_SHARE_LINUX_PORTAL_H
#define NV_SHARE_LINUX_PORTAL_H

#if defined(NV_SHARE_LINUX_HAS_GIO)

#include <gio/gio.h>
#include <gio/gunixfdlist.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef struct NvPortalWaitState {
  GMainLoop* loop;
  gboolean got_response;
  guint32 response_code;
} NvPortalWaitState;

static void nv_portal_on_response(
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
  NvPortalWaitState* st = (NvPortalWaitState*)user_data;
  if (st == NULL || st->got_response) return;
  guint32 code = 2u;
  if (parameters != NULL && g_variant_n_children(parameters) >= 1u) {
    g_variant_get_child(parameters, 0u, "u", &code);
  }
  st->response_code = code;
  st->got_response = TRUE;
  if (st->loop != NULL) g_main_loop_quit(st->loop);
}

static gboolean nv_portal_on_timeout(gpointer user_data) {
  NvPortalWaitState* st = (NvPortalWaitState*)user_data;
  if (st != NULL && st->loop != NULL) g_main_loop_quit(st->loop);
  return G_SOURCE_REMOVE;
}

static int nv_share_linux_portal_available(void) {
  GError* err = NULL;
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (bus == NULL) {
    if (err != NULL) g_error_free(err);
    return 0;
  }
  int available = 0;
  GVariant* has_owner = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
      "NameHasOwner", g_variant_new("(s)", "org.freedesktop.portal.Desktop"),
      G_VARIANT_TYPE("(b)"), G_DBUS_CALL_FLAGS_NONE, 1000, NULL, &err);
  if (has_owner != NULL) {
    gboolean owned = FALSE;
    g_variant_get(has_owner, "(b)", &owned);
    g_variant_unref(has_owner);
    if (owned) available = 1;
  } else if (err != NULL) {
    g_error_free(err);
    err = NULL;
  }
  if (!available) {
    GVariant* activatable = g_dbus_connection_call_sync(
        bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "ListActivatableNames", NULL, G_VARIANT_TYPE("(as)"),
        G_DBUS_CALL_FLAGS_NONE, 1000, NULL, &err);
    if (activatable != NULL) {
      GVariantIter* iter = NULL;
      const gchar* name = NULL;
      g_variant_get(activatable, "(as)", &iter);
      while (iter != NULL && g_variant_iter_next(iter, "&s", &name)) {
        if (strcmp(name, "org.freedesktop.portal.Desktop") == 0) {
          available = 1;
          break;
        }
      }
      if (iter != NULL) g_variant_iter_free(iter);
      g_variant_unref(activatable);
    } else if (err != NULL) {
      g_error_free(err);
    }
  }
  g_object_unref(bus);
  return available;
}

/* Subscribes to `org.freedesktop.portal.Request::Response` on the predicted request object path
 * before invoking `OpenURI`/`OpenFile` so the signal can never be missed. */
static int nv_portal_call_and_wait(
    const char* method,
    const char* uri,
    int fd,
    int32_t* out_status,
    uint8_t* out_outcome) {
  static _Atomic unsigned long long s_token_seq = 1u;
  GError* err = NULL;
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (bus == NULL) {
    if (err != NULL) g_error_free(err);
    return 0;
  }

  const gchar* unique = g_dbus_connection_get_unique_name(bus);
  if (unique == NULL || unique[0] != ':') {
    g_object_unref(bus);
    return 0;
  }
  char sender_buf[128];
  size_t sw = 0u;
  for (size_t i = 1u; unique[i] != '\0' && sw + 1u < sizeof(sender_buf); ++i) {
    sender_buf[sw++] = (unique[i] == '.') ? '_' : unique[i];
  }
  sender_buf[sw] = '\0';
  unsigned long long seq = atomic_fetch_add(&s_token_seq, 1u);
  char token_buf[64];
  (void)snprintf(token_buf, sizeof(token_buf), "nv_share_%u_%llu", (unsigned)getpid(), seq);
  char req_path[256];
  (void)snprintf(req_path, sizeof(req_path), "/org/freedesktop/portal/desktop/request/%s/%s",
                 sender_buf, token_buf);

  GMainContext* ctx = g_main_context_new();
  g_main_context_push_thread_default(ctx);
  GMainLoop* loop = g_main_loop_new(ctx, FALSE);
  NvPortalWaitState wait_st = {loop, FALSE, 2u};

  guint sub_id = g_dbus_connection_signal_subscribe(
      bus, "org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request", "Response",
      req_path, NULL, G_DBUS_SIGNAL_FLAGS_NO_MATCH_RULE, nv_portal_on_response, &wait_st, NULL);

  GVariantBuilder opts;
  g_variant_builder_init(&opts, G_VARIANT_TYPE_VARDICT);
  g_variant_builder_add(&opts, "{sv}", "handle_token", g_variant_new_string(token_buf));
  g_variant_builder_add(&opts, "{sv}", "ask", g_variant_new_boolean(TRUE));

  GVariant* reply = NULL;
  if (fd >= 0) {
    GUnixFDList* fd_list = g_unix_fd_list_new();
    int handle_idx = g_unix_fd_list_append(fd_list, fd, &err);
    if (handle_idx >= 0) {
      GVariant* params = g_variant_new("(sha{sv})", "", (gint32)handle_idx, &opts);
      reply = g_dbus_connection_call_with_unix_fd_list_sync(
          bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
          "org.freedesktop.portal.OpenURI", method, params, G_VARIANT_TYPE("(o)"),
          G_DBUS_CALL_FLAGS_NONE, 3000, fd_list, NULL, NULL, &err);
    } else {
      g_variant_builder_clear(&opts);
    }
    g_object_unref(fd_list);
  } else {
    GVariant* params = g_variant_new("(ssa{sv})", "", uri, &opts);
    reply = g_dbus_connection_call_sync(
        bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.OpenURI", method, params, G_VARIANT_TYPE("(o)"),
        G_DBUS_CALL_FLAGS_NONE, 3000, NULL, &err);
  }

  int handled = 0;
  if (reply != NULL) {
    g_variant_unref(reply);
    GSource* timer = g_timeout_source_new(60000u);
    g_source_set_callback(timer, nv_portal_on_timeout, &wait_st, NULL);
    g_source_attach(timer, ctx);
    g_source_unref(timer);

    if (!wait_st.got_response) {
      g_main_loop_run(loop);
    }
    handled = 1;
    if (wait_st.got_response && wait_st.response_code == 0u) {
      *out_status = NV_SHARE_LINUX_OK;
      *out_outcome = NV_SHARE_LINUX_OUTCOME_COMPLETED;
    } else if (wait_st.got_response && wait_st.response_code == 1u) {
      *out_status = NV_SHARE_LINUX_OK;
      *out_outcome = NV_SHARE_LINUX_OUTCOME_DISMISSED;
    } else {
      *out_status = NV_SHARE_LINUX_IO_ERROR;
      *out_outcome = NV_SHARE_LINUX_OUTCOME_DISMISSED;
    }
  } else if (err != NULL) {
    g_error_free(err);
  }

  g_dbus_connection_signal_unsubscribe(bus, sub_id);
  g_main_loop_unref(loop);
  g_main_context_pop_thread_default(ctx);
  g_main_context_unref(ctx);
  g_object_unref(bus);
  return handled;
}

#endif /* NV_SHARE_LINUX_HAS_GIO */

#endif /* NV_SHARE_LINUX_PORTAL_H */
