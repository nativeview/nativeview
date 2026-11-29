// nve-gtk-shell: runs an NVE app (built-in counter demo, a `cdylib`, or a paired `nve dev`
// server) in a native GTK4 window, persisting the app's state across launches.
#include "NveGtkDirectModules.hpp"
#include "NveGtkHost.hpp"

#include "NveDesktopMenuGtk.hpp"
#include <nve/host/demo_counter_app.hpp>
#include <nve/host/launch_options.hpp>

#if defined(__unix__) || defined(__APPLE__)
#include <glib-unix.h>
#include <csignal>
#endif

#include <cstdlib>
#include <cstring>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

using nve::gtk::NveGtkDirectModules;
using nve::gtk::NveGtkHost;

struct LaunchState : nve::host::LaunchOptions {
  GtkApplication* app = nullptr;
  // Declared BEFORE `host` so `host` (and any active direct-FFI ops leases) tears down first.
  NveGtkDirectModules direct_modules;
  bool direct_modules_registered = false;
  std::unique_ptr<NveGtkHost> host;
  std::unique_ptr<nve::desktop_menu::GtkDesktopMenuHost> desktop_menu_host;
  std::unique_ptr<nve::hybrid::DesktopMenuHostRegistration> desktop_menu_reg;
};

void persist_state(LaunchState* s, const char* trigger) {
  if (s->no_state || s->host == nullptr || s->host->is_paired()) return;
  if (s->host->save_state(s->state_path, s->schema_version)) {
    std::cerr << "[nve-gtk-shell] saved app state to " << s->state_path << " (" << trigger << ")\n";
  }
}

gboolean on_close_request(GtkWindow*, gpointer data) {
  persist_state(static_cast<LaunchState*>(data), "window-close");
  return FALSE;
}

#if defined(__unix__) || defined(__APPLE__)
gboolean on_termination_signal(gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  persist_state(s, "signal");
  g_application_quit(G_APPLICATION(s->app));
  return G_SOURCE_REMOVE;
}
#endif

bool attach_builtin(NveGtkHost& host) { return host.attach_interface(&nve::host::demo::CounterApp::get_interface); }

void on_window_scale_notify(GObject* object, GParamSpec*, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  if (s != nullptr && GTK_IS_WIDGET(object)) {
    s->direct_modules.system_env().set_scale_factor(
        static_cast<double>(gtk_widget_get_scale_factor(GTK_WIDGET(object))));
  }
}

void on_activate(GtkApplication* app, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  if (!s->direct_modules_registered) {
    s->direct_modules_registered = s->direct_modules.register_all(
        nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION), &nve_runtime_register_wire_bridge);
  }
  GtkWidget* window = gtk_application_window_new(app);
  gtk_window_set_title(GTK_WINDOW(window), "NVE GTK4 Host Shell");
  gtk_window_set_default_size(GTK_WINDOW(window), s->width, s->height);
  s->direct_modules.set_parent_window(GTK_WINDOW(window));
  s->direct_modules.system_env().set_scale_factor(
      static_cast<double>(gtk_widget_get_scale_factor(window)));
  g_signal_connect(
      window, "notify::scale-factor", nve::gtk::gtk_detail::to_gcallback(&on_window_scale_notify), s);
  s->host = std::make_unique<NveGtkHost>(nve::gtk::GtkHostConfig{
      .surface_id = 1u,
      .width = static_cast<float>(s->width),
      .height = static_cast<float>(s->height),
      .scale_factor = 1.0f,
  });
  s->host->attach_window_resize(GTK_WINDOW(window));
  g_signal_connect(window, "close-request", nve::gtk::gtk_detail::to_gcallback(&on_close_request), s);
  gtk_window_set_child(GTK_WINDOW(window), s->host->host_widget());

  if (const NveRuntimeApi* rt_api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION)) {
    s->desktop_menu_host = std::make_unique<nve::desktop_menu::GtkDesktopMenuHost>(
        s->host->session().direct_event_sink(), app);
    s->desktop_menu_host->attach_window(1u, window, s->host->host_widget());
    s->desktop_menu_reg =
        std::make_unique<nve::hybrid::DesktopMenuHostRegistration>(*s->desktop_menu_host);
    (void)s->desktop_menu_reg->register_with(rt_api->register_host_ops, rt_api->unregister_host_ops);
  }

  bool loaded = false;  // the requested source runs (not the built-in fallback)
  if (!s->pair_uri.empty()) {
    std::string error;
    loaded = s->host->connect_paired(s->pair_uri, s->pair_token, &error);
    if (loaded) {
      const std::string title = "NVE GTK4 Host Shell (paired: " + s->pair_uri + ")";
      gtk_window_set_title(GTK_WINDOW(window), title.c_str());
    } else {
      std::cerr << "[nve-gtk-shell] pairing with '" << s->pair_uri << "' failed: " << error << "\n";
    }
  } else if (!s->dylib_path.empty()) {
    nve::host::ModuleError code = nve::host::ModuleError::None;
    std::string error;
    loaded = s->host->load_dylib(s->dylib_path, &code, &error);
    if (!loaded) {
      std::cerr << "[nve-gtk-shell] loading '" << s->dylib_path << "' failed (" << static_cast<int>(code)
                << "): " << error << "\n";
    }
  } else {
    loaded = attach_builtin(*s->host);
  }
  if (!loaded) (void)attach_builtin(*s->host);

  switch (nve::host::state_action_after_load(*s, loaded)) {
    case nve::host::StateAction::Clear:
      if (!s->host->clear_state(s->state_path)) {
        std::cerr << "[nve-gtk-shell] clearing " << s->state_path << " failed: " << s->host->last_error() << "\n";
      }
      break;
    case nve::host::StateAction::Restore:
      if (s->host->restore_state(s->state_path, s->schema_version)) {
        std::cerr << "[nve-gtk-shell] restored app state from " << s->state_path << "\n";
      }
      break;
    case nve::host::StateAction::None: break;
  }
  gtk_window_present(GTK_WINDOW(window));
}

void on_open(GtkApplication* app, GFile** files, gint n_files, const gchar* /*hint*/, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  if (s->host == nullptr) on_activate(app, data);
  s->direct_modules.linking().handle_gapplication_open(files, n_files);
}

void print_usage(const char* argv0) {
  std::cout << "Usage: " << argv0 << " " << nve::host::kLaunchUsage << "\n" << nve::host::kLaunchEnvUsage << "\n";
}

}  // namespace

int main(int argc, char* argv[]) {
  LaunchState s;
  std::string error;
  switch (nve::host::parse_launch_args(argc, argv, s, &error)) {
    case nve::host::LaunchParse::Help: print_usage(argv[0]); return 0;
    case nve::host::LaunchParse::Error:
      std::cerr << "[nve-gtk-shell] " << error << "\n";
      print_usage(argv[0]);
      return 2;
    case nve::host::LaunchParse::Run: break;
  }
  if (!s.initial_url.empty()) {
    s.direct_modules.linking().set_initial_url(s.initial_url);
  }
  nve::host::resolve_launch_state(s, "nve-gtk-shell-builtin");

  GApplicationFlags app_flags = G_APPLICATION_HANDLES_OPEN;
#if !defined(__APPLE__)
  // Use single-instance D-Bus forwarding when a session bus is available so warm deep links
  // route into the running instance's `GApplication::open`; fall back to non-unique headless.
  bool has_dbus = false;
  if (const char* addr = g_getenv("DBUS_SESSION_BUS_ADDRESS"); addr != nullptr && addr[0] != '\0') {
    has_dbus = true;
  } else if (const char* rt = g_getenv("XDG_RUNTIME_DIR"); rt != nullptr && rt[0] != '\0') {
    const std::string bus = std::string(rt) + "/bus";
    has_dbus = (g_file_test(bus.c_str(), G_FILE_TEST_EXISTS) != FALSE);
  }
  if (!has_dbus) {
    app_flags = static_cast<GApplicationFlags>(app_flags | G_APPLICATION_NON_UNIQUE);
  }
#endif
  GtkApplication* app = gtk_application_new("dev.nve.GtkShell", app_flags);
  s.app = app;
  g_signal_connect(app, "activate", nve::gtk::gtk_detail::to_gcallback(&on_activate), &s);
  g_signal_connect(app, "open", nve::gtk::gtk_detail::to_gcallback(&on_open), &s);
#if defined(__unix__) || defined(__APPLE__)
  const guint sigint_id = g_unix_signal_add(SIGINT, &on_termination_signal, &s);
  const guint sigterm_id = g_unix_signal_add(SIGTERM, &on_termination_signal, &s);
#endif
  // Forward only argv[0] + optional deep-link URL to GApplication so NVE flags are never rejected
  // while both cold and warm D-Bus `GApplication::open` launches deliver `url_received`.
  std::vector<char*> gapp_argv;
  gapp_argv.push_back(argc > 0 && argv[0] != nullptr ? argv[0] : const_cast<char*>("nve_gtk_shell"));
  std::string url_arg = s.initial_url;
  if (!url_arg.empty()) gapp_argv.push_back(url_arg.data());
  const int status =
      g_application_run(G_APPLICATION(app), static_cast<int>(gapp_argv.size()), gapp_argv.data());
#if defined(__unix__) || defined(__APPLE__)
  for (const guint id : {sigint_id, sigterm_id}) {  // a fired handler already removed itself
    if (g_main_context_find_source_by_id(nullptr, id) != nullptr) g_source_remove(id);
  }
#endif
  persist_state(&s, "shutdown");
  if (s.desktop_menu_reg != nullptr) {
    s.desktop_menu_reg->unregister();
    s.desktop_menu_reg.reset();
  }
  s.desktop_menu_host.reset();
  s.host.reset();
  s.direct_modules.set_parent_window(nullptr);
  s.direct_modules.unregister_all();
  g_object_unref(app);
  return status;
}
