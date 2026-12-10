/* Private host state shared by the GIO translation units of the Linux notifications core. */
#ifndef NV_NOTIFICATIONS_LINUX_INTERNAL_H
#define NV_NOTIFICATIONS_LINUX_INTERNAL_H

#include <nv/notifications/linux/core.h>
#include <nv/notifications/linux/dbus.h>

#include <pthread.h>
#include <stdatomic.h>

#define NV_LINUX_PUSH_OP_NONE 0
#define NV_LINUX_PUSH_OP_REGISTER 1
#define NV_LINUX_PUSH_OP_UNREGISTER 2
/* Upper bound for a distributor reply plus its `NewEndpoint` callback. */
#define NV_LINUX_PUSH_TIMEOUT_MS 15000

/* UnifiedPush connector state. `token`/`endpoint`/`distributor`/`service` are guarded by
 * `host->mu`; `op` and the exported object are only touched on the worker thread. */
typedef struct NvLinuxPush {
  gchar* app_id;  /* Stable application id (keys the state file); NULL when unknown. */
  gchar* service; /* Bus name the connector is reachable at (app id, or our unique name). */
  gchar* token;
  gchar* endpoint;
  gchar* distributor;
  int owns_name;
  guint object_id;
  int op;
  int op_registered; /* `Register` replied REGISTRATION_SUCCEEDED. */
  NvNotifCPushEndpointCb op_cb;
  void* op_ctx;
  gchar* op_endpoint; /* `NewEndpoint` seen for the in-flight registration. */
  gchar* op_distributor; /* Distributor of the in-flight op; committed on success. */
  GSource* op_timeout;
  guint op_seq; /* Bumped per op so late replies of superseded ops are ignored. */
  guint calls_in_flight;
  guint64 message_seq;
} NvLinuxPush;

struct NvNotificationsLinuxHost {
  /* Serializes outgoing D-Bus mutations; always taken before `mu`. */
  pthread_mutex_t op_mu;
  /* Guards `tracker`, `schedule`, `push` fields, lifecycle flags. */
  pthread_mutex_t mu;
  pthread_cond_t cond;
  pthread_t worker;
  atomic_int refs; /* Caller + worker; see `nv_linux_host_release`. */
  int worker_ready;
  int shutting_down;
  GMainContext* main_ctx;
  GCancellable* bus_cancel;
  GDBusConnection* bus;
  guint fdo_action_sub;
  guint fdo_closed_sub;
  guint portal_action_sub;
  NvNotifCHostCallbacks cbs;

  int prefer_portal; /* Sandboxed or `NV_NOTIFICATIONS_BACKEND=portal`. */
  /* Probed once on the worker before `worker_ready`; immutable afterwards. */
  uint8_t backend;
  NvLinuxPortalInfo portal;
  int fdo_actions;
  int fdo_body_markup;
  gchar* desktop_id;
  gchar* app_name;

  NvLinuxTracker tracker;
  NvLinuxSchedule schedule;
  GSource* timer; /* Worker thread only. */
  NvLinuxPush push;
};

/* deliver.c (worker thread) */
void nv_linux_timer_stop(NvNotificationsLinuxHost* host);

/* files.c: whole regular file `<= max_bytes` (no symlinks, FIFOs, or devices), else NULL. */
GBytes* nv_linux_read_file(const char* path, size_t max_bytes);

/* core.c */
GDBusConnection* nv_linux_acquire_bus(NvNotificationsLinuxHost* host);
/* 1 once `destroy` started (reads `shutting_down` under `mu`). */
int nv_linux_stopping(NvNotificationsLinuxHost* host);
void nv_linux_host_release(NvNotificationsLinuxHost* host);
void nv_linux_emit_event(NvNotificationsLinuxHost* host, const NvNotifCEvent* event);

/* unified_push.c */
#define NV_LINUX_UP_TOKEN_MAX_BYTES 100u
#define NV_LINUX_UP_ENDPOINT_MAX_BYTES 1000u
#define NV_LINUX_UP_STATE_MAX_BYTES 4096u
void nv_linux_push_init(NvNotificationsLinuxHost* host, GDBusConnection* bus);
/* Persists the registration (worker thread, never with `mu` held). */
void nv_linux_push_save(NvNotificationsLinuxHost* host);

/* connector.c (worker thread) */
void nv_linux_push_shutdown(NvNotificationsLinuxHost* host, GDBusConnection* bus);
/* Distributor bus name to use, or NULL when none is installed (any thread). */
gchar* nv_linux_push_distributor(NvNotificationsLinuxHost* host, GDBusConnection* bus);

#endif /* NV_NOTIFICATIONS_LINUX_INTERNAL_H */
