/* End-to-end test of the Linux notifications core against mock session services on a private
 * `dbus-daemon`: freedesktop + portal delivery, v2 click/dismiss records, the trigger scheduler,
 * launcher badges, and the UnifiedPush connector. */
#include <nv/notifications/linux/core.h>
#include <nv/notifications/nv_notifications_policy.generated.h>

#include <glib/gstdio.h>

#include "check.h"
#include "mock.h"

#define APP_ID "io.github.nativeview.NvTest"

typedef struct Captured {
  GMutex mu;
  GPtrArray* events; /* "kind|id|action_id|index|foreground|url|k=v,...[|reply]" */
  GPtrArray* pushes; /* "id|body|k=v,..." */
  GPtrArray* endpoints;
} Captured;

static Captured g_cap;

static void append_data(GString* s, const NvNotifCDataEntry* data, size_t n) {
  for (size_t i = 0u; i < n; ++i) {
    g_string_append_printf(s, "%s%.*s=%.*s", i ? "," : "", (int)data[i].key.len,
                           (const char*)data[i].key.ptr, (int)data[i].value.len,
                           (const char*)data[i].value.ptr);
  }
}

static void on_event(void* ctx, const NvNotifCEvent* ev) {
  (void)ctx;
  GString* s = g_string_new(NULL);
  g_string_append_printf(s, "%u|%.*s|%.*s|%d|%u|%.*s|", ev->kind, (int)ev->id.len,
                         (const char*)ev->id.ptr, (int)ev->action_id.len,
                         (const char*)ev->action_id.ptr,
                         ev->action_index == NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX
                             ? -1 : (int)ev->action_index,
                         ev->foreground, (int)ev->url.len, (const char*)ev->url.ptr);
  append_data(s, ev->data, ev->data_count);
  if (ev->kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED) {
    g_string_append_printf(s, "|%.*s", (int)ev->reply.len, (const char*)ev->reply.ptr);
  } else {
    CHECK(ev->reply.len == 0u && ev->reply.ptr == NULL);
  }
  g_mutex_lock(&g_cap.mu);
  g_ptr_array_add(g_cap.events, g_string_free(s, FALSE));
  g_mutex_unlock(&g_cap.mu);
}

static void on_push_message(void* ctx, const NvNotifCPushMessage* m) {
  (void)ctx;
  GString* s = g_string_new(NULL);
  g_string_append_printf(s, "%.*s|%.*s|", (int)m->id.len, (const char*)m->id.ptr,
                         (int)m->body.len, (const char*)m->body.ptr);
  append_data(s, m->data, m->data_count);
  g_mutex_lock(&g_cap.mu);
  g_ptr_array_add(g_cap.pushes, g_string_free(s, FALSE));
  g_mutex_unlock(&g_cap.mu);
}

static void on_endpoint(void* ctx, int32_t status, const uint8_t* endpoint, size_t len) {
  (void)ctx;
  CHECK(status == NV_NOTIFICATIONS_LINUX_OK);
  g_mutex_lock(&g_cap.mu);
  g_ptr_array_add(g_cap.endpoints, g_strndup((const char*)endpoint, len));
  g_mutex_unlock(&g_cap.mu);
}

/* Waits for `n` captured entries in `arr`; returns the newest (borrowed) or NULL. */
static const char* wait_captured(GPtrArray* arr, guint n, int timeout_ms) {
  const gint64 deadline = g_get_monotonic_time() + (gint64)timeout_ms * 1000;
  for (;;) {
    g_mutex_lock(&g_cap.mu);
    const char* last = arr->len >= n ? g_ptr_array_index(arr, n - 1u) : NULL;
    g_mutex_unlock(&g_cap.mu);
    if (last != NULL || g_get_monotonic_time() >= deadline) return last;
    g_usleep(5000);
  }
}

static NvNotificationsLinuxHost* new_host(void) {
  const NvNotifCHostCallbacks cbs = {NULL, on_event, on_push_message, on_endpoint};
  NvNotificationsLinuxHost* host = nv_notifications_linux_create(&cbs);
  CHECK(host != NULL);
  return host;
}

static int has_notifies(NvMock* m, void* arg) { return m->notify_params->len >= GPOINTER_TO_UINT(arg); }
static int has_closed(NvMock* m, void* arg) { return m->closed_ids->len >= GPOINTER_TO_UINT(arg); }
static int has_removed(NvMock* m, void* arg) { return m->removed_ids->len >= GPOINTER_TO_UINT(arg); }
static int has_launcher(NvMock* m, void* arg) { return m->launcher->len >= GPOINTER_TO_UINT(arg); }

static NvNotifCAction g_actions[2] = {{.id = S("open"), .label = S("Open"), .foreground = 1u},
                                     {.id = S("archive"), .label = S("Archive <now>")}};
static NvNotifCDataEntry g_data[2] = {{S("order"), S("42")}, {S("tab"), S("shipping")}};

static NvNotifCShowRequest request(const char* id) {
  NvNotifCShowRequest r;
  memset(&r, 0, sizeof(r));
  r.id = (NvNotifCStr){(const uint8_t*)id, strlen(id)};
  r.title = S("Order shipped");
  r.body = S("Parcel <b>42</b> & more");
  r.url = S("myapp://orders/42");
  r.urgency = 1u;
  r.actions = g_actions;
  r.action_count = 2u;
  r.data = g_data;
  r.data_count = 2u;
  return r;
}

static int32_t show_id(NvNotificationsLinuxHost* host, const char* id) {
  const NvNotifCShowRequest r = request(id);
  return nv_notifications_linux_show(host, &r);
}

/* The mock hands out server ids 1, 2, 3, ... in `Notify` order. */
static guint32 notify_server_id(NvMock* m, guint index) {
  (void)m;
  return index + 1u;
}

static void visit_pending(void* ctx, const NvNotifCPendingInfo* info) {
  g_ptr_array_add((GPtrArray*)ctx, g_strdup_printf("%.*s@%lld", (int)info->id.len,
                                                   (const char*)info->id.ptr,
                                                   (long long)info->next_fire_unix_ms));
}

static void visit_id(void* ctx, const uint8_t* id, size_t len) {
  g_ptr_array_add((GPtrArray*)ctx, g_strndup((const char*)id, len));
}

static guint count_pending(NvNotificationsLinuxHost* host) {
  GPtrArray* out = g_ptr_array_new_with_free_func(g_free);
  CHECK(nv_notifications_linux_list_pending(host, visit_pending, out) == NV_NOTIFICATIONS_LINUX_OK);
  const guint n = out->len;
  g_ptr_array_unref(out);
  return n;
}

static int delivered_has(NvNotificationsLinuxHost* host, const char* id) {
  GPtrArray* out = g_ptr_array_new_with_free_func(g_free);
  CHECK(nv_notifications_linux_list_delivered(host, visit_id, out) == NV_NOTIFICATIONS_LINUX_OK);
  int found = 0;
  for (guint i = 0u; i < out->len; ++i) found |= strcmp(g_ptr_array_index(out, i), id) == 0;
  g_ptr_array_unref(out);
  return found;
}

static void test_freedesktop(NvMock* m, const char* image_uri) {
  nv_mock_set_services(m, NV_MOCK_FDO | NV_MOCK_PORTAL | NV_MOCK_DISTRIBUTOR);
  NvNotificationsLinuxHost* host = new_host();

  NvHybridNotificationsCapabilities caps;
  CHECK(nv_notifications_linux_capabilities(host, &caps) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(caps.supports_scheduling && caps.supports_repeating_schedule && caps.supports_action_buttons);
  CHECK(caps.supports_attachments && caps.supports_app_badge && caps.supports_remote_push);
  CHECK(!caps.supports_sandboxed_portal && !caps.supports_inline_reply && !caps.supports_channels);
  CHECK(caps.max_actions == NV_MAX_NOTIFICATION_ACTIONS);
  CHECK(caps.push_transport == NV_HYBRID_PUSH_TRANSPORT_KIND_UNIFIED_PUSH);
  uint8_t perm = 0u;
  CHECK(nv_notifications_linux_check_permission(host, &perm) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(perm == NV_NOTIFICATIONS_LINUX_PERM_GRANTED);

  /* Show: image-path, desktop-entry, escaped body (mock advertises body-markup), badge. */
  NvNotifCShowRequest r = request("chat-1");
  r.image_uri = (NvNotifCStr){(const uint8_t*)image_uri, strlen(image_uri)};
  r.has_badge = 1u;
  r.badge = 3u;
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  GVariant* p = nv_mock_last_notify(m);
  const gchar *app = NULL, *summary = NULL, *body = NULL, *path = NULL, *entry = NULL;
  guint32 replaces = 99u;
  GVariant* hints = NULL;
  g_variant_get(p, "(&su&s&s&s@as@a{sv}i)", &app, &replaces, NULL, &summary, &body, NULL, &hints,
                NULL);
  CHECK(replaces == 0u && strcmp(summary, "Order shipped") == 0);
  CHECK(strcmp(body, "Parcel &lt;b&gt;42&lt;/b&gt; &amp; more") == 0);
  CHECK(g_variant_lookup(hints, "image-path", "&s", &path) && g_str_has_suffix(path, "/icon.png"));
  CHECK(g_variant_lookup(hints, "desktop-entry", "&s", &entry) && strcmp(entry, APP_ID) == 0);
  g_variant_unref(hints);
  g_variant_unref(p);
  CHECK(nv_mock_wait(m, has_launcher, GUINT_TO_POINTER(1u), 2000));
  CHECK(delivered_has(host, "chat-1"));

  /* Re-showing the same id replaces the server notification. */
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  p = nv_mock_last_notify(m);
  g_variant_get(p, "(&su&s&s&s@as@a{sv}i)", NULL, &replaces, NULL, NULL, NULL, NULL, NULL, NULL);
  CHECK(replaces == notify_server_id(m, 0u));
  g_variant_unref(p);
  const guint32 chat1 = notify_server_id(m, 1u);

  /* Action click -> full v2 record; the follow-up close is not a dismissal. */
  nv_mock_fdo_action(m, chat1, "nv.action.1");
  const char* ev = wait_captured(g_cap.events, 1u, 2000);
  CHECK(ev != NULL && strcmp(ev, "1|chat-1|archive|1|0|myapp://orders/42|order=42,tab=shipping") == 0);
  nv_mock_fdo_closed(m, chat1, 2u);
  g_usleep(100000);
  CHECK(!delivered_has(host, "chat-1"));
  CHECK(wait_captured(g_cap.events, 2u, 0) == NULL);
  /* Unknown action keys and server ids are ignored. */
  nv_mock_fdo_action(m, chat1, "nv.action.1");
  nv_mock_fdo_action(m, 777u, "default");

  /* Body click + user dismissal + expiry. */
  CHECK(show_id(host, "chat-2") == NV_NOTIFICATIONS_LINUX_OK);
  const guint32 chat2 = notify_server_id(m, 2u);
  nv_mock_fdo_action(m, chat2, "default");
  ev = wait_captured(g_cap.events, 2u, 2000);
  CHECK(ev != NULL && strcmp(ev, "1|chat-2||-1|1|myapp://orders/42|order=42,tab=shipping") == 0);
  CHECK(show_id(host, "chat-3") == NV_NOTIFICATIONS_LINUX_OK);
  nv_mock_fdo_closed(m, notify_server_id(m, 3u), 2u);
  ev = wait_captured(g_cap.events, 3u, 2000);
  CHECK(ev != NULL && strcmp(ev, "2|chat-3||-1|0||") == 0);
  CHECK(show_id(host, "chat-4") == NV_NOTIFICATIONS_LINUX_OK);
  nv_mock_fdo_closed(m, notify_server_id(m, 4u), 1u);
  g_usleep(100000);
  CHECK(wait_captured(g_cap.events, 4u, 0) == NULL);
  CHECK(!delivered_has(host, "chat-4"));

  /* Cancel a delivered notification -> CloseNotification(server id), no Dismissed event. */
  CHECK(show_id(host, "chat-5") == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_notifications_linux_cancel(host, (const uint8_t*)"chat-5", 6u) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_mock_wait(m, has_closed, GUINT_TO_POINTER(1u), 2000));
  CHECK(g_array_index(m->closed_ids, guint32, 0) == notify_server_id(m, 5u));
  g_usleep(100000);
  CHECK(wait_captured(g_cap.events, 4u, 0) == NULL);

  /* Scheduler: a 1 s delay fires on the worker loop; a cancelled schedule never fires. */
  const guint before = m->notify_params->len;
  r = request("later");
  r.has_trigger = 1u;
  r.trigger.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS;
  r.trigger.value_i64 = 1;
  const gint64 now_ms = g_get_real_time() / 1000;
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  NvNotifCShowRequest never = request("never");
  never.has_trigger = 1u;
  never.trigger = r.trigger;
  never.trigger.value_i64 = 1;
  CHECK(nv_notifications_linux_show(host, &never) == NV_NOTIFICATIONS_LINUX_OK);
  GPtrArray* pending = g_ptr_array_new_with_free_func(g_free);
  CHECK(nv_notifications_linux_list_pending(host, visit_pending, pending) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(pending->len == 2u);
  const long long fire = g_ascii_strtoll(strchr(g_ptr_array_index(pending, 0), '@') + 1, NULL, 10);
  CHECK(fire >= now_ms + 1000 && fire <= now_ms + 1500);
  g_ptr_array_unref(pending);
  CHECK(m->notify_params->len == before);
  CHECK(nv_notifications_linux_cancel(host, (const uint8_t*)"never", 5u) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_mock_wait(m, has_notifies, GUINT_TO_POINTER(before + 1u), 4000));
  g_usleep(600000);
  CHECK(m->notify_params->len == before + 1u);
  CHECK(count_pending(host) == 0u && delivered_has(host, "later"));
  /* Past timestamps fire on the next timer tick. */
  r = request("overdue");
  r.has_trigger = 1u;
  r.trigger.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_UNIX_TIMESTAMP_MS;
  r.trigger.value_i64 = 1000;
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_mock_wait(m, has_notifies, GUINT_TO_POINTER(before + 2u), 2000));

  /* Invalid input never reaches the bus. */
  r = request("bad id");
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_INVALID_ARG);
  CHECK(nv_notifications_linux_cancel(host, (const uint8_t*)"", 0u) == NV_NOTIFICATIONS_LINUX_INVALID_ARG);

  /* cancel_all clears schedules and closes everything delivered. */
  r = request("daily");
  r.has_trigger = 1u;
  r.trigger.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY;
  r.trigger.hour = 9u;
  r.trigger.repeats = 1u;
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(count_pending(host) == 1u);
  const guint closed_before = m->closed_ids->len;
  CHECK(nv_notifications_linux_cancel_all(host) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(count_pending(host) == 0u && !delivered_has(host, "later"));
  CHECK(nv_mock_wait(m, has_closed, GUINT_TO_POINTER(closed_before + 3u), 2000));

  /* Badge hide. */
  const guint badges = m->launcher->len;
  CHECK(nv_notifications_linux_set_badge(host, 0u, 0u) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_mock_wait(m, has_launcher, GUINT_TO_POINTER(badges + 1u), 2000));
  GVariant* upd = g_variant_ref(g_ptr_array_index(m->launcher, badges));
  const gchar* uri = NULL;
  GVariant* props = NULL;
  gboolean visible = TRUE;
  g_variant_get(upd, "(&s@a{sv})", &uri, &props);
  CHECK(strcmp(uri, "application://" APP_ID ".desktop") == 0);
  CHECK(g_variant_lookup(props, "count-visible", "b", &visible) && !visible);
  g_variant_unref(props);
  g_variant_unref(upd);

  nv_notifications_linux_destroy(host);
}

static void test_portal(NvMock* m, const char* image_uri) {
  nv_mock_set_services(m, NV_MOCK_FDO | NV_MOCK_PORTAL);
  g_setenv("NV_NOTIFICATIONS_BACKEND", "portal", TRUE);
  NvNotificationsLinuxHost* host = new_host();
  NvHybridNotificationsCapabilities caps;
  /* The first call waits for the worker's backend probe, which reads the preference. */
  CHECK(nv_notifications_linux_capabilities(host, &caps) == NV_NOTIFICATIONS_LINUX_OK);
  g_unsetenv("NV_NOTIFICATIONS_BACKEND");
  CHECK(caps.supports_sandboxed_portal);
  CHECK(caps.supports_action_buttons);
  CHECK(!caps.supports_inline_reply); /* `SupportedOptions` advertises no purposes. */
  CHECK(!caps.supports_remote_push);
  CHECK(caps.push_transport == NV_HYBRID_PUSH_TRANSPORT_KIND_NONE);

  const guint events = g_cap.events->len;
  NvNotifCShowRequest r = request("portal-1");
  r.image_uri = (NvNotifCStr){(const uint8_t*)image_uri, strlen(image_uri)};
  r.silent = 1u;
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_OK);
  GVariant* p = nv_mock_last_notify(m);
  CHECK(g_variant_is_of_type(p, G_VARIANT_TYPE("(sa{sv})")));
  const gchar *id = NULL, *sound = NULL, *body = NULL;
  GVariant* n = NULL;
  g_variant_get(p, "(&s@a{sv})", &id, &n);
  CHECK(strcmp(id, "portal-1") == 0);
  CHECK(g_variant_lookup(n, "body", "&s", &body) && strcmp(body, "Parcel <b>42</b> & more") == 0);
  CHECK(g_variant_lookup(n, "sound", "&s", &sound) && strcmp(sound, "silent") == 0);
  GVariant* icon = g_variant_lookup_value(n, "icon", G_VARIANT_TYPE("(sv)"));
  CHECK(icon != NULL);
  g_variant_unref(icon);
  g_variant_unref(n);
  g_variant_unref(p);

  nv_mock_portal_action(m, "portal-1", "nv.action.0", NULL);
  const char* ev = wait_captured(g_cap.events, events + 1u, 2000);
  CHECK(ev != NULL && strcmp(ev, "1|portal-1|open|0|1|myapp://orders/42|order=42,tab=shipping") == 0);
  CHECK(!delivered_has(host, "portal-1")); /* Activated portal notifications are withdrawn. */
  nv_mock_portal_action(m, "portal-1", "nv.action.0", NULL); /* Stale: ignored. */
  nv_mock_portal_action(m, "unknown", "default", NULL);

  CHECK(show_id(host, "portal-2") == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_notifications_linux_cancel(host, (const uint8_t*)"portal-2", 8u) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_mock_wait(m, has_removed, GUINT_TO_POINTER(1u), 2000));
  CHECK(strcmp(g_ptr_array_index(m->removed_ids, 0), "portal-2") == 0);
  g_usleep(100000);
  CHECK(wait_captured(g_cap.events, events + 2u, 0) == NULL);
  nv_notifications_linux_destroy(host);
}

static NvNotificationsLinuxHost* new_portal_host(NvMock* m, guint32 version,
                                                 const gchar* const* purposes, int* inline_reply) {
  nv_mock_set_services(m, NV_MOCK_FDO | NV_MOCK_PORTAL);
  nv_mock_set_portal(m, version, purposes);
  g_setenv("NV_NOTIFICATIONS_BACKEND", "portal", TRUE);
  NvNotificationsLinuxHost* host = new_host();
  NvHybridNotificationsCapabilities caps;
  CHECK(nv_notifications_linux_capabilities(host, &caps) == NV_NOTIFICATIONS_LINUX_OK);
  g_unsetenv("NV_NOTIFICATIONS_BACKEND");
  CHECK(caps.supports_sandboxed_portal);
  *inline_reply = caps.supports_inline_reply;
  return host;
}

/* `purpose` of button `i` of the latest `AddNotification` (NULL when absent). */
static gchar* last_purpose(NvMock* m, gsize i) {
  GVariant* p = nv_mock_last_notify(m);
  GVariant* n = g_variant_get_child_value(p, 1);
  GVariant* buttons = g_variant_lookup_value(n, "buttons", G_VARIANT_TYPE("aa{sv}"));
  GVariant* b = g_variant_get_child_value(buttons, i);
  gchar* purpose = NULL;
  (void)g_variant_lookup(b, "purpose", "s", &purpose);
  g_variant_unref(b);
  g_variant_unref(buttons);
  g_variant_unref(n);
  g_variant_unref(p);
  return purpose;
}

static NvNotifCAction g_reply_actions[3] = {
    {.id = S("like"), .label = S("Like")},
    {.id = S("reply"), .label = S("Reply"), .kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT},
    {.id = S("compose"), .label = S("Open & reply"), .foreground = 1u,
     .kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT}};

static int32_t show_chat(NvNotificationsLinuxHost* host, const char* id) {
  NvNotifCShowRequest r = request(id);
  r.actions = g_reply_actions;
  r.action_count = 3u;
  return nv_notifications_linux_show(host, &r);
}

/* Fires `ActionInvoked(id, action, parameter)` and returns the next captured event (or NULL). */
static const char* fire(NvMock* m, const char* id, const char* action, const char* parameter) {
  const guint n = g_cap.events->len;
  nv_mock_portal_action(m, id, action, parameter != NULL ? g_variant_new_parsed(parameter) : NULL);
  return wait_captured(g_cap.events, n + 1u, 2000);
}

static void test_portal_reply(NvMock* m) {
  const gchar* with[] = {"call.accept", "im.reply-with-text", NULL};
  const gchar* without[] = {"call.accept", "call.decline", NULL};
  int inline_reply = 1;

  /* Portals that do not advertise the purpose: honest capability, plain buttons. */
  NvNotificationsLinuxHost* host = new_portal_host(m, 2u, without, &inline_reply);
  CHECK(!inline_reply);
  CHECK(show_chat(host, "no-reply") == NV_NOTIFICATIONS_LINUX_OK);
  gchar* purpose = last_purpose(m, 1u);
  CHECK(purpose == NULL);
  /* A server that shows the text action as a plain button reports a click. */
  const char* ev = fire(m, "no-reply", "nv.action.1", "@av []");
  CHECK(ev != NULL && strcmp(ev, "1|no-reply|reply|1|0|myapp://orders/42|order=42,tab=shipping") == 0);
  nv_notifications_linux_destroy(host);
  const guint options_reads = nv_mock_count(m, "SupportedOptions");
  host = new_portal_host(m, 1u, with, &inline_reply);
  CHECK(!inline_reply); /* Version 1 has no `SupportedOptions`: never probed. */
  CHECK(nv_mock_count(m, "SupportedOptions") == options_reads);
  CHECK(show_chat(host, "v1") == NV_NOTIFICATIONS_LINUX_OK);
  purpose = last_purpose(m, 1u);
  CHECK(purpose == NULL);
  nv_notifications_linux_destroy(host);

  /* Supported: `im.reply-with-text` buttons and `Replied` events. */
  host = new_portal_host(m, 2u, with, &inline_reply);
  CHECK(inline_reply);
  CHECK(show_chat(host, "chat-a") == NV_NOTIFICATIONS_LINUX_OK);
  purpose = last_purpose(m, 0u);
  CHECK(purpose == NULL);
  purpose = last_purpose(m, 1u);
  CHECK(purpose != NULL && strcmp(purpose, "im.reply-with-text") == 0);
  g_free(purpose);
  /* Spec layout (platform-data, response); background action. */
  ev = fire(m, "chat-a", "nv.action.1", "[<{'activation-token': <'t'>}>, <'On my way'>]");
  CHECK(ev != NULL &&
        strcmp(ev, "3|chat-a|reply|1|0|myapp://orders/42|order=42,tab=shipping|On my way") == 0);
  CHECK(!delivered_has(host, "chat-a")); /* Withdrawn like any activated portal notification. */
  CHECK(fire(m, "chat-a", "nv.action.1", "[<'again'>]") == NULL); /* Stale. */

  /* Foreground text action, bare-response layout, control + Bidi characters stripped. */
  CHECK(show_chat(host, "chat-b") == NV_NOTIFICATIONS_LINUX_OK);
  ev = fire(m, "chat-b", "nv.action.2", "[<'Be\\u001b there\\u202e!\n\tok'>]");
  CHECK(ev != NULL &&
        strcmp(ev, "3|chat-b|compose|2|1|myapp://orders/42|order=42,tab=shipping|Be there!\n\tok") == 0);

  /* Empty or invisible replies are clicks on the text action. */
  CHECK(show_chat(host, "chat-c") == NV_NOTIFICATIONS_LINUX_OK);
  ev = fire(m, "chat-c", "nv.action.1", "[<@a{sv} {}>, <''>]");
  CHECK(ev != NULL && strcmp(ev, "1|chat-c|reply|1|0|myapp://orders/42|order=42,tab=shipping") == 0);
  CHECK(show_chat(host, "chat-d") == NV_NOTIFICATIONS_LINUX_OK);
  ev = fire(m, "chat-d", "nv.action.2", "[<' \\u200f\\u0001'>]");
  CHECK(ev != NULL && strcmp(ev, "1|chat-d|compose|2|1|myapp://orders/42|order=42,tab=shipping") == 0);

  /* Text sent with a plain button or the body is ignored. */
  CHECK(show_chat(host, "chat-e") == NV_NOTIFICATIONS_LINUX_OK);
  ev = fire(m, "chat-e", "nv.action.0", "[<'sneaky'>]");
  CHECK(ev != NULL && strcmp(ev, "1|chat-e|like|0|0|myapp://orders/42|order=42,tab=shipping") == 0);
  CHECK(show_chat(host, "chat-f") == NV_NOTIFICATIONS_LINUX_OK);
  ev = fire(m, "chat-f", "default", "[<'sneaky'>]");
  CHECK(ev != NULL && strcmp(ev, "1|chat-f||-1|1|myapp://orders/42|order=42,tab=shipping") == 0);

  /* Oversized replies are cut to `NV_MAX_NOTIFICATION_REPLY_BYTES` on a UTF-8 boundary. */
  CHECK(show_chat(host, "chat-g") == NV_NOTIFICATIONS_LINUX_OK);
  GString* big = g_string_new("[<'");
  for (guint i = 0u; i < NV_MAX_NOTIFICATION_REPLY_BYTES - 1u; ++i) g_string_append_c(big, 'x');
  g_string_append(big, "\\u00e9tail'>]"); /* `é` straddles the cap. */
  ev = fire(m, "chat-g", "nv.action.1", big->str);
  g_string_free(big, TRUE);
  const char* reply = ev != NULL ? strrchr(ev, '|') + 1 : NULL;
  CHECK(reply != NULL && strlen(reply) == NV_MAX_NOTIFICATION_REPLY_BYTES - 1u);
  CHECK(strspn(reply, "x") == NV_MAX_NOTIFICATION_REPLY_BYTES - 1u);

  /* No `Dismissed`/extra events leaked from any of the above. */
  const guint total = g_cap.events->len;
  g_usleep(100000);
  CHECK(g_cap.events->len == total);
  nv_notifications_linux_destroy(host);
  nv_mock_set_portal(m, 2u, NULL);
}

typedef struct PushResult {
  GMutex mu;
  int calls;
  int32_t status;
  gchar* endpoint;
} PushResult;

static void on_push_done(void* ctx, int32_t status, const uint8_t* endpoint, size_t len) {
  PushResult* r = (PushResult*)ctx;
  g_mutex_lock(&r->mu);
  r->calls += 1;
  r->status = status;
  g_free(r->endpoint);
  r->endpoint = endpoint != NULL ? g_strndup((const char*)endpoint, len) : NULL;
  g_mutex_unlock(&r->mu);
}

static int push_done(PushResult* r, int calls, int timeout_ms) {
  const gint64 deadline = g_get_monotonic_time() + (gint64)timeout_ms * 1000;
  for (;;) {
    g_mutex_lock(&r->mu);
    const int ok = r->calls >= calls;
    g_mutex_unlock(&r->mu);
    if (ok || g_get_monotonic_time() >= deadline) return ok;
    g_usleep(5000);
  }
}

static void test_unified_push(NvMock* m, const char* state_file) {
  nv_mock_set_services(m, NV_MOCK_FDO | NV_MOCK_DISTRIBUTOR);
  NvNotificationsLinuxHost* host = new_host();
  PushResult res = {0};
  CHECK(nv_notifications_linux_register_push(host, (const uint8_t*)"BVapid", 6u, on_push_done, &res) ==
        NV_NOTIFICATIONS_LINUX_OK);
  CHECK(push_done(&res, 1, 5000) && res.status == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(strcmp(m->up_service, APP_ID) == 0);
  gchar* expected = g_strconcat("https://push.example/ep/", m->up_token, NULL);
  CHECK(strcmp(res.endpoint, expected) == 0);
  CHECK(wait_captured(g_cap.endpoints, 1u, 2000) != NULL);
  CHECK(strcmp(g_ptr_array_index(g_cap.endpoints, 0), expected) == 0);
  CHECK(g_file_test(state_file, G_FILE_TEST_IS_REGULAR));
  PushResult cur = {0};
  CHECK(nv_notifications_linux_current_push(host, on_push_done, &cur) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(cur.calls == 1 && strcmp(cur.endpoint, expected) == 0);
  g_free(cur.endpoint);

  nv_mock_up_message(m, m->up_token, "hello", 5u, "m-1");
  const char* push = wait_captured(g_cap.pushes, 1u, 2000);
  CHECK(push != NULL && strcmp(push, "m-1|hello|") == 0);
  const guint8 binary[] = {0x00, 0xFF, 0x10};
  nv_mock_up_message(m, m->up_token, binary, sizeof(binary), NULL);
  push = wait_captured(g_cap.pushes, 2u, 2000);
  CHECK(push != NULL && g_str_has_prefix(push, "unifiedpush-") &&
        g_str_has_suffix(push, "|AP8Q|encoding=base64"));
  nv_mock_up_message(m, "forged-token", "evil", 4u, NULL); /* Unknown token: ignored. */
  g_usleep(100000);
  CHECK(wait_captured(g_cap.pushes, 3u, 0) == NULL);

  /* Re-registering after a restart reuses the persisted token. */
  gchar* token = g_strdup(m->up_token);
  nv_notifications_linux_destroy(host);
  host = new_host();
  CHECK(nv_notifications_linux_register_push(host, NULL, 0u, on_push_done, &res) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(push_done(&res, 2, 5000) && res.status == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(strcmp(m->up_token, token) == 0);
  g_free(token);

  CHECK(nv_notifications_linux_unregister_push(host, on_push_done, &res) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(push_done(&res, 3, 5000) && res.status == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(nv_notifications_linux_current_push(host, on_push_done, &cur) == NV_NOTIFICATIONS_LINUX_NOT_FOUND);
  CHECK(!g_file_test(state_file, G_FILE_TEST_EXISTS));

  /* Destroying the host while a registration is in flight reports CANCELLED exactly once. */
  m->up_hold = 1;
  CHECK(nv_notifications_linux_register_push(host, NULL, 0u, on_push_done, &res) == NV_NOTIFICATIONS_LINUX_OK);
  g_usleep(200000);
  CHECK(res.calls == 3);
  nv_notifications_linux_destroy(host);
  CHECK(res.calls == 4 && res.status == NV_NOTIFICATIONS_LINUX_CANCELLED);
  m->up_hold = 0;
  g_free(res.endpoint);
  g_free(expected);
}

static void test_no_services(NvMock* m) {
  nv_mock_set_services(m, 0u);
  NvNotificationsLinuxHost* host = new_host();
  NvHybridNotificationsCapabilities caps;
  CHECK(nv_notifications_linux_capabilities(host, &caps) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(!caps.supports_scheduling && !caps.supports_action_buttons && !caps.supports_remote_push);
  CHECK(caps.supports_app_badge); /* The launcher signal needs only the session bus. */
  uint8_t perm = 9u;
  CHECK(nv_notifications_linux_check_permission(host, &perm) == NV_NOTIFICATIONS_LINUX_OK);
  CHECK(perm == NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED);
  NvNotifCShowRequest r = request("x");
  CHECK(nv_notifications_linux_show(host, &r) == NV_NOTIFICATIONS_LINUX_UNSUPPORTED);
  PushResult res = {0};
  CHECK(nv_notifications_linux_register_push(host, NULL, 0u, on_push_done, &res) ==
        NV_NOTIFICATIONS_LINUX_UNSUPPORTED);
  CHECK(res.calls == 0);
  nv_notifications_linux_destroy(host);
}

int main(void) {
  g_mutex_init(&g_cap.mu);
  g_cap.events = g_ptr_array_new_with_free_func(g_free);
  g_cap.pushes = g_ptr_array_new_with_free_func(g_free);
  g_cap.endpoints = g_ptr_array_new_with_free_func(g_free);

  /* Isolated XDG dirs: a discoverable desktop entry and a private push-state directory. */
  gchar* home = g_dir_make_tmp("nv-notif-bus-XXXXXX", NULL);
  gchar* apps = g_build_filename(home, "applications", NULL);
  g_mkdir_with_parents(apps, 0700);
  gchar* desktop = g_build_filename(apps, APP_ID ".desktop", NULL);
  CHECK(g_file_set_contents(desktop, "[Desktop Entry]\nType=Application\nName=T\nExec=t\n", -1, NULL));
  gchar* icon = g_build_filename(home, "icon.png", NULL);
  CHECK(g_file_set_contents(icon, "\x89PNG\r\n\x1a\n", 8, NULL));
  gchar* icon_uri = g_filename_to_uri(icon, NULL, NULL);
  gchar* state = g_build_filename(home, "nativeview", "unifiedpush", APP_ID ".state", NULL);
  g_setenv("XDG_DATA_HOME", home, TRUE);
  g_unsetenv("FLATPAK_ID");
  g_unsetenv("SNAP");
  g_unsetenv("UNIFIEDPUSH_DISTRIBUTOR");
  g_unsetenv("NV_NOTIFICATIONS_BACKEND");
  g_set_prgname(APP_ID);

  static NvMock mock;
  nv_mock_start(&mock, 2u);
  test_freedesktop(&mock, icon_uri);
  test_portal(&mock, icon_uri);
  test_portal_reply(&mock);
  test_unified_push(&mock, state);
  test_no_services(&mock);
  nv_mock_stop(&mock);

  g_ptr_array_unref(g_cap.events);
  g_ptr_array_unref(g_cap.pushes);
  g_ptr_array_unref(g_cap.endpoints);
  g_mutex_clear(&g_cap.mu);
  g_free(icon_uri);
  g_free(icon);
  g_free(desktop);
  g_free(apps);
  g_free(state);
  g_free(home);
  puts("PASS: notifications_linux_bus");
  return 0;
}
