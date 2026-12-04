// nve-gtk-shell: runs an NVE app (built-in counter demo, a shared `AppModule` cdylib, or a
// paired `nve dev` server) in native GTK4 windows/flyouts via `AppScene` + `g_application_hold`.
#include "NveGtkDirectModules.hpp"
#include "NveGtkWindowManager.hpp"
#include "nve_host_modules.generated.h"

#include <nve/host/demo_counter_app.hpp>
#include <nve/host/launch_options.hpp>
#include <nve/host/shell_session.hpp>
#include <nve/os_modules/app_scene_wm_wiring.hpp>

#if defined(__unix__) || defined(__APPLE__)
#include <glib-unix.h>
#include <csignal>
#endif

#include <iostream>
#include <optional>
#include <string>
#include <vector>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

using nve::gtk::NveGtkDirectModules;
using nve::gtk::NveGtkHost;
using nve::gtk::NveGtkWindowManager;

struct LaunchState : nve::host::LaunchOptions {
  GtkApplication* app = nullptr;
  NveGtkDirectModules direct_modules;
  bool direct_modules_registered = false;
  std::optional<nve::host::AppModule> shared_module;
  NveGtkWindowManager wm;
  bool activated = false;
};

void persist_state(LaunchState* s, const char* trigger) {
  NveGtkHost* host = s->wm.host_for_surface(1u);
  if (s->no_state || host == nullptr || host->is_paired()) return;
  if (host->save_state(s->state_path, s->schema_version)) {
    std::cerr << "[nve-gtk-shell] saved app state to " << s->state_path
              << " (" << trigger << ")\n";
  }
}

#if defined(__unix__) || defined(__APPLE__)
gboolean on_termination_signal(gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  persist_state(s, "signal");
  s->wm.close_all();
  g_application_quit(G_APPLICATION(s->app));
  return G_SOURCE_REMOVE;
}
#endif

void on_window_scale_notify(GObject* object, GParamSpec*, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  if (s != nullptr && GTK_IS_WIDGET(object)) {
    s->direct_modules.system_env().set_scale_factor(
        static_cast<double>(gtk_widget_get_scale_factor(GTK_WIDGET(object))));
  }
}

void on_activate(GtkApplication* app, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  if (s->activated) return;
  s->activated = true;
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  if (!s->direct_modules_registered) {
    s->direct_modules_registered =
        s->direct_modules.register_all(api, &nve_runtime_register_wire_bridge);
  }
  s->direct_modules.set_application(app);
  s->wm.set_application(app);
  s->wm.set_host_initializer([](NveGtkHost& h) { nve::host_modules::register_component_plugins(h); });
  s->shared_module = nve::host::load_launch_module(api, *s, "nve-gtk-shell");
  auto& app_scene = s->direct_modules.app_scene();
  s->wm.set_flyout_hooks(nve::gtk::GtkFlyoutHooks{
      .configure_flyout = [](GtkWindow* w, NveWmRect r, uint8_t e) {
        return nve::app_scene::GtkAppSceneHost::configure_flyout_window(w, {r.x, r.y, r.width, r.height}, static_cast<nve::hybrid::FlyoutEdge>(e));
      },
      .update_flyout_position = [](GtkWindow* w, NveWmRect r, uint8_t e) {
        return nve::app_scene::GtkAppSceneHost::update_flyout_position(w, {r.x, r.y, r.width, r.height}, static_cast<nve::hybrid::FlyoutEdge>(e));
      },
  });
  nve::os_modules::wire_snake_wm_to_app_scene(
      app_scene, s->direct_modules.desktop_menu(), s->wm,
      [s, app]() {
        persist_state(s, "quit");
        s->wm.close_all();
        g_application_quit(G_APPLICATION(app));
      },
      [s, app](uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec,
               const nve::hybrid::ScreenRect& bounds) {
        const auto p = nve::app_scene::to_shell_params(sid, spec, bounds, "NVE GTK4 Host Shell");
        auto gs = nve::app_scene::convert_shell_params<nve::gtk::GtkWindowSpec>(
            p, [](const std::string& t) { return t; });
        gs.preferred_edge = p.preferred_edge;
        if (NveGtkHost* host = s->wm.open_window(gs, app, false, false); host != nullptr) {
          GtkWindow* win = s->wm.window_for_surface(sid);
          s->direct_modules.desktop_menu().attach_window(
              sid, GTK_WIDGET(win), host->host_widget(), s->wm.root_box_for_surface(sid));
          (void)nve::host::attach_launch_app(
              *host, *s, s->shared_module, "nve-gtk-shell", spec.surfaceKey, spec.initialProps);
          if (gs.intrinsic_sizing) (void)s->wm.measure_and_resize_flyout(sid, NveWmRect{});
          gtk_window_present(win);
        }
      },
      [s](uint32_t sid) { s->direct_modules.desktop_menu().detach_window(sid); });

  app_scene.setAppPresence(
      NveSurfaceToken{0u, 0u}, static_cast<nve::hybrid::AppPresence>(s->presence));

  NveGtkHost* root_host = nullptr;
  if (s->presence == 2u || s->presence == 3u) {
    root_host = s->wm.open_headless_controller(1u);
  } else {
    root_host = s->wm.open_window(
        {.surface_id = 1u, .title = "NVE GTK4 Host Shell", .width = s->width, .height = s->height},
        app, false);
    GtkWindow* window = s->wm.window_for_surface(1u);
    s->direct_modules.set_parent_window(window);
    s->direct_modules.system_env().set_scale_factor(
        static_cast<double>(gtk_widget_get_scale_factor(GTK_WIDGET(window))));
    g_signal_connect(
        window, "notify::scale-factor", nve::host::to_gcallback(&on_window_scale_notify), s);
    s->direct_modules.desktop_menu().attach_window(
        1u, GTK_WIDGET(window), root_host->host_widget(), s->wm.root_box_for_surface(1u));
  }
  app_scene.register_root_surface(s->presence, s->width, s->height, "NVE GTK4 Host Shell", false);

  s->wm.set_should_close_callback([s](uint32_t sid) {
    if (sid == 1u) persist_state(s, "window-close");
    return true;
  });

  if (root_host != nullptr) {
    const bool loaded = nve::host::attach_launch_app(
        *root_host, *s, s->shared_module, "nve-gtk-shell",
        s->presence == 1u ? "main" : "controller");
    if (!loaded) (void)root_host->attach_interface(&nve::host::demo::CounterApp::get_interface);
    if (root_host->is_paired()) {
      (void)s->wm.set_title(1u, "NVE GTK4 Host Shell (paired: " + s->pair_uri + ")");
    }
    nve::host::apply_launch_state(*root_host, *s, loaded, "nve-gtk-shell");
  }
  if (GtkWindow* window = s->wm.window_for_surface(1u); window != nullptr) {
    gtk_window_present(window);
  }
}

void on_open(GtkApplication* app, GFile** files, gint n_files, const gchar*, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  s->direct_modules.handle_gapplication_open(files, n_files);
  if (!s->activated) on_activate(app, data);
}

void print_usage(const char* argv0) {
  std::cout << "Usage: " << argv0 << " " << nve::host::kLaunchUsage << "\n"
            << nve::host::kLaunchEnvUsage << "\n";
}

}  // namespace

int main(int argc, char* argv[]) {
  LaunchState s;
  std::string error;
  switch (nve::host::parse_launch_args(argc, argv, s, &error)) {
    case nve::host::LaunchParse::Help:
      print_usage(argv[0]);
      return 0;
    case nve::host::LaunchParse::Error:
      std::cerr << "[nve-gtk-shell] " << error << "\n";
      print_usage(argv[0]);
      return 2;
    case nve::host::LaunchParse::Run:
      break;
  }
  nve::host::resolve_launch_state(s, "nve-gtk-shell-builtin");

  GApplicationFlags app_flags = G_APPLICATION_HANDLES_OPEN;
#if !defined(__APPLE__)
  bool has_dbus = false;
  if (const char* addr = g_getenv("DBUS_SESSION_BUS_ADDRESS"); addr != nullptr && addr[0] != '\0') {
    has_dbus = true;
  } else if (const char* rt = g_getenv("XDG_RUNTIME_DIR"); rt != nullptr && rt[0] != '\0') {
    const std::string bus = std::string(rt) + "/bus";
    has_dbus = (g_file_test(bus.c_str(), G_FILE_TEST_EXISTS) != FALSE);
  }
  if (!has_dbus) app_flags = static_cast<GApplicationFlags>(app_flags | G_APPLICATION_NON_UNIQUE);
#endif
  GtkApplication* app = gtk_application_new("dev.nve.GtkShell", app_flags);
  s.app = app;
  g_signal_connect(app, "activate", nve::host::to_gcallback(&on_activate), &s);
  g_signal_connect(app, "open", nve::host::to_gcallback(&on_open), &s);
#if defined(__unix__) || defined(__APPLE__)
  const guint sigint_id = g_unix_signal_add(SIGINT, &on_termination_signal, &s);
  const guint sigterm_id = g_unix_signal_add(SIGTERM, &on_termination_signal, &s);
#endif
  std::vector<char*> gapp_argv;
  gapp_argv.push_back(argc > 0 && argv[0] != nullptr ? argv[0] : const_cast<char*>("nve_gtk_shell"));
  std::string url_arg = s.launch_url;
  if (!url_arg.empty()) gapp_argv.push_back(url_arg.data());
  const int status =
      g_application_run(G_APPLICATION(app), static_cast<int>(gapp_argv.size()), gapp_argv.data());
#if defined(__unix__) || defined(__APPLE__)
  for (const guint id : {sigint_id, sigterm_id}) {
    if (g_main_context_find_source_by_id(nullptr, id) != nullptr) g_source_remove(id);
  }
#endif
  persist_state(&s, "shutdown");
  s.direct_modules.app_scene().set_callbacks({});
  s.wm.set_flyout_placement_hooks({});
  s.wm.set_flyout_hooks({});
  s.wm.close_all();
  s.direct_modules.app_scene().bind_window_manager(nullptr, nullptr);
  s.wm.set_application(nullptr);
  s.shared_module.reset();
  s.direct_modules.set_parent_window(nullptr);
  s.direct_modules.set_application(nullptr);
  s.direct_modules.desktop_menu().shutdown();
  s.direct_modules.unregister_all();
  g_object_unref(app);
  return status;
}
