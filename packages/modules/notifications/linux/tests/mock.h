/* In-process mock session services on a private `dbus-daemon`: a freedesktop
 * notification server, the XDG notification portal, a UnifiedPush distributor, and a launcher
 * badge listener, all served from one dedicated GLib thread. */
#ifndef NV_NOTIFICATIONS_LINUX_TESTS_MOCK_H
#define NV_NOTIFICATIONS_LINUX_TESTS_MOCK_H

#include <gio/gio.h>

#define NV_MOCK_FDO 1u
#define NV_MOCK_PORTAL 2u
#define NV_MOCK_DISTRIBUTOR 4u
#define NV_MOCK_DISTRIBUTOR_NAME "org.unifiedpush.Distributor.mock"

typedef struct NvMock {
  GPid daemon;
  gchar* address;
  gchar* config_dir;
  GThread* thread;
  GMainContext* ctx;
  GMainLoop* loop;
  GDBusConnection* conn;
  GMutex mu;
  /* Recorded traffic (guarded by `mu`). */
  GPtrArray* calls;         /* "Method" strings in arrival order. */
  GPtrArray* notify_params; /* Every `Notify` / `AddNotification` parameter tuple. */
  GArray* closed_ids;       /* `CloseNotification` ids. */
  GPtrArray* removed_ids;   /* `RemoveNotification` ids. */
  GPtrArray* launcher;      /* `LauncherEntry.Update` bodies. */
  guint32 next_id;
  guint names;              /* Currently owned NV_MOCK_* services. */
  guint32 portal_version;
  gchar** portal_purposes;  /* `SupportedOptions.button-purpose` (NULL = key absent). */
  /* UnifiedPush. */
  gchar* up_service;
  gchar* up_token;
  int up_hold;              /* Never answer `Register` (destroy-while-pending test). */
  GPtrArray* held;          /* Held `GDBusMethodInvocation`s. */
  guint ids[4];
} NvMock;

void nv_mock_start(NvMock* m, guint32 portal_version);
void nv_mock_stop(NvMock* m);
/* Owns exactly the NV_MOCK_* services in `mask` (synchronous). */
void nv_mock_set_services(NvMock* m, guint mask);

/* Signals / calls originated by the mock (synchronous, on the mock thread). */
void nv_mock_fdo_action(NvMock* m, guint32 id, const char* key);
void nv_mock_fdo_closed(NvMock* m, guint32 id, guint32 reason);
/* `parameter` is a floating `av` (NULL = empty). */
void nv_mock_portal_action(NvMock* m, const char* id, const char* action, GVariant* parameter);
/* Sets the portal `version` and advertised button purposes (read by hosts created afterwards). */
void nv_mock_set_portal(NvMock* m, guint32 version, const gchar* const* purposes);
void nv_mock_up_message(NvMock* m, const char* token, const void* data, gsize len, const char* id);
/* Calls the connector's `NewEndpoint` synchronously (as the distributor). */
void nv_mock_up_new_endpoint(NvMock* m, const char* token, const char* endpoint);

/* Waits up to `timeout_ms` until `pred(m, arg)` holds (checked under `mu`). */
int nv_mock_wait(NvMock* m, int (*pred)(NvMock* m, void* arg), void* arg, int timeout_ms);
guint nv_mock_count(NvMock* m, const char* method);
/* Latest `Notify`/`AddNotification` params (new ref) or NULL. */
GVariant* nv_mock_last_notify(NvMock* m);

#endif /* NV_NOTIFICATIONS_LINUX_TESTS_MOCK_H */
