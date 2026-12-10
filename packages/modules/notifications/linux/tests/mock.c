/* Mock session services for the Linux notifications private-bus test (see mock.h). */
#include "mock.h"

#include <glib/gstdio.h>
#include <stdlib.h>
#include <signal.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

static const char kXml[] =
    "<node>"
    "<interface name='org.freedesktop.Notifications'>"
    "<method name='GetCapabilities'><arg type='as' direction='out'/></method>"
    "<method name='Notify'><arg type='s' direction='in'/><arg type='u' direction='in'/>"
    "<arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='s' direction='in'/>"
    "<arg type='as' direction='in'/><arg type='a{sv}' direction='in'/><arg type='i' direction='in'/>"
    "<arg type='u' direction='out'/></method>"
    "<method name='CloseNotification'><arg type='u' direction='in'/></method>"
    "<signal name='ActionInvoked'><arg type='u'/><arg type='s'/></signal>"
    "<signal name='NotificationClosed'><arg type='u'/><arg type='u'/></signal>"
    "</interface>"
    "<interface name='org.freedesktop.portal.Notification'>"
    "<method name='AddNotification'><arg type='s' direction='in'/><arg type='a{sv}' direction='in'/></method>"
    "<method name='RemoveNotification'><arg type='s' direction='in'/></method>"
    "<signal name='ActionInvoked'><arg type='s'/><arg type='s'/><arg type='av'/></signal>"
    "<property name='version' type='u' access='read'/>"
    "<property name='SupportedOptions' type='a{sv}' access='read'/>"
    "</interface>"
    "<interface name='org.unifiedpush.Distributor2'>"
    "<method name='Register'><arg type='a{sv}' direction='in'/><arg type='a{sv}' direction='out'/></method>"
    "<method name='Unregister'><arg type='a{sv}' direction='in'/></method>"
    "</interface>"
    "</node>";

static const char* const kNames[] = {"org.freedesktop.Notifications",
                                     "org.freedesktop.portal.Desktop", NV_MOCK_DISTRIBUTOR_NAME};

static void record(NvMock* m, const char* method) {
  g_mutex_lock(&m->mu);
  g_ptr_array_add(m->calls, g_strdup(method));
  g_mutex_unlock(&m->mu);
}

/* Calls a connector method (fire-and-forget, as the spec requires). */
static void call_connector(NvMock* m, const char* service, const char* method, GVariant* dict) {
  g_dbus_connection_call(m->conn, service, "/org/unifiedpush/Connector",
                         "org.unifiedpush.Connector2", method, g_variant_new_tuple(&dict, 1),
                         G_VARIANT_TYPE("(a{sv})"), G_DBUS_CALL_FLAGS_NONE, 5000, NULL, NULL, NULL);
}

static GVariant* token_dict(const char* token, const char* key, GVariant* value) {
  GVariantBuilder b;
  g_variant_builder_init(&b, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&b, "{sv}", "token", g_variant_new_string(token));
  if (key != NULL) g_variant_builder_add(&b, "{sv}", key, value);
  return g_variant_builder_end(&b);
}

static void on_method(GDBusConnection* conn, const gchar* sender, const gchar* path,
                      const gchar* iface, const gchar* method, GVariant* params,
                      GDBusMethodInvocation* inv, gpointer data) {
  (void)conn; (void)sender; (void)path; (void)iface;
  NvMock* m = (NvMock*)data;
  record(m, method);
  if (strcmp(method, "GetCapabilities") == 0) {
    const gchar* caps[] = {"actions", "body", "body-markup", NULL};
    g_dbus_method_invocation_return_value(inv, g_variant_new("(^as)", caps));
  } else if (strcmp(method, "Notify") == 0 || strcmp(method, "AddNotification") == 0) {
    g_mutex_lock(&m->mu);
    g_ptr_array_add(m->notify_params, g_variant_ref(params));
    const guint32 id = ++m->next_id;
    g_mutex_unlock(&m->mu);
    g_dbus_method_invocation_return_value(
        inv, strcmp(method, "Notify") == 0 ? g_variant_new("(u)", id) : NULL);
  } else if (strcmp(method, "CloseNotification") == 0) {
    guint32 id = 0u;
    g_variant_get(params, "(u)", &id);
    g_mutex_lock(&m->mu);
    g_array_append_val(m->closed_ids, id);
    g_mutex_unlock(&m->mu);
    g_dbus_method_invocation_return_value(inv, NULL);
    nv_mock_fdo_closed(m, id, 3u);
  } else if (strcmp(method, "RemoveNotification") == 0) {
    const gchar* id = NULL;
    g_variant_get(params, "(&s)", &id);
    g_mutex_lock(&m->mu);
    g_ptr_array_add(m->removed_ids, g_strdup(id));
    g_mutex_unlock(&m->mu);
    g_dbus_method_invocation_return_value(inv, NULL);
  } else if (strcmp(method, "Register") == 0) {
    GVariant* dict = g_variant_get_child_value(params, 0);
    const gchar *service = NULL, *token = NULL;
    g_variant_lookup(dict, "service", "&s", &service);
    g_variant_lookup(dict, "token", "&s", &token);
    g_mutex_lock(&m->mu);
    g_free(m->up_service);
    g_free(m->up_token);
    m->up_service = g_strdup(service);
    m->up_token = g_strdup(token);
    const int hold = m->up_hold;
    if (hold) g_ptr_array_add(m->held, g_object_ref(inv));
    g_mutex_unlock(&m->mu);
    if (!hold) {
      GVariantBuilder b;
      g_variant_builder_init(&b, G_VARIANT_TYPE("a{sv}"));
      g_variant_builder_add(&b, "{sv}", "success", g_variant_new_string("REGISTRATION_SUCCEEDED"));
      g_dbus_method_invocation_return_value(inv, g_variant_new("(a{sv})", &b));
      gchar* endpoint = g_strconcat("https://push.example/ep/", token, NULL);
      call_connector(m, service, "NewEndpoint",
                     token_dict(token, "endpoint", g_variant_new_take_string(endpoint)));
    }
    g_variant_unref(dict);
  } else if (strcmp(method, "Unregister") == 0) {
    GVariant* dict = g_variant_get_child_value(params, 0);
    const gchar* token = NULL;
    g_variant_lookup(dict, "token", "&s", &token);
    g_dbus_method_invocation_return_value(inv, NULL); /* DBUS_0.3.0: `Unregister` returns `()`. */
    g_mutex_lock(&m->mu);
    gchar* service = g_strdup(m->up_service);
    g_mutex_unlock(&m->mu);
    if (service != NULL) call_connector(m, service, "Unregistered", token_dict(token, NULL, NULL));
    g_free(service);
    g_variant_unref(dict);
  }
}

static GVariant* on_get_property(GDBusConnection* conn, const gchar* sender, const gchar* path,
                                 const gchar* iface, const gchar* prop, GError** error,
                                 gpointer data) {
  (void)conn; (void)sender; (void)path; (void)iface; (void)error;
  NvMock* m = (NvMock*)data;
  g_mutex_lock(&m->mu);
  GVariant* value = NULL;
  if (strcmp(prop, "version") == 0) {
    value = g_variant_new_uint32(m->portal_version);
  } else {
    GVariantBuilder b;
    g_variant_builder_init(&b, G_VARIANT_TYPE_VARDICT);
    if (m->portal_purposes != NULL) {
      g_variant_builder_add(&b, "{sv}", "button-purpose",
                            g_variant_new_strv((const gchar* const*)m->portal_purposes, -1));
    }
    value = g_variant_builder_end(&b);
  }
  g_mutex_unlock(&m->mu);
  record(m, prop);
  return value;
}

void nv_mock_set_portal(NvMock* m, guint32 version, const gchar* const* purposes) {
  g_mutex_lock(&m->mu);
  m->portal_version = version;
  g_strfreev(m->portal_purposes);
  m->portal_purposes = g_strdupv((gchar**)purposes);
  g_mutex_unlock(&m->mu);
}

static void on_launcher(GDBusConnection* conn, const gchar* sender, const gchar* path,
                        const gchar* iface, const gchar* signal, GVariant* params, gpointer data) {
  (void)conn; (void)sender; (void)path; (void)iface; (void)signal;
  NvMock* m = (NvMock*)data;
  g_mutex_lock(&m->mu);
  g_ptr_array_add(m->launcher, g_variant_ref(params));
  g_mutex_unlock(&m->mu);
}

static const GDBusInterfaceVTable kVTable = {on_method, on_get_property, NULL, {0}};

typedef struct Job {
  void (*fn)(NvMock* m, void* arg);
  NvMock* m;
  void* arg;
  int done;
  GMutex mu;
  GCond cond;
} Job;

static gboolean job_run(gpointer data) {
  Job* job = (Job*)data;
  job->fn(job->m, job->arg);
  g_mutex_lock(&job->mu);
  job->done = 1;
  g_cond_signal(&job->cond);
  g_mutex_unlock(&job->mu);
  return G_SOURCE_REMOVE;
}

static void on_mock_thread(NvMock* m, void (*fn)(NvMock* m, void* arg), void* arg) {
  Job job = {fn, m, arg, 0, {0}, {0}};
  g_mutex_init(&job.mu);
  g_cond_init(&job.cond);
  g_main_context_invoke(m->ctx, job_run, &job);
  g_mutex_lock(&job.mu);
  while (!job.done) g_cond_wait(&job.cond, &job.mu);
  g_mutex_unlock(&job.mu);
  g_mutex_clear(&job.mu);
  g_cond_clear(&job.cond);
}

static void setup(NvMock* m, void* arg) {
  (void)arg;
  m->conn = g_dbus_connection_new_for_address_sync(
      m->address,
      G_DBUS_CONNECTION_FLAGS_AUTHENTICATION_CLIENT | G_DBUS_CONNECTION_FLAGS_MESSAGE_BUS_CONNECTION,
      NULL, NULL, NULL);
  g_assert_nonnull(m->conn);
  GDBusNodeInfo* node = g_dbus_node_info_new_for_xml(kXml, NULL);
  g_assert_nonnull(node);
  m->ids[0] = g_dbus_connection_register_object(m->conn, "/org/freedesktop/Notifications",
                                                node->interfaces[0], &kVTable, m, NULL, NULL);
  m->ids[1] = g_dbus_connection_register_object(m->conn, "/org/freedesktop/portal/desktop",
                                                node->interfaces[1], &kVTable, m, NULL, NULL);
  m->ids[2] = g_dbus_connection_register_object(m->conn, "/org/unifiedpush/Distributor",
                                                node->interfaces[2], &kVTable, m, NULL, NULL);
  m->ids[3] = g_dbus_connection_signal_subscribe(
      m->conn, NULL, "com.canonical.Unity.LauncherEntry", "Update", NULL, NULL,
      G_DBUS_SIGNAL_FLAGS_NONE, on_launcher, m, NULL);
  g_dbus_node_info_unref(node);
}

static gpointer mock_thread(gpointer data) {
  NvMock* m = (NvMock*)data;
  g_main_context_push_thread_default(m->ctx);
  g_main_loop_run(m->loop);
  g_main_context_pop_thread_default(m->ctx);
  return NULL;
}

/* Starts a private `dbus-daemon` with a permissive session policy and exports its address as
 * `DBUS_SESSION_BUS_ADDRESS` for the code under test. */
static GPid g_daemon_pid;

/* A failing CHECK exits the process: never leave the private daemon running behind it. */
static void kill_daemon_at_exit(void) {
  if (g_daemon_pid > 0) kill(g_daemon_pid, SIGTERM);
}

static void spawn_daemon(NvMock* m) {
  m->config_dir = g_dir_make_tmp("nv-mock-bus-XXXXXX", NULL);
  g_assert_nonnull(m->config_dir);
  gchar* config = g_build_filename(m->config_dir, "bus.conf", NULL);
  gchar* xml = g_strdup_printf(
      "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" "
      "\"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">"
      "<busconfig><type>session</type><listen>unix:tmpdir=%s</listen>"
      "<auth>EXTERNAL</auth><policy context=\"default\"><allow send_destination=\"*\" "
      "eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
      m->config_dir);
  g_assert_true(g_file_set_contents(config, xml, -1, NULL));
  gchar* config_arg = g_strconcat("--config-file=", config, NULL);
  gchar* argv[] = {(gchar*)"dbus-daemon", config_arg, (gchar*)"--nofork", (gchar*)"--print-address",
                   NULL};
  gint out_fd = -1;
  GError* err = NULL;
  g_assert_true(g_spawn_async_with_pipes(NULL, argv, NULL,
                                         G_SPAWN_SEARCH_PATH | G_SPAWN_DO_NOT_REAP_CHILD | G_SPAWN_STDERR_TO_DEV_NULL, NULL,
                                         NULL, &m->daemon, NULL, &out_fd, NULL, &err));
  GIOChannel* ch = g_io_channel_unix_new(out_fd);
  gchar* line = NULL;
  g_assert_true(g_io_channel_read_line(ch, &line, NULL, NULL, NULL) == G_IO_STATUS_NORMAL);
  g_io_channel_shutdown(ch, FALSE, NULL); /* Closes `out_fd`; closing it again could hit a reused fd. */
  g_io_channel_unref(ch);
  m->address = g_strstrip(line);
  g_daemon_pid = m->daemon;
  atexit(kill_daemon_at_exit);
  g_setenv("DBUS_SESSION_BUS_ADDRESS", m->address, TRUE);
  g_free(config_arg);
  g_free(xml);
  g_free(config);
}

void nv_mock_start(NvMock* m, guint32 portal_version) {
  memset(m, 0, sizeof(*m));
  g_mutex_init(&m->mu);
  m->calls = g_ptr_array_new_with_free_func(g_free);
  m->notify_params = g_ptr_array_new_with_free_func((GDestroyNotify)g_variant_unref);
  m->closed_ids = g_array_new(FALSE, FALSE, sizeof(guint32));
  m->removed_ids = g_ptr_array_new_with_free_func(g_free);
  m->launcher = g_ptr_array_new_with_free_func((GDestroyNotify)g_variant_unref);
  m->held = g_ptr_array_new_with_free_func(g_object_unref);
  m->portal_version = portal_version;
  spawn_daemon(m);
  m->ctx = g_main_context_new();
  m->loop = g_main_loop_new(m->ctx, FALSE);
  m->thread = g_thread_new("nv-mock-bus", mock_thread, m);
  on_mock_thread(m, setup, NULL);
}

static void teardown(NvMock* m, void* arg) {
  (void)arg;
  for (guint i = 0u; i < m->held->len; ++i) {
    g_dbus_method_invocation_return_dbus_error(g_ptr_array_index(m->held, i),
                                               "org.example.Error.Shutdown", "mock stopped");
  }
  g_ptr_array_set_size(m->held, 0u);
  for (int i = 0; i < 3; ++i) g_dbus_connection_unregister_object(m->conn, m->ids[i]);
  g_dbus_connection_signal_unsubscribe(m->conn, m->ids[3]);
  g_dbus_connection_close_sync(m->conn, NULL, NULL);
  g_clear_object(&m->conn);
}

void nv_mock_stop(NvMock* m) {
  on_mock_thread(m, teardown, NULL);
  g_main_loop_quit(m->loop);
  g_thread_join(m->thread);
  g_main_loop_unref(m->loop);
  g_main_context_unref(m->ctx);
  kill(m->daemon, SIGTERM);
  int status = 0;
  (void)waitpid(m->daemon, &status, 0);
  g_daemon_pid = 0;
  g_spawn_close_pid(m->daemon);
  gchar* config = g_build_filename(m->config_dir, "bus.conf", NULL);
  (void)g_remove(config);
  (void)g_rmdir(m->config_dir);
  g_free(config);
  g_free(m->config_dir);
  g_free(m->address);
  g_unsetenv("DBUS_SESSION_BUS_ADDRESS");
  g_ptr_array_unref(m->calls);
  g_ptr_array_unref(m->notify_params);
  g_array_unref(m->closed_ids);
  g_ptr_array_unref(m->removed_ids);
  g_ptr_array_unref(m->launcher);
  g_ptr_array_unref(m->held);
  g_free(m->up_service);
  g_free(m->up_token);
  g_strfreev(m->portal_purposes);
  g_mutex_clear(&m->mu);
}

void nv_mock_set_services(NvMock* m, guint mask) {
  for (guint i = 0u; i < 3u; ++i) {
    const guint bit = 1u << i;
    if ((mask & bit) == (m->names & bit)) continue;
    GVariant* reply = g_dbus_connection_call_sync(
        m->conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        (mask & bit) ? "RequestName" : "ReleaseName",
        (mask & bit) ? g_variant_new("(su)", kNames[i], 4u) : g_variant_new("(s)", kNames[i]),
        NULL, G_DBUS_CALL_FLAGS_NONE, 5000, NULL, NULL);
    g_assert_nonnull(reply);
    g_variant_unref(reply);
  }
  m->names = mask;
}

static void emit(NvMock* m, const char* path, const char* iface, const char* signal,
                 GVariant* params) {
  g_assert_true(g_dbus_connection_emit_signal(m->conn, NULL, path, iface, signal, params, NULL));
  g_assert_true(g_dbus_connection_flush_sync(m->conn, NULL, NULL));
}

void nv_mock_fdo_action(NvMock* m, guint32 id, const char* key) {
  emit(m, "/org/freedesktop/Notifications", "org.freedesktop.Notifications", "ActionInvoked",
       g_variant_new("(us)", id, key));
}

void nv_mock_fdo_closed(NvMock* m, guint32 id, guint32 reason) {
  emit(m, "/org/freedesktop/Notifications", "org.freedesktop.Notifications",
       "NotificationClosed", g_variant_new("(uu)", id, reason));
}

void nv_mock_portal_action(NvMock* m, const char* id, const char* action, GVariant* parameter) {
  if (parameter == NULL) parameter = g_variant_new_array(G_VARIANT_TYPE_VARIANT, NULL, 0u);
  emit(m, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Notification",
       "ActionInvoked", g_variant_new("(ss@av)", id, action, parameter));
}

void nv_mock_up_message(NvMock* m, const char* token, const void* data, gsize len, const char* id) {
  g_mutex_lock(&m->mu);
  gchar* service = g_strdup(m->up_service);
  g_mutex_unlock(&m->mu);
  g_assert_nonnull(service);
  GVariantBuilder b;
  g_variant_builder_init(&b, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&b, "{sv}", "token", g_variant_new_string(token));
  g_variant_builder_add(&b, "{sv}", "message",
                        g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, data, len, 1u));
  if (id != NULL) g_variant_builder_add(&b, "{sv}", "id", g_variant_new_string(id));
  GVariant* reply = g_dbus_connection_call_sync(
      m->conn, service, "/org/unifiedpush/Connector", "org.unifiedpush.Connector2", "Message",
      g_variant_new("(a{sv})", &b), G_VARIANT_TYPE("(a{sv})"), G_DBUS_CALL_FLAGS_NONE, 5000, NULL,
      NULL);
  g_assert_nonnull(reply);
  if (id != NULL) {
    GVariant* dict = g_variant_get_child_value(reply, 0);
    const gchar* echoed = NULL;
    g_assert_true(g_variant_lookup(dict, "id", "&s", &echoed));
    g_assert_cmpstr(echoed, ==, id);
    g_variant_unref(dict);
  }
  g_variant_unref(reply);
  g_free(service);
}

void nv_mock_up_new_endpoint(NvMock* m, const char* token, const char* endpoint) {
  g_mutex_lock(&m->mu);
  gchar* service = g_strdup(m->up_service);
  g_mutex_unlock(&m->mu);
  g_assert_nonnull(service);
  GVariant* reply = g_dbus_connection_call_sync(
      m->conn, service, "/org/unifiedpush/Connector", "org.unifiedpush.Connector2", "NewEndpoint",
      g_variant_new_tuple((GVariant*[]){token_dict(token, "endpoint", g_variant_new_string(endpoint))}, 1),
      G_VARIANT_TYPE("(a{sv})"), G_DBUS_CALL_FLAGS_NONE, 5000, NULL, NULL);
  g_assert_nonnull(reply);
  g_variant_unref(reply);
  g_free(service);
}

int nv_mock_wait(NvMock* m, int (*pred)(NvMock* m, void* arg), void* arg, int timeout_ms) {
  const gint64 deadline = g_get_monotonic_time() + (gint64)timeout_ms * 1000;
  for (;;) {
    g_mutex_lock(&m->mu);
    const int ok = pred(m, arg);
    g_mutex_unlock(&m->mu);
    if (ok) return 1;
    if (g_get_monotonic_time() >= deadline) return 0;
    g_usleep(5000);
  }
}

guint nv_mock_count(NvMock* m, const char* method) {
  guint n = 0u;
  g_mutex_lock(&m->mu);
  for (guint i = 0u; i < m->calls->len; ++i) {
    if (strcmp(g_ptr_array_index(m->calls, i), method) == 0) ++n;
  }
  g_mutex_unlock(&m->mu);
  return n;
}

GVariant* nv_mock_last_notify(NvMock* m) {
  g_mutex_lock(&m->mu);
  GVariant* v = m->notify_params->len > 0u
                    ? g_variant_ref(g_ptr_array_index(m->notify_params, m->notify_params->len - 1u))
                    : NULL;
  g_mutex_unlock(&m->mu);
  return v;
}
