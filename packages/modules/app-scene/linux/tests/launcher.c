/* Run under dbus-run-session. Exercise the real asynchronous GIO sender and wire types. */
#include <nv/app_scene/linux/shell_core.h>
#include <gio/gio.h>

static const char* uri = "application://org.nativeview.ProgressTest.desktop";
static GMainLoop* loop;
static int step;

static void receive(GDBusConnection* connection, const char* sender, const char* path,
                    const char* interface, const char* signal, GVariant* body, void* context) {
  const char* target;
  GVariant* props;
  gboolean urgent, visible;
  double value;
  (void)connection; (void)sender; (void)path; (void)interface; (void)signal; (void)context;
  g_variant_get(body, "(&s@a{sv})", &target, &props);
  g_assert_cmpstr(target, ==, uri);
  g_assert_true(g_variant_lookup(props, "progress-visible", "b", &visible));
  g_assert_true(g_variant_lookup(props, "urgent", "b", &urgent));
  g_assert_true(g_variant_lookup(props, "progress", "d", &value));
  g_variant_unref(props);
  switch (step++) {
    case 0:
      g_assert_true(visible && urgent);
      g_assert_cmpfloat(value, ==, 1.0);
      nv_as_linux_set_progress(uri, 1, 0, 25);
      break;
    case 1:
      g_assert_true(visible && !urgent);
      g_assert_cmpfloat(value, ==, 0.25);
      g_assert_cmpint(nv_as_linux_set_app_badge(uri, (const uint8_t*)"!", 1, 1), ==, NV_AS_LINUX_OK);
      break;
    case 2:
      g_assert_true(visible && urgent);
      nv_as_linux_set_progress(uri, 0, 0, 0);
      break;
    case 3:
      g_assert_true(!visible && urgent);
      g_assert_cmpfloat(value, ==, 0.0);
      g_assert_cmpint(nv_as_linux_set_app_badge(uri, NULL, 0, 0), ==, NV_AS_LINUX_OK);
      break;
    default:
      g_assert_true(!visible && !urgent);
      g_main_loop_quit(loop);
  }
}

static gboolean timed_out(gpointer context) {
  (void)context;
  g_error("missing LauncherEntry.Update at step %d", step);
  return G_SOURCE_REMOVE;
}

int main(int argc, char** argv) {
  if (argc == 2) {
    if (g_str_equal(argv[1], "exit")) {
      nv_as_linux_set_progress(uri, 0, 0, 0);
      return 0; /* The worker must publish Clear before the process exits. */
    }
    g_setenv("DBUS_SESSION_BUS_ADDRESS", "unix:path=/missing-nativeview-test-bus", TRUE);
    g_assert_cmpint(nv_as_linux_set_app_badge(uri, NULL, 0, 0), ==, NV_AS_LINUX_UNSUPPORTED);
    return 0;
  }
  char* child[] = {argv[0], "offline", NULL};
  int status;
  g_assert_true(g_spawn_sync(NULL, child, NULL, 0, NULL, NULL, NULL, NULL, &status, NULL));
  g_assert_cmpint(status, ==, 0);
  const char* invalid[] = {"", ".", "..", "/", "application://", "application://..",
                           "application://a/b", "application://a\n", "application://\xff"};
  for (size_t i = 0; i < G_N_ELEMENTS(invalid); ++i) {
    g_assert_cmpint(nv_as_linux_set_app_badge(invalid[i], NULL, 0, 0), ==, NV_AS_LINUX_INVALID_ARG);
    nv_as_linux_set_progress(invalid[i], 1, 0, 20);
  }
  g_setenv("GIO_LAUNCHED_DESKTOP_FILE", "/bad/..", TRUE);
  g_assert_cmpint(nv_as_linux_set_app_badge(NULL, NULL, 0, 0), ==, NV_AS_LINUX_INVALID_ARG);
  g_unsetenv("GIO_LAUNCHED_DESKTOP_FILE");
  GDBusConnection* bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, NULL);
  g_assert_nonnull(bus);
  loop = g_main_loop_new(NULL, FALSE);
  guint subscription = g_dbus_connection_signal_subscribe(bus, NULL,
      "com.canonical.Unity.LauncherEntry", "Update", NULL, uri,
      G_DBUS_SIGNAL_FLAGS_NONE, receive, NULL, NULL);
  guint timeout = g_timeout_add_seconds(10, timed_out, NULL);
  nv_as_linux_set_progress(uri, 1, 1, 255);
  g_main_loop_run(loop);
  g_assert_cmpint(step, ==, 5);
  child[1] = "exit";
  g_assert_true(g_spawn_sync(NULL, child, NULL, 0, NULL, NULL, NULL, NULL, &status, NULL));
  g_assert_cmpint(status, ==, 0);
  g_main_loop_run(loop);
  g_assert_cmpint(step, ==, 6);
  g_source_remove(timeout);
  g_dbus_connection_signal_unsubscribe(bus, subscription);
  g_main_loop_unref(loop);
  g_object_unref(bus);
  return 0;
}
