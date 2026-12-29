#include <nv/app_scene/gtk/host.hpp>
#include <nv/host/service_registry.hpp>

#include <nv/os_modules/ui_dispatch_gtk.hpp>

#include <dlfcn.h>

#include <algorithm>
#include <cinttypes>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <utility>

#include <nv/app_scene/linux/badge.hpp>

namespace nv::app_scene {

namespace {

using LayerSupportedFn = gboolean (*)();
using LayerInitFn = void (*)(GtkWindow*);
using LayerSetLayerFn = void (*)(GtkWindow*, int);
using LayerSetMonitorFn = void (*)(GtkWindow*, GdkMonitor*);
using LayerSetAnchorFn = void (*)(GtkWindow*, int, gboolean);
using LayerSetMarginFn = void (*)(GtkWindow*, int, int);
using LayerSetKeyboardFn = void (*)(GtkWindow*, int);

struct LayerShellApi {
  bool probed = false;
  bool available = false;
  LayerSupportedFn is_supported = nullptr;
  LayerInitFn init_for_window = nullptr;
  LayerSetLayerFn set_layer = nullptr;
  LayerSetMonitorFn set_monitor = nullptr;
  LayerSetAnchorFn set_anchor = nullptr;
  LayerSetMarginFn set_margin = nullptr;
  LayerSetKeyboardFn set_keyboard_mode = nullptr;
};

// Must be called on the GTK main thread (probes `gtk_layer_is_supported()`).
const LayerShellApi& layer_shell_api_on_main() noexcept {
  static LayerShellApi api = []() {
    LayerShellApi out{};
    out.probed = true;
    if (nv_as_linux_is_wayland() == 0u) return out;
    void* lib = dlopen("libgtk4-layer-shell.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (lib == nullptr) return out;
    out.is_supported = reinterpret_cast<LayerSupportedFn>(dlsym(lib, "gtk_layer_is_supported"));
    out.init_for_window = reinterpret_cast<LayerInitFn>(dlsym(lib, "gtk_layer_init_for_window"));
    out.set_layer = reinterpret_cast<LayerSetLayerFn>(dlsym(lib, "gtk_layer_set_layer"));
    out.set_monitor = reinterpret_cast<LayerSetMonitorFn>(dlsym(lib, "gtk_layer_set_monitor"));
    out.set_anchor = reinterpret_cast<LayerSetAnchorFn>(dlsym(lib, "gtk_layer_set_anchor"));
    out.set_margin = reinterpret_cast<LayerSetMarginFn>(dlsym(lib, "gtk_layer_set_margin"));
    out.set_keyboard_mode =
        reinterpret_cast<LayerSetKeyboardFn>(dlsym(lib, "gtk_layer_set_keyboard_mode"));
    out.available = out.is_supported != nullptr && out.init_for_window != nullptr &&
                    out.set_layer != nullptr && out.set_anchor != nullptr &&
                    out.set_margin != nullptr && out.is_supported() != FALSE;
    if (!out.available) {
      dlclose(lib);
      out.is_supported = nullptr; out.init_for_window = nullptr; out.set_layer = nullptr;
      out.set_monitor = nullptr; out.set_anchor = nullptr; out.set_margin = nullptr; out.set_keyboard_mode = nullptr;
    }
    return out;
  }();
  return api;
}

GdkMonitor* find_target_monitor(const nv::hybrid::ScreenRect& rect, GdkRectangle& out_geom) noexcept {
  out_geom = GdkRectangle{0, 0, 1920, 1080};
  GdkDisplay* display = gdk_display_get_default();
  GListModel* monitors = display != nullptr ? gdk_display_get_monitors(display) : nullptr;
  if (monitors == nullptr) return nullptr;
  const guint count = g_list_model_get_n_items(monitors);
  const float cx = rect.x + rect.width * 0.5f, cy = rect.y + rect.height * 0.5f;
  GdkMonitor* best = nullptr;
  for (guint i = 0u; i < count; ++i) {
    auto* mon = static_cast<GdkMonitor*>(g_list_model_get_item(monitors, i));
    if (mon == nullptr) continue;
    GdkRectangle geom{};
    gdk_monitor_get_geometry(mon, &geom);
    if (cx >= static_cast<float>(geom.x) && cx <= static_cast<float>(geom.x + geom.width) &&
        cy >= static_cast<float>(geom.y) && cy <= static_cast<float>(geom.y + geom.height)) {
      if (best != nullptr) g_object_unref(best);
      best = mon; out_geom = geom; break;
    }
    if (best == nullptr) { best = mon; out_geom = geom; } else { g_object_unref(mon); }
  }
  return best;
}

bool apply_layer_shell_position(GtkWindow* window, const LayerShellApi& ls,
                                const nv::hybrid::ScreenRect& rect, nv::hybrid::FlyoutEdge edge) noexcept {
  GdkRectangle geom{};
  GdkMonitor* mon = find_target_monitor(rect, geom);
  if (ls.set_monitor != nullptr && mon != nullptr) ls.set_monitor(window, mon);
  const LayerShellMargins m =
      GtkAppSceneHost::compute_layer_shell_margins(rect, geom.x, geom.y, geom.width, geom.height, edge);
  ls.set_anchor(window, (m.vertical_edge == 3) ? 2 : 3, FALSE);
  ls.set_anchor(window, m.vertical_edge, TRUE);
  ls.set_anchor(window, 0, TRUE);
  ls.set_margin(window, 0, m.left);
  ls.set_margin(window, m.vertical_edge, m.vertical_margin);
  if (mon != nullptr) g_object_unref(mon);
  return true;
}

struct MorphCssState {
  GdkDisplay* display;
  GtkCssProvider* provider;
};

void destroy_morph_css_state(gpointer raw) noexcept {
  auto* st = static_cast<MorphCssState*>(raw);
  if (st == nullptr) return;
  if (st->display != nullptr && st->provider != nullptr) {
    gtk_style_context_remove_provider_for_display(st->display, GTK_STYLE_PROVIDER(st->provider));
  }
  if (st->provider != nullptr) g_object_unref(st->provider);
  if (st->display != nullptr) g_object_unref(st->display);
  delete st;
}

}  // namespace

LayerShellMargins GtkAppSceneHost::compute_layer_shell_margins(
    const nv::hybrid::ScreenRect& rect,
    int mon_x,
    int mon_y,
    int mon_w,
    int mon_h,
    nv::hybrid::FlyoutEdge edge) noexcept {
  const float rel_x = rect.x - static_cast<float>(mon_x);
  const float rel_y = rect.y - static_cast<float>(mon_y);
  const int eff_h = std::max(1, mon_h);
  (void)mon_w;
  LayerShellMargins out{};
  out.left = std::max(0, static_cast<int>(std::lround(rel_x)));
  if (edge == nv::hybrid::FlyoutEdge::Top) {
    out.vertical_edge = 3;  // GTK_LAYER_SHELL_EDGE_BOTTOM
    const float bottom_gap = static_cast<float>(eff_h) - (rel_y + rect.height);
    out.vertical_margin = std::max(0, static_cast<int>(std::lround(bottom_gap)));
  } else {
    out.vertical_edge = 2;  // GTK_LAYER_SHELL_EDGE_TOP
    out.vertical_margin = std::max(0, static_cast<int>(std::lround(rel_y)));
  }
  return out;
}

GtkAppSceneHost::GtkAppSceneHost(NvDirectEventSink event_sink, GtkApplication* app,
                                 std::shared_ptr<nv::os_modules::UiDispatchGate> dispatch_gate)
    : AppSceneHostBase(event_sink),
      gate_(dispatch_gate ? std::move(dispatch_gate)
                          : std::make_shared<nv::os_modules::UiDispatchGate>()),
      app_(app) {}

GtkAppSceneHost::~GtkAppSceneHost() {
  shutdown();
  want_hold_ = false;
  update_app_hold_on_main(false);
}

void GtkAppSceneHost::set_application(GtkApplication* app) noexcept {
  if (app_ == app) return;
  update_app_hold_on_main(false);
  app_ = app;
  if (want_hold_) update_app_hold_on_main(true);
}

void GtkAppSceneHost::set_desktop_app_uri(std::string app_uri) {
  desktop_app_uri_ = std::move(app_uri);
}

void GtkAppSceneHost::update_app_hold_on_main(bool want_hold) noexcept {
  if (app_ == nullptr || app_held_ == want_hold) return;
  if (want_hold) g_application_hold(G_APPLICATION(app_)); else g_application_release(G_APPLICATION(app_));
  app_held_ = want_hold;
}

bool GtkAppSceneHost::query_layer_shell_supported() noexcept {
  const int cached = layer_shell_cached_.load(std::memory_order_acquire);
  if (cached >= 0) return cached != 0;
  if (nv_as_linux_is_wayland() == 0u) { layer_shell_cached_.store(0, std::memory_order_release); return false; }
  try {
    const bool avail = nv::os_modules::run_sync_on_gtk_main(gate_, []() { return layer_shell_api_on_main().available; });
    layer_shell_cached_.store(avail ? 1 : 0, std::memory_order_release);
    return avail;
  } catch (...) { return false; }
}

bool GtkAppSceneHost::configure_flyout_window(GtkWindow* window, const nv::hybrid::ScreenRect& rect,
                                              nv::hybrid::FlyoutEdge edge) noexcept {
  if (window == nullptr) return false;
  gtk_window_set_decorated(window, FALSE);
  gtk_window_set_resizable(window, FALSE);
  gtk_window_set_default_size(window, std::max(1, static_cast<int>(std::lround(rect.width))),
                              std::max(1, static_cast<int>(std::lround(rect.height))));
  const LayerShellApi& ls = layer_shell_api_on_main();
  if (!ls.available) return false;
  ls.init_for_window(window);
  ls.set_layer(window, 3);  // GTK_LAYER_SHELL_LAYER_OVERLAY
  if (ls.set_keyboard_mode != nullptr) ls.set_keyboard_mode(window, 2);  // ON_DEMAND
  return apply_layer_shell_position(window, ls, rect, edge);
}

bool GtkAppSceneHost::update_flyout_position(GtkWindow* window, const nv::hybrid::ScreenRect& rect,
                                             nv::hybrid::FlyoutEdge edge) noexcept {
  if (window == nullptr) return false;
  const LayerShellApi& ls = layer_shell_api_on_main();
  return ls.available && apply_layer_shell_position(window, ls, rect, edge);
}

bool GtkAppSceneHost::apply_flyout_morph(GtkWindow* window, const nv::hybrid::ScreenRect& rect,
                                         nv::hybrid::FlyoutEdge edge, float corner_radius,
                                         float vibrancy_alpha) noexcept {
  if (window == nullptr) return false;
  gtk_window_set_default_size(window, std::max(1, static_cast<int>(std::lround(rect.width))),
                              std::max(1, static_cast<int>(std::lround(rect.height))));
  if (std::isfinite(vibrancy_alpha) && vibrancy_alpha >= 0.0f) {
    gtk_widget_set_opacity(GTK_WIDGET(window), std::clamp(static_cast<double>(vibrancy_alpha), 0.0, 1.0));
  }
  if (std::isfinite(corner_radius) && corner_radius >= 0.0f) {
    GdkDisplay* display = gtk_widget_get_display(GTK_WIDGET(window));
    if (display != nullptr) {
      char cls[32], css[96];
      std::snprintf(cls, sizeof(cls), "nv-morph-%" PRIxPTR, reinterpret_cast<uintptr_t>(window));
      gtk_widget_add_css_class(GTK_WIDGET(window), cls);
      auto* st = static_cast<MorphCssState*>(g_object_get_data(G_OBJECT(window), "nv-morph-css"));
      if (st == nullptr || st->display != display) {
        auto* next = new MorphCssState{GDK_DISPLAY(g_object_ref(display)), gtk_css_provider_new()};
        gtk_style_context_add_provider_for_display(display, GTK_STYLE_PROVIDER(next->provider),
                                                   GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
        g_object_set_data_full(G_OBJECT(window), "nv-morph-css", next, destroy_morph_css_state);
        st = next;
      }
      std::snprintf(css, sizeof(css), "window.%s { border-radius: %dpx; }", cls,
                    std::max(0, static_cast<int>(std::lround(corner_radius))));
      gtk_css_provider_load_from_string(st->provider, css);
    }
  }
  return update_flyout_position(window, rect, edge);
}

nv::hybrid::AppSceneCapabilities GtkAppSceneHost::capabilities(NvSurfaceToken) {
  const bool wayland = nv_as_linux_is_wayland() != 0u;
  const bool has_layer_shell = wayland && query_layer_shell_supported();
  return nv::hybrid::AppSceneCapabilities{
      .supportsMultiSurface = true, .supportsAccessoryMode = true, .supportsAnchoredFlyout = true,
      .supportsStatusItemAnchor = true, .supportsGlobalPositioning = !wayland || has_layer_shell,
      .supportsSheet = true, .supportsPip = false, .supportsBackdropMaterial = false,
      .supportsAppBadge = nv_as_linux_supports_app_badge() != 0u, .reserved0 = 0u, .reserved1 = 0u, .reserved2 = 0u,
  };
}

void GtkAppSceneHost::apply_progress(const detail::Progress& p) noexcept { nv_as_linux_set_progress(desktop_app_uri_.c_str(), p.visible, p.failed, p.percent); }

void GtkAppSceneHost::setAppBadge(NvSurfaceToken, const std::optional<std::string>& label) { apply_linux_launcher_badge(desktop_app_uri_, label); }

std::vector<nv::hybrid::DisplayInfo> GtkAppSceneHost::listDisplays(NvSurfaceToken) {
  return nv::os_modules::run_sync_on_gtk_main(gate_, []() -> std::vector<nv::hybrid::DisplayInfo> {
    std::vector<nv::hybrid::DisplayInfo> out;
    GdkDisplay* display = gdk_display_get_default();
    if (display != nullptr) {
      GListModel* monitors = gdk_display_get_monitors(display);
      const guint count = monitors != nullptr ? g_list_model_get_n_items(monitors) : 0u;
      out.reserve(count);
      for (guint i = 0u; i < count; ++i) {
        auto* mon = static_cast<GdkMonitor*>(g_list_model_get_item(monitors, i));
        if (mon == nullptr) continue;
        GdkRectangle geom{};
        gdk_monitor_get_geometry(mon, &geom);
        const int scale_i = gdk_monitor_get_scale_factor(mon);
        const float scale = scale_i > 0 ? static_cast<float>(scale_i) : 1.0f;
        out.push_back(nv::hybrid::DisplayInfo{
            .displayId = static_cast<uint32_t>(i + 1u),
            .boundsX = static_cast<float>(geom.x), .boundsY = static_cast<float>(geom.y),
            .boundsWidth = static_cast<float>(std::max(1, geom.width)), .boundsHeight = static_cast<float>(std::max(1, geom.height)),
            .workX = static_cast<float>(geom.x), .workY = static_cast<float>(geom.y),
            .workWidth = static_cast<float>(std::max(1, geom.width)), .workHeight = static_cast<float>(std::max(1, geom.height)),
            .scaleFactor = scale, .isPrimary = (i == 0u), .reserved0 = 0u, .reserved1 = 0u, .reserved2 = 0u,
        });
        g_object_unref(mon);
      }
    }
    if (out.empty()) out.push_back(detail::default_fallback_display());
    return out;
  });
}

int32_t GtkAppSceneHost::apply_os_presence(nv::hybrid::AppPresence presence) noexcept {
  const bool resident =
      (presence == nv::hybrid::AppPresence::Accessory || presence == nv::hybrid::AppPresence::Adaptive);
  try {
    nv::os_modules::run_sync_on_gtk_main(gate_, [this, resident]() { want_hold_ = resident; update_app_hold_on_main(resident); return 0; });
    return NV_MOD_OK;
  } catch (const nv::host::DirectError& e) { return e.code(); } catch (...) { return NV_MOD_INTERNAL_ERROR; }
}

void GtkAppSceneHost::dispatch_ui_sync(std::function<void()> fn) {
  if (!fn) return;
  (void)nv::os_modules::run_sync_on_gtk_main(gate_, [fn = std::move(fn)]() { fn(); return 0; });
}

namespace {
struct AppSceneGtkDefaultState {
  std::mutex mu;
  std::shared_ptr<nv::host::LocalEventHub> hub;
  std::shared_ptr<GtkAppSceneHost> host;
};
AppSceneGtkDefaultState& default_gtk_state() {
  static auto* s = new AppSceneGtkDefaultState();
  return *s;
}
struct AppSceneGtkAutoRegister {
  AppSceneGtkAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::AppSceneProvider>(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::AppSceneProvider> {
          auto& st = default_gtk_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (!st.host) st.host = std::make_shared<GtkAppSceneHost>(st.hub->direct_event_sink());
          return st.host;
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_gtk_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          return st.hub;
        });
  }
};
const AppSceneGtkAutoRegister g_app_scene_gtk_autoregister{};
}  // namespace

}  // namespace nv::app_scene

extern "C" void nv_app_scene_gtk_autoregister_anchor() noexcept {}
