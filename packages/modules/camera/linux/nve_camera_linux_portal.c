/* XDG Desktop Portal Camera integration (`org.freedesktop.portal.Camera`: `AccessCamera` +
 * `OpenPipeWireRemote`) via optional `gio-2.0` (`NVE_CAMERA_LINUX_HAS_GIO`), with clean fallback
 * to direct PipeWire / V4L2 when unsandboxed or when GIO is absent. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

bool nve_cam_linux_portal_is_sandboxed(void) {
#if defined(__linux__)
  if (access("/.flatpak-info", F_OK) == 0) return true;
  const char* snap = getenv("SNAP");
  if (snap != NULL && snap[0] != '\0') return true;
  const char* force = getenv("NVE_CAMERA_FORCE_PORTAL");
  if (force != NULL && strcmp(force, "1") == 0) return true;
#endif
  return false;
}

#if defined(__linux__) && defined(NVE_CAMERA_LINUX_HAS_GIO)

#include <fcntl.h>
#include <gio/gio.h>
#include <gio/gunixfdlist.h>

static const char* kPortalBusName = "org.freedesktop.portal.Desktop";
static const char* kPortalObjPath = "/org/freedesktop/portal/desktop";
static const char* kPortalCameraIface = "org.freedesktop.portal.Camera";
static const char* kPortalRequestIface = "org.freedesktop.portal.Request";

typedef struct PortalAccessWait {
  GMainLoop* loop;
  bool got_response;
  uint32_t response_code;
} PortalAccessWait;

static void on_portal_response(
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
  PortalAccessWait* w = (PortalAccessWait*)user_data;
  if (w == NULL || parameters == NULL) return;
  guint32 resp = 2u;
  g_variant_get(parameters, "(u@a{sv})", &resp, NULL);
  w->response_code = (uint32_t)resp;
  w->got_response = true;
  if (w->loop != NULL) g_main_loop_quit(w->loop);
}

static gboolean on_portal_timeout(gpointer user_data) {
  PortalAccessWait* w = (PortalAccessWait*)user_data;
  if (w != NULL && w->loop != NULL) g_main_loop_quit(w->loop);
  return G_SOURCE_REMOVE;
}

static void build_expected_request_path(
    GDBusConnection* conn, const char* token, char* out_path, size_t out_cap) {
  const char* unique = g_dbus_connection_get_unique_name(conn);
  char sender[128];
  size_t pos = 0u;
  if (unique != NULL) {
    const char* p = unique[0] == ':' ? unique + 1 : unique;
    while (*p != '\0' && pos + 1u < sizeof(sender)) {
      sender[pos++] = (*p == '.') ? '_' : *p;
      p++;
    }
  }
  sender[pos] = '\0';
  (void)snprintf(out_path, out_cap, "/org/freedesktop/portal/desktop/request/%s/%s", sender, token);
}

NveHybridCameraPermissionState nve_cam_linux_portal_check_permission(void) {
  GError* err = NULL;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (conn == NULL) {
    if (err != NULL) g_error_free(err);
    return NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;
  }
  GVariant* res = g_dbus_connection_call_sync(
      conn, kPortalBusName, kPortalObjPath, "org.freedesktop.DBus.Properties", "Get",
      g_variant_new("(ss)", kPortalCameraIface, "IsCameraPresent"),
      G_VARIANT_TYPE("(v)"), G_DBUS_CALL_FLAGS_NONE, 2000, NULL, &err);
  g_object_unref(conn);
  if (res == NULL) {
    if (err != NULL) g_error_free(err);
    return NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;
  }
  GVariant* inner = NULL;
  g_variant_get(res, "(v)", &inner);
  const bool present = inner != NULL && g_variant_is_of_type(inner, G_VARIANT_TYPE_BOOLEAN) &&
                       g_variant_get_boolean(inner);
  if (inner != NULL) g_variant_unref(inner);
  g_variant_unref(res);
  return present ? NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED
                 : NVE_HYBRID_CAMERA_PERMISSION_STATE_RESTRICTED;
}

int nve_cam_linux_portal_open_pipewire_fd(void) {
  GError* err = NULL;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (conn == NULL) {
    if (err != NULL) g_error_free(err);
    return -1;
  }
  GVariantBuilder opts;
  g_variant_builder_init(&opts, G_VARIANT_TYPE_VARDICT);
  GUnixFDList* out_fds = NULL;
  GVariant* res = g_dbus_connection_call_with_unix_fd_list_sync(
      conn, kPortalBusName, kPortalObjPath, kPortalCameraIface, "OpenPipeWireRemote",
      g_variant_new("(a{sv})", &opts), G_VARIANT_TYPE("(h)"), G_DBUS_CALL_FLAGS_NONE, 5000,
      NULL, &out_fds, NULL, &err);
  g_object_unref(conn);
  if (res == NULL || out_fds == NULL) {
    if (err != NULL) g_error_free(err);
    if (res != NULL) g_variant_unref(res);
    if (out_fds != NULL) g_object_unref(out_fds);
    return -1;
  }
  gint32 fd_idx = -1;
  g_variant_get(res, "(h)", &fd_idx);
  int owned_fd = -1;
  if (fd_idx >= 0) {
    GError* fd_err = NULL;
    const int raw_fd = g_unix_fd_list_get(out_fds, fd_idx, &fd_err);
    if (raw_fd >= 0) {
      owned_fd = fcntl(raw_fd, F_DUPFD_CLOEXEC, 0);
      close(raw_fd);
    }
    if (fd_err != NULL) g_error_free(fd_err);
  }
  g_variant_unref(res);
  g_object_unref(out_fds);
  return owned_fd;
}

NveHybridCameraPermissionState nve_cam_linux_portal_request_permission(int* out_pw_fd) {
  if (out_pw_fd != NULL) *out_pw_fd = -1;
  GError* err = NULL;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (conn == NULL) {
    if (err != NULL) g_error_free(err);
    return NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
  }

  static atomic_uint token_seq = 1u;
  const uint32_t seq = atomic_fetch_add_explicit(&token_seq, 1u, memory_order_relaxed);
  char token[64];
  (void)snprintf(token, sizeof(token), "nve_cam_%ld_%u", (long)getpid(), seq);
  char req_path[256];
  build_expected_request_path(conn, token, req_path, sizeof(req_path));

  GMainContext* ctx = g_main_context_new();
  g_main_context_push_thread_default(ctx);
  PortalAccessWait wait = {g_main_loop_new(ctx, FALSE), false, 2u};

  /* Subscribe BEFORE invoking AccessCamera to prevent losing a fast response signal. */
  const guint sub_id = g_dbus_connection_signal_subscribe(
      conn, kPortalBusName, kPortalRequestIface, "Response", req_path, NULL,
      G_DBUS_SIGNAL_FLAGS_NONE, &on_portal_response, &wait, NULL);

  GVariantBuilder opts;
  g_variant_builder_init(&opts, G_VARIANT_TYPE_VARDICT);
  g_variant_builder_add(&opts, "{sv}", "handle_token", g_variant_new_string(token));

  GVariant* call_res = g_dbus_connection_call_sync(
      conn, kPortalBusName, kPortalObjPath, kPortalCameraIface, "AccessCamera",
      g_variant_new("(a{sv})", &opts), G_VARIANT_TYPE("(o)"), G_DBUS_CALL_FLAGS_NONE, 5000,
      NULL, &err);

  if (call_res != NULL) {
    g_variant_unref(call_res);
    GSource* timer = g_timeout_source_new_seconds(30u);
    g_source_set_callback(timer, &on_portal_timeout, &wait, NULL);
    g_source_attach(timer, ctx);
    g_main_loop_run(wait.loop);
    g_source_destroy(timer);
    g_source_unref(timer);
  } else if (err != NULL) {
    g_error_free(err);
  }

  g_dbus_connection_signal_unsubscribe(conn, sub_id);
  g_main_loop_unref(wait.loop);
  g_main_context_pop_thread_default(ctx);
  g_main_context_unref(ctx);
  g_object_unref(conn);

  if (!wait.got_response || wait.response_code != 0u) {
    return NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
  }
  if (out_pw_fd != NULL) {
    *out_pw_fd = nve_cam_linux_portal_open_pipewire_fd();
  }
  return NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
}

#else

NveHybridCameraPermissionState nve_cam_linux_portal_check_permission(void) {
  return NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
}

NveHybridCameraPermissionState nve_cam_linux_portal_request_permission(int* out_pw_fd) {
  if (out_pw_fd != NULL) *out_pw_fd = -1;
  return NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
}

int nve_cam_linux_portal_open_pipewire_fd(void) { return -1; }

#endif /* __linux__ && NVE_CAMERA_LINUX_HAS_GIO */
