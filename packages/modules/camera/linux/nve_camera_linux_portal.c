/* XDG Desktop Portal Camera integration (`org.freedesktop.portal.Camera`: `AccessCamera` +
 * `OpenPipeWireRemote`) via optional `gio-2.0` (`NVE_CAMERA_LINUX_HAS_GIO`), with async detached
 * worker dispatch, cancellation support, and clean fallback when unsandboxed or GIO is absent. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct NveCamLinuxPortalGate {
  atomic_uint_fast32_t refs;
  pthread_mutex_t lock;
  pthread_cond_t done_cond;
  uint32_t active_callbacks;
  NveCameraLinuxCore* core;
};

static void portal_gate_release(NveCamLinuxPortalGate* g) {
  if (g == NULL) return;
  if (atomic_fetch_sub_explicit(&g->refs, 1u, memory_order_acq_rel) == 1u) {
    pthread_cond_destroy(&g->done_cond);
    pthread_mutex_destroy(&g->lock);
    free(g);
  }
}

#if defined(__linux__) && defined(NVE_CAMERA_LINUX_HAS_GIO)
static NveCamLinuxPortalGate* portal_gate_get_or_create(NveCameraLinuxCore* core) {
  if (core == NULL) return NULL;
  pthread_mutex_lock(&core->lock);
  if (core->destroyed) {
    pthread_mutex_unlock(&core->lock);
    return NULL;
  }
  if (core->portal_gate == NULL) {
    NveCamLinuxPortalGate* g = (NveCamLinuxPortalGate*)calloc(1u, sizeof(*g));
    if (g != NULL) {
      atomic_init(&g->refs, 1u);
      pthread_mutex_init(&g->lock, NULL);
      pthread_cond_init(&g->done_cond, NULL);
      g->core = core;
      core->portal_gate = g;
    }
  }
  NveCamLinuxPortalGate* out = core->portal_gate;
  if (out != NULL) atomic_fetch_add_explicit(&out->refs, 1u, memory_order_relaxed);
  pthread_mutex_unlock(&core->lock);
  return out;
}

static bool portal_gate_is_cancelled(NveCamLinuxPortalGate* g, uint64_t request_id) {
  if (g == NULL) return true;
  pthread_mutex_lock(&g->lock);
  NveCameraLinuxCore* core = g->core;
  const bool cancelled = (core == NULL) || nve_cam_linux_core_cancel_is_recorded(core, request_id);
  pthread_mutex_unlock(&g->lock);
  return cancelled;
}
#endif

void nve_cam_linux_portal_gate_destroy(NveCamLinuxPortalGate* gate) {
  if (gate == NULL) return;
  pthread_mutex_lock(&gate->lock);
  gate->core = NULL;
  while (gate->active_callbacks > 0u) pthread_cond_wait(&gate->done_cond, &gate->lock);
  pthread_mutex_unlock(&gate->lock);
  portal_gate_release(gate);
}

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

#include <gio/gio.h>
#include <gio/gunixfdlist.h>

static const char* kPortalBusName = "org.freedesktop.portal.Desktop";
static const char* kPortalObjPath = "/org/freedesktop/portal/desktop";
static const char* kPortalCameraIface = "org.freedesktop.portal.Camera";
static const char* kPortalRequestIface = "org.freedesktop.portal.Request";

typedef struct PortalAccessWait {
  GMainLoop* loop;
  NveCamLinuxPortalGate* gate;
  uint64_t request_id;
  bool got_response;
  bool cancelled;
  uint32_t response_code;
} PortalAccessWait;

static void on_portal_response(
    GDBusConnection* conn, const gchar* sender_name, const gchar* object_path,
    const gchar* interface_name, const gchar* signal_name, GVariant* parameters,
    gpointer user_data) {
  (void)conn; (void)sender_name; (void)object_path; (void)interface_name; (void)signal_name;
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

static gboolean on_portal_cancel_poll(gpointer user_data) {
  PortalAccessWait* w = (PortalAccessWait*)user_data;
  if (w == NULL) return G_SOURCE_REMOVE;
  if (portal_gate_is_cancelled(w->gate, w->request_id)) {
    w->cancelled = true;
    if (w->loop != NULL) g_main_loop_quit(w->loop);
    return G_SOURCE_REMOVE;
  }
  return G_SOURCE_CONTINUE;
}

static bool build_expected_request_path(
    GDBusConnection* conn, const char* token, char* out_path, size_t out_cap) {
  const char* unique = g_dbus_connection_get_unique_name(conn);
  if (unique == NULL || unique[0] == '\0') return false;
  char sender[128];
  size_t pos = 0u;
  const char* p = unique[0] == ':' ? unique + 1 : unique;
  while (*p != '\0' && pos + 1u < sizeof(sender)) {
    sender[pos++] = (*p == '.') ? '_' : *p;
    p++;
  }
  sender[pos] = '\0';
  if (pos == 0u) return false;
  const int n = snprintf(
      out_path, out_cap, "/org/freedesktop/portal/desktop/request/%s/%s", sender, token);
  return n > 0 && (size_t)n < out_cap;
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
    /* `g_unix_fd_list_get` already returns a freshly duplicated FD_CLOEXEC descriptor. */
    owned_fd = g_unix_fd_list_get(out_fds, fd_idx, &fd_err);
    if (fd_err != NULL) g_error_free(fd_err);
  }
  g_variant_unref(res);
  g_object_unref(out_fds);
  return owned_fd;
}

typedef struct PortalAsyncReq {
  NveCamLinuxPortalGate* gate;
  uint64_t request_id;
  NveAsyncBytesDone on_done;
  void* done_ctx;
} PortalAsyncReq;

static void* portal_request_worker(void* arg) {
  PortalAsyncReq* req = (PortalAsyncReq*)arg;
  NveHybridCameraPermissionState st = NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
  bool cancelled = portal_gate_is_cancelled(req->gate, req->request_id);

  if (!cancelled) {
    GError* err = NULL;
    GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
    if (conn == NULL) {
      if (err != NULL) g_error_free(err);
    } else {
      static atomic_uint token_seq = 1u;
      const uint32_t seq = atomic_fetch_add_explicit(&token_seq, 1u, memory_order_relaxed);
      char token[64];
      (void)snprintf(token, sizeof(token), "nve_cam_%ld_%u", (long)getpid(), seq);
      char req_path[256];
      if (build_expected_request_path(conn, token, req_path, sizeof(req_path))) {
        GMainContext* ctx = g_main_context_new();
        g_main_context_push_thread_default(ctx);
        PortalAccessWait wait = {g_main_loop_new(ctx, FALSE), req->gate, req->request_id,
                                 false, false, 2u};

        guint sub_id = g_dbus_connection_signal_subscribe(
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
          const gchar* actual_path = NULL;
          g_variant_get(call_res, "(&o)", &actual_path);
          if (actual_path != NULL && strcmp(actual_path, req_path) != 0) {
            if (sub_id != 0u) g_dbus_connection_signal_unsubscribe(conn, sub_id);
            sub_id = g_dbus_connection_signal_subscribe(
                conn, kPortalBusName, kPortalRequestIface, "Response", actual_path, NULL,
                G_DBUS_SIGNAL_FLAGS_NONE, &on_portal_response, &wait, NULL);
          }
          g_variant_unref(call_res);

          GSource* timer = g_timeout_source_new_seconds(30u);
          g_source_set_callback(timer, &on_portal_timeout, &wait, NULL);
          g_source_attach(timer, ctx);
          GSource* cancel_src = g_timeout_source_new(100u);
          g_source_set_callback(cancel_src, &on_portal_cancel_poll, &wait, NULL);
          g_source_attach(cancel_src, ctx);
          g_main_loop_run(wait.loop);
          g_source_destroy(cancel_src);
          g_source_unref(cancel_src);
          g_source_destroy(timer);
          g_source_unref(timer);
        } else if (err != NULL) {
          g_error_free(err);
        }

        if (sub_id != 0u) g_dbus_connection_signal_unsubscribe(conn, sub_id);
        g_main_loop_unref(wait.loop);
        g_main_context_pop_thread_default(ctx);
        g_main_context_unref(ctx);
        cancelled = wait.cancelled || portal_gate_is_cancelled(req->gate, req->request_id);
        if (!cancelled && wait.got_response && wait.response_code == 0u) {
          st = NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
        }
      }
      g_object_unref(conn);
    }
  }

  bool run_cb = false;
  pthread_mutex_lock(&req->gate->lock);
  if (req->gate->core != NULL) {
    if (!cancelled) {
      NveCameraLinuxCore* core = req->gate->core;
      pthread_mutex_lock(&core->lock);
      core->cached_permission = st;
      core->caps_valid = false;
      pthread_mutex_unlock(&core->lock);
      atomic_store_explicit(
          &core->portal_granted, st == NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED,
          memory_order_release);
    }
    if (req->on_done != NULL) {
      req->gate->active_callbacks += 1u;
      run_cb = true;
    }
  }
  pthread_mutex_unlock(&req->gate->lock);

  /* Invoke `on_done` outside `gate->lock` while counted in `active_callbacks`, so
   * `portal_gate_destroy` drains in-flight callbacks without blocking on D-Bus dialogs. */
  if (run_cb) {
    if (cancelled) {
      nve_mod_camera_request_permission_complete_err(
          req->on_done, req->done_ctx, req->request_id, NVE_MOD_CANCELLED);
    } else {
      nve_mod_camera_request_permission_complete_ok(req->on_done, req->done_ctx, req->request_id, st);
    }
    pthread_mutex_lock(&req->gate->lock);
    if (req->gate->active_callbacks > 0u) req->gate->active_callbacks -= 1u;
    if (req->gate->active_callbacks == 0u) pthread_cond_broadcast(&req->gate->done_cond);
    pthread_mutex_unlock(&req->gate->lock);
  }
  portal_gate_release(req->gate);
  free(req);
  return NULL;
}

int32_t nve_cam_linux_portal_request_permission_async(
    NveCameraLinuxCore* core, uint64_t request_id, NveAsyncBytesDone on_done, void* done_ctx) {
  NveCamLinuxPortalGate* gate = portal_gate_get_or_create(core);
  if (gate == NULL) {
    nve_mod_camera_request_permission_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  PortalAsyncReq* req = (PortalAsyncReq*)calloc(1u, sizeof(*req));
  if (req == NULL) {
    portal_gate_release(gate);
    return NVE_MOD_INTERNAL_ERROR;
  }
  req->gate = gate;
  req->request_id = request_id;
  req->on_done = on_done;
  req->done_ctx = done_ctx;

  pthread_attr_t attr;
  pthread_attr_init(&attr);
  pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
  pthread_t tid;
  const int rc = pthread_create(&tid, &attr, &portal_request_worker, req);
  pthread_attr_destroy(&attr);
  if (rc != 0) {
    portal_gate_release(gate);
    free(req);
    return NVE_MOD_INTERNAL_ERROR;
  }
  return NVE_MOD_OK;
}

#else

NveHybridCameraPermissionState nve_cam_linux_portal_check_permission(void) {
  return NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
}

int nve_cam_linux_portal_open_pipewire_fd(void) { return -1; }

int32_t nve_cam_linux_portal_request_permission_async(
    NveCameraLinuxCore* core, uint64_t request_id, NveAsyncBytesDone on_done, void* done_ctx) {
  (void)core;
  nve_mod_camera_request_permission_complete_ok(
      on_done, done_ctx, request_id, NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED);
  return NVE_MOD_OK;
}

#endif /* __linux__ && NVE_CAMERA_LINUX_HAS_GIO */
