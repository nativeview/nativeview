/* Lifecycle and hostile-input regressions of the Linux core against the private-bus mocks:
 * create/destroy races, destroy from inside a worker callback, replacing a delivered notification
 * with a schedule, corrupt push state files, forged endpoints, and push payload bounds. */
#include <nv/notifications/linux/core.h>
#include <nv/notifications/nv_notifications_policy.generated.h>

#include <glib/gstdio.h>

#include "check.h"
#include "mock.h"

#define APP_ID "io.github.nativeview.NvLife"

typedef struct Seen {
  GMutex mu;
  NvNotificationsLinuxHost* destroy_on_event; /* Destroyed from inside the event callback. */
  int events;
  int pushes;
  int endpoints;
  gchar* last_body;
  gchar* last_data;
} Seen;

static Seen g_seen;

static void on_event(void* ctx, const NvNotifCEvent* ev) {
  (void)ctx;
  (void)ev;
  g_mutex_lock(&g_seen.mu);
  g_seen.events += 1;
  NvNotificationsLinuxHost* victim = g_seen.destroy_on_event;
  g_seen.destroy_on_event = NULL;
  g_mutex_unlock(&g_seen.mu);
  /* Re-entrant destroy on the worker thread: the worker must finish and free the host. */
  if (victim != NULL) nv_notifications_linux_destroy(victim);
}

static void on_push_message(void* ctx, const NvNotifCPushMessage* m) {
  (void)ctx;
  g_mutex_lock(&g_seen.mu);
  g_seen.pushes += 1;
  g_free(g_seen.last_body);
  g_free(g_seen.last_data);
  g_seen.last_body = g_strndup((const char*)m->body.ptr, m->body.len);
  g_seen.last_data = m->data_count > 0u ? g_strndup((const char*)m->data[0].value.ptr,
                                                    m->data[0].value.len)
                                        : NULL;
  g_mutex_unlock(&g_seen.mu);
}

static void on_endpoint(void* ctx, int32_t status, const uint8_t* endpoint, size_t len) {
  (void)ctx; (void)status; (void)endpoint; (void)len;
  g_mutex_lock(&g_seen.mu);
  g_seen.endpoints += 1;
  g_mutex_unlock(&g_seen.mu);
}

static NvNotificationsLinuxHost* new_host(void) {
  const NvNotifCHostCallbacks cbs = {NULL, on_event, on_push_message, on_endpoint};
  NvNotificationsLinuxHost* host = nv_notifications_linux_create(&cbs);
  CHECK(host != NULL);
  return host;
}

static int seen(int* field, int want, int timeout_ms) {
  const gint64 deadline = g_get_monotonic_time() + (gint64)timeout_ms * 1000;
  for (;;) {
    g_mutex_lock(&g_seen.mu);
    const int ok = *field >= want;
    g_mutex_unlock(&g_seen.mu);
    if (ok || g_get_monotonic_time() >= deadline) return ok;
    g_usleep(5000);
  }
}

static NvNotifCShowRequest request(const char* id) {
  NvNotifCShowRequest r;
  memset(&r, 0, sizeof(r));
  r.id = (NvNotifCStr){(const uint8_t*)id, strlen(id)};
  r.title = S("Title");
  r.urgency = 1u;
  return r;
}

static int has_closed(NvMock* m, void* arg) { return m->closed_ids->len >= GPOINTER_TO_UINT(arg); }

/* `destroy` right after `create` (before, during, and after the worker's startup) never hangs. */
static void test_create_destroy_race(void) {
  for (int i = 0; i < 200; ++i) {
    NvNotificationsLinuxHost* host = new_host();
    if (i % 3 == 1) g_usleep((gulong)(i % 7) * 100u);
    if (i % 3 == 2) {
      NvHybridNotificationsCapabilities caps;
      CHECK(nv_notifications_linux_capabilities(host, &caps) == NV_NOTIFICATIONS_LINUX_OK);
    }
    nv_notifications_linux_destroy(host);
  }
}

static void test_destroy_from_callback(NvMock* m) {
  nv_mock_set_services(m, NV_MOCK_FDO);
  NvNotificationsLinuxHost* host = new_host();
  const NvNotifCShowRequest r = request("victim");
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  g_mutex_lock(&g_seen.mu);
  g_seen.destroy_on_event = host;
  const int before = g_seen.events;
  g_mutex_unlock(&g_seen.mu);
  nv_mock_fdo_action(m, m->next_id, "default");
  CHECK(seen(&g_seen.events, before + 1, 2000));
  /* The detached worker frees the host; give it time so ASan sees the whole teardown. */
  g_usleep(300000);
  nv_mock_fdo_action(m, m->next_id, "default");
  g_usleep(100000);
  CHECK(g_seen.events == before + 1);
}

static void test_schedule_replaces_delivered(NvMock* m) {
  nv_mock_set_services(m, NV_MOCK_FDO);
  NvNotificationsLinuxHost* host = new_host();
  NvNotifCShowRequest r = request("swap");
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  const guint32 delivered = m->next_id;
  const guint closed = m->closed_ids->len;
  r.has_trigger = 1u;
  r.trigger.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS;
  r.trigger.value_i64 = 600;
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_mock_wait(m, has_closed, GUINT_TO_POINTER(closed + 1u), 2000));
  CHECK(g_array_index(m->closed_ids, guint32, closed) == delivered);
  nv_notifications_linux_destroy(host);
}

typedef struct Done {
  GMutex mu;
  int calls;
  int32_t status;
} Done;

static void on_done(void* ctx, int32_t status, const uint8_t* endpoint, size_t len) {
  (void)endpoint; (void)len;
  Done* d = (Done*)ctx;
  g_mutex_lock(&d->mu);
  d->calls += 1;
  d->status = status;
  g_mutex_unlock(&d->mu);
}

static void visit_endpoint(void* ctx, int32_t status, const uint8_t* endpoint, size_t len) {
  (void)status;
  *(gchar**)ctx = g_strndup((const char*)endpoint, len);
}

static void test_push_hostile(NvMock* m, const char* state_file) {
  nv_mock_set_services(m, NV_MOCK_FDO | NV_MOCK_DISTRIBUTOR);
  /* A tampered state file (token with a space, `javascript:` endpoint) is ignored entirely. */
  gchar* dir = g_path_get_dirname(state_file);
  g_mkdir_with_parents(dir, 0700);
  g_free(dir);
  CHECK(g_file_set_contents(state_file, "bad token\njavascript:alert(1)\norg.example.Evil\n", -1,
                            NULL));
  NvNotificationsLinuxHost* host = new_host();
  gchar* endpoint = NULL;
  CHECK(nv_notifications_linux_current_push(host, visit_endpoint, &endpoint) ==
        NV_NOTIFICATIONS_LINUX_NOT_FOUND);

  Done d = {0};
  CHECK(nv_notifications_linux_register_push(host, NULL, 0u, on_done, &d) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(seen(&d.calls, 1, 5000) && d.status == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_notifications_linux_current_push(host, visit_endpoint, &endpoint) == NV_NOTIFICATIONS_LINUX_OK);
  gchar* good = endpoint;

  /* Forged endpoints (newline injection, script scheme) never replace the stored one. */
  const int endpoints = g_seen.endpoints;
  nv_mock_up_new_endpoint(m, m->up_token, "https://push.example/a\nInjected: 1");
  nv_mock_up_new_endpoint(m, m->up_token, "javascript:alert(1)");
  CHECK(g_seen.endpoints == endpoints);
  endpoint = NULL;
  CHECK(nv_notifications_linux_current_push(host, visit_endpoint, &endpoint) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(strcmp(endpoint, good) == 0);
  g_free(endpoint);
  gchar* state = NULL;
  CHECK(g_file_get_contents(state_file, &state, NULL, NULL) && strstr(state, "Injected") == NULL);
  g_free(state);

  /* Payload bounds: control characters are stripped, empty payloads carry no encoding flag,
   * and bodies above `NV_MAX_NOTIFICATION_BODY_BYTES` are dropped. */
  nv_mock_up_message(m, m->up_token, "a\x07" "b\n", 4u, "m-1");
  CHECK(seen(&g_seen.pushes, 1, 2000) && strcmp(g_seen.last_body, "ab\n") == 0);
  nv_mock_up_message(m, m->up_token, "", 0u, "m-2");
  CHECK(seen(&g_seen.pushes, 2, 2000) && g_seen.last_body == NULL && g_seen.last_data == NULL);
  guint8 big[NV_MAX_NOTIFICATION_BODY_BYTES + 1u];
  memset(big, 'x', sizeof(big));
  nv_mock_up_message(m, m->up_token, big, sizeof(big), "m-3");
  guint8 binary[1600];
  memset(binary, 0xFF, sizeof(binary)); /* Base64 would be 2136 bytes. */
  nv_mock_up_message(m, m->up_token, binary, sizeof(binary), "m-4");
  nv_mock_up_message(m, m->up_token, binary, 1500u, "m-5"); /* Base64: 2000 bytes. */
  CHECK(seen(&g_seen.pushes, 3, 2000));
  g_usleep(100000);
  CHECK(g_seen.pushes == 3 && strlen(g_seen.last_body) == 2000u &&
        strcmp(g_seen.last_data, "base64") == 0);

  /* `Unregister` replies `()` (DBUS_0.3.0) and still completes. */
  Done u = {0};
  CHECK(nv_notifications_linux_unregister_push(host, on_done, &u) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(seen(&u.calls, 1, 5000) && u.status == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(!g_file_test(state_file, G_FILE_TEST_EXISTS));
  g_free(good);
  nv_notifications_linux_destroy(host);
}

int main(void) {
  g_mutex_init(&g_seen.mu);
  gchar* home = g_dir_make_tmp("nv-notif-life-XXXXXX", NULL);
  gchar* apps = g_build_filename(home, "applications", NULL);
  g_mkdir_with_parents(apps, 0700);
  gchar* desktop = g_build_filename(apps, APP_ID ".desktop", NULL);
  CHECK(g_file_set_contents(desktop, "[Desktop Entry]\nType=Application\nName=L\nExec=l\n", -1, NULL));
  gchar* state = g_build_filename(home, "nativeview", "unifiedpush", APP_ID ".state", NULL);
  g_setenv("XDG_DATA_HOME", home, TRUE);
  g_unsetenv("FLATPAK_ID");
  g_unsetenv("SNAP");
  g_unsetenv("NV_NOTIFICATIONS_BACKEND");
  g_set_prgname(APP_ID);

  /* Without any session bus first, then against the mocks. */
  g_setenv("DBUS_SESSION_BUS_ADDRESS", "disabled:", TRUE);
  test_create_destroy_race();
  static NvMock mock;
  nv_mock_start(&mock, 2u);
  test_create_destroy_race();
  test_destroy_from_callback(&mock);
  test_schedule_replaces_delivered(&mock);
  test_push_hostile(&mock, state);
  nv_mock_stop(&mock);

  g_free(g_seen.last_body);
  g_free(g_seen.last_data);
  g_mutex_clear(&g_seen.mu);
  g_free(state);
  g_free(desktop);
  g_free(apps);
  g_free(home);
  puts("PASS: notifications_linux_lifecycle");
  return 0;
}
