// nv-gtk-shell: runs an NV app (built-in counter demo, a shared `AppModule` cdylib, or a
// paired `nv dev` server) in native GTK4 windows/flyouts via `AppScene` + `g_application_hold`.
#include "DirectModules.hpp"
#include <nv/gtk/offscreen_capture.hpp>
#include <nv/gtk/window_manager.hpp>
#include "nv_host_modules.generated.h"

#include <nv/host/demo_counter_app.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/host/shell_session.hpp>
#include <nv/os_modules/app_scene_wm_wiring.hpp>
#include <nv/system_env/theme_helpers_c.h>
#if defined(NV_ENABLE_COMPANION)
#include <nv/companion/gtk/bridge.hpp>
#endif
#ifdef NV_HAS_UPDATER
#include <nv/updater/host.hpp>
#endif

#if defined(__unix__) || defined(__APPLE__)
#include <glib-unix.h>
#include <csignal>
#endif

#include <atomic>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using nv::gtk::NvGtkDirectModules;
using nv::gtk::NvGtkHost;
using nv::gtk::NvGtkWindowManager;

struct LaunchState : nv::host::LaunchOptions {
  GtkApplication* app = nullptr;
  NvGtkDirectModules direct_modules;
  bool direct_modules_registered = false;
  std::optional<nv::host::AppModule> shared_module;
  NvGtkWindowManager wm;
  std::shared_ptr<std::atomic<bool>> hot_reload_alive = std::make_shared<std::atomic<bool>>(true);
  std::unique_ptr<nv::host::HotReloadClient> hot_reload;
#if defined(NV_ENABLE_COMPANION)
  nv::companion::gtk::Bridge companion;
#endif
  bool activated = false;
};

void apply_gtk_theme_override(const LaunchState& s) {
  int prefer_dark = !s.theme.empty() ? (s.theme == "dark" ? 1 : 0) : -1;
  if (prefer_dark < 0) {
    if (const uint8_t env_scheme = nv_sysenv_c_env_color_scheme_override(); env_scheme != 0u) prefer_dark = env_scheme == 2u ? 1 : 0;
  }
  if (prefer_dark >= 0) {
    if (GtkSettings* settings = gtk_settings_get_default(); settings != nullptr)
      g_object_set(settings, "gtk-application-prefer-dark-theme", prefer_dark != 0 ? TRUE : FALSE, nullptr);
  }
}

int run_screenshot(LaunchState& s) {
  uint32_t px_w = 0u, px_h = 0u;
  if (!nv::host::resolve_screenshot_px(s.width, s.height, s.scale, px_w, px_h)) {
    std::cerr << "[nv-gtk-shell] screenshot size must be 1..16384 px\n";
    return 2;
  }
  if (!gtk_init_check()) {
    std::cerr << "[nv-gtk-shell] failed to initialize GTK display\n";
    return 1;
  }
  apply_gtk_theme_override(s);
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
#if !defined(NV_ENABLE_COMPANION)
  if (!s.launch_url.empty()) s.direct_modules.linking().deliver_incoming_url(s.launch_url);
#endif
  (void)s.direct_modules.register_all(api, &nv_runtime_register_wire_bridge);
  s.shared_module = nv::host::load_launch_module(api, s, "nv-gtk-shell");
  int rc = 0;
  {
    NvGtkHost host({1u, static_cast<float>(s.width), static_cast<float>(s.height), s.scale});
    nv::host_modules::register_component_plugins(host, s.direct_modules.optional_modules());
    if (!nv::host::attach_launch_app(host, s, s.shared_module, "nv-gtk-shell")) {
      rc = 1;
    } else {
      nv::host::pump_until_paired_ready(host, !s.pair_uri.empty());
      nv::host::apply_launch_state(host, s, true, "nv-gtk-shell");
      (void)nv::host::apply_launch_props(host, s, "nv-gtk-shell");
      std::string err;
      if (!nv::gtk::capture_host_to_png(host, s.width, s.height, s.scale, s.screenshot_path, &err)) {
        std::cerr << "[nv-gtk-shell] screenshot '" << s.screenshot_path << "' failed: " << err << "\n";
        rc = 1;
      } else {
        std::cout << "Rendered " << px_w << "x" << px_h << " to " << s.screenshot_path << "\n";
      }
    }
  }
  s.shared_module.reset();
  s.direct_modules.unregister_all();
  return rc;
}

void persist_state(LaunchState* s, const char* trigger) {
  NvGtkHost* host = s->wm.host_for_surface(1u);
  if (s->no_state || host == nullptr || host->is_paired()) return;
  if (host->save_state(s->state_path, s->schema_version))
    std::cerr << "[nv-gtk-shell] saved app state to " << s->state_path << " (" << trigger << ")\n";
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
  if (s != nullptr && GTK_IS_WIDGET(object))
    s->direct_modules.system_env().set_scale_factor(static_cast<double>(gtk_widget_get_scale_factor(GTK_WIDGET(object))));
}

void on_activate(GtkApplication* app, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
  if (s->activated) return;
  s->activated = true;
  apply_gtk_theme_override(*s);
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  if (!s->direct_modules_registered) s->direct_modules_registered = s->direct_modules.register_all(api, &nv_runtime_register_wire_bridge);
  s->direct_modules.set_application(app);
  s->wm.set_application(app);
  s->wm.set_host_initializer([s](NvGtkHost& h) { nv::host_modules::register_component_plugins(h, s->direct_modules.optional_modules()); });
  s->shared_module = nv::host::load_launch_module(api, *s, "nv-gtk-shell");
  auto& app_scene = s->direct_modules.app_scene();
  s->wm.set_flyout_hooks({
      [](GtkWindow* w, NvWmRect r, uint8_t e) { return nv::app_scene::GtkAppSceneHost::configure_flyout_window(w, {r.x, r.y, r.width, r.height}, static_cast<nv::hybrid::FlyoutEdge>(e)); },
      [](GtkWindow* w, NvWmRect r, uint8_t e) { return nv::app_scene::GtkAppSceneHost::update_flyout_position(w, {r.x, r.y, r.width, r.height}, static_cast<nv::hybrid::FlyoutEdge>(e)); },
  });
  nv::os_modules::wire_snake_wm_to_app_scene(
      app_scene, s->direct_modules.desktop_menu(), s->wm,
      [s, app]() {
        persist_state(s, "quit");
        s->wm.close_all();
        g_application_quit(G_APPLICATION(app));
      },
      [s, app](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec, const nv::hybrid::ScreenRect& bounds) {
        const auto p = nv::app_scene::to_shell_params(sid, spec, bounds, "NV GTK4 Host Shell");
        auto gs = nv::app_scene::convert_shell_params<nv::gtk::GtkWindowSpec>(p, [](const std::string& t) { return t; });
        gs.preferred_edge = p.preferred_edge;
        if (NvGtkHost* host = s->wm.open_window(gs, app, false, false); host != nullptr) {
          GtkWindow* win = s->wm.window_for_surface(sid);
          s->direct_modules.desktop_menu().attach_window(sid, GTK_WIDGET(win), host->host_widget(), s->wm.root_box_for_surface(sid));
          (void)nv::host::attach_launch_app(*host, *s, s->shared_module, "nv-gtk-shell", spec.surfaceKey, spec.initialProps);
          if (gs.intrinsic_sizing) (void)s->wm.measure_and_resize_flyout(sid, NvWmRect{});
          gtk_window_present(win);
        }
      },
      [s](uint32_t sid) { s->direct_modules.desktop_menu().detach_window(sid); });

  app_scene.setAppPresence(NvSurfaceToken{0u, 0u}, static_cast<nv::hybrid::AppPresence>(s->presence));

  NvGtkHost* root_host = nullptr;
  if (s->presence == 2u || s->presence == 3u) {
    root_host = s->wm.open_headless_controller(1u);
  } else {
    root_host = s->wm.open_window(
        {.surface_id = 1u, .title = "NV GTK4 Host Shell", .width = s->width, .height = s->height},
        app, false);
    GtkWindow* window = s->wm.window_for_surface(1u);
    s->direct_modules.set_parent_window(window);
    s->direct_modules.system_env().set_scale_factor(static_cast<double>(gtk_widget_get_scale_factor(GTK_WIDGET(window))));
    g_signal_connect(window, "notify::scale-factor", nv::host::to_gcallback(&on_window_scale_notify), s);
    s->direct_modules.desktop_menu().attach_window(1u, GTK_WIDGET(window), root_host->host_widget(), s->wm.root_box_for_surface(1u));
  }
  app_scene.register_root_surface(s->presence, s->width, s->height, "NV GTK4 Host Shell", false);

  s->wm.set_should_close_callback([s](uint32_t sid) {
    if (sid == 1u) persist_state(s, "window-close");
    return true;
  });

#if defined(NV_ENABLE_COMPANION)
  if (root_host != nullptr) (void)s->companion.attach_to_shell(app, s->wm, *root_host, *s);
#else
  if (root_host != nullptr) {
    const bool loaded = nv::host::attach_launch_app(*root_host, *s, s->shared_module, "nv-gtk-shell", s->presence == 1u ? "main" : "controller");
    if (!loaded) (void)root_host->attach_interface(&nv::host::demo::CounterApp::get_interface);
    if (root_host->is_paired()) (void)s->wm.set_title(1u, "NV GTK4 Host Shell (paired: " + s->pair_uri + ")");
    nv::host::apply_launch_state(*root_host, *s, loaded, "nv-gtk-shell");
    if (loaded) (void)nv::host::apply_launch_props(*root_host, *s, "nv-gtk-shell");
  }
#endif
  if (GtkWindow* window = s->wm.window_for_surface(1u); window != nullptr) gtk_window_present(window);
  if (!s->no_ws && !s->ws_url.empty()) {
    struct IdleCtx { LaunchState* state; std::shared_ptr<std::atomic<bool>> alive; };
    auto alive = s->hot_reload_alive;
    auto cbs = nv::host::make_shell_hot_reload_callbacks(
        s->shared_module,
        [s, alive]() {
          GSource* src = g_idle_source_new();
          g_source_set_callback(src, [](gpointer p) -> gboolean {
            auto* c = static_cast<IdleCtx*>(p);
            if (c->alive->load(std::memory_order_acquire) && c->state->hot_reload != nullptr) (void)c->state->hot_reload->drain_on_main_thread();
            return G_SOURCE_REMOVE;
          }, new IdleCtx{s, alive}, [](gpointer p) { delete static_cast<IdleCtx*>(p); });
          g_source_attach(src, nullptr);
          g_source_unref(src);
        },
        [s]() { return s->wm.active_surface_ids(); }, [s](uint32_t sid) { return s->wm.host_for_surface(sid); }, [](uint32_t) {});
    s->hot_reload = std::make_unique<nv::host::HotReloadClient>(s->ws_url, "gtk", std::move(cbs));
  }
}

void on_open(GtkApplication* app, GFile** files, gint n_files, const gchar*, gpointer data) {
  auto* s = static_cast<LaunchState*>(data);
#if defined(NV_ENABLE_COMPANION)
  s->companion.handle_gapplication_open(files, n_files);
#else
  s->direct_modules.handle_gapplication_open(files, n_files);
#endif
  if (!s->activated) on_activate(app, data);
}

void print_usage(const char* argv0) {
  std::cout << "Usage: " << argv0 << " " << nv::host::kLaunchUsage << "\n" << nv::host::kLaunchEnvUsage << "\n";
}

}  // namespace

int main(int argc, char* argv[]) {
  LaunchState s;
  std::string error;
  switch (nv::host::parse_launch_args(argc, argv, s, &error)) {
    case nv::host::LaunchParse::Help: print_usage(argv[0]); return 0;
    case nv::host::LaunchParse::Error: std::cerr << "[nv-gtk-shell] " << error << "\n"; print_usage(argv[0]); return 2;
    case nv::host::LaunchParse::Run: break;
  }
  nv::host::apply_launch_theme_env(s);
  nv::host::resolve_launch_state(s, "nv-gtk-shell-builtin");
#ifdef NV_HAS_UPDATER
  nv::updater::boot_and_log(s.dylib_path, "nv-gtk-shell");
  nv::host::set_launch_interface_override(&nv::updater::load_ota_app_interface);
#endif
  if (!s.screenshot_path.empty()) return run_screenshot(s);

  GApplicationFlags app_flags = G_APPLICATION_HANDLES_OPEN;
#if !defined(__APPLE__)
  const char* dbus_addr = g_getenv("DBUS_SESSION_BUS_ADDRESS");
  const char* rt_dir = g_getenv("XDG_RUNTIME_DIR");
  const bool has_dbus = (dbus_addr != nullptr && dbus_addr[0] != '\0') ||
      (rt_dir != nullptr && rt_dir[0] != '\0' && g_file_test((std::string(rt_dir) + "/bus").c_str(), G_FILE_TEST_EXISTS) != FALSE);
  if (!has_dbus) app_flags = static_cast<GApplicationFlags>(app_flags | G_APPLICATION_NON_UNIQUE);
#endif
#if defined(NV_ENABLE_COMPANION)
  GtkApplication* app = gtk_application_new(nv::companion::gtk::kAppId, app_flags);
#else
  GtkApplication* app = gtk_application_new("io.github.nativeview.GtkShell", app_flags);
#endif
  s.app = app;
  g_signal_connect(app, "activate", nv::host::to_gcallback(&on_activate), &s);
  g_signal_connect(app, "open", nv::host::to_gcallback(&on_open), &s);
#if defined(__unix__) || defined(__APPLE__)
  const guint sigint_id = g_unix_signal_add(SIGINT, &on_termination_signal, &s);
  const guint sigterm_id = g_unix_signal_add(SIGTERM, &on_termination_signal, &s);
#endif
  std::vector<char*> gapp_argv;
  gapp_argv.push_back(argc > 0 && argv[0] != nullptr ? argv[0] : const_cast<char*>("nv_gtk_shell"));
  std::string url_arg = s.launch_url;
#if defined(NV_ENABLE_COMPANION)
  if (url_arg.empty()) url_arg = s.pair_uri;
#endif
  if (!url_arg.empty()) gapp_argv.push_back(url_arg.data());
  const int status = g_application_run(G_APPLICATION(app), static_cast<int>(gapp_argv.size()), gapp_argv.data());
#if defined(__unix__) || defined(__APPLE__)
  for (const guint id : {sigint_id, sigterm_id})
    if (g_main_context_find_source_by_id(nullptr, id) != nullptr) g_source_remove(id);
#endif
#if defined(NV_ENABLE_COMPANION)
  s.companion.shutdown();
#endif
  persist_state(&s, "shutdown");
  s.hot_reload_alive->store(false, std::memory_order_release);
  s.hot_reload.reset();
  s.direct_modules.app_scene().set_callbacks({});
  s.wm.set_flyout_placement_hooks({});
  s.wm.set_flyout_hooks({});
  s.wm.close_all();
  s.direct_modules.app_scene().bind_window_manager(nullptr, nullptr);
  s.wm.set_application(nullptr);
  s.shared_module.reset();
  s.direct_modules.set_parent_window(nullptr); s.direct_modules.set_application(nullptr);
  s.direct_modules.desktop_menu().shutdown(); s.direct_modules.unregister_all();
  g_object_unref(app); return status;
}
