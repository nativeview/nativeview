#include "NveAppSceneGtk.hpp"

#include <nve/os_modules/ui_dispatch_gtk.hpp>

#include <dlfcn.h>

#include <cmath>
#include <utility>

#include <linux/NveAppSceneLinuxBadge.hpp>

namespace nve::app_scene {

namespace {

using LayerSupportedFn = gboolean (*)();
using LayerInitFn = void (*)(GtkWindow*);
using LayerSetLayerFn = void (*)(GtkWindow*, int);
using LayerSetAnchorFn = void (*)(GtkWindow*, int, gboolean);
using LayerSetMarginFn = void (*)(GtkWindow*, int, int);
using LayerSetKeyboardFn = void (*)(GtkWindow*, int);

struct LayerShellApi {
  bool probed = false;
  bool available = false;
  LayerSupportedFn is_supported = nullptr;
  LayerInitFn init_for_window = nullptr;
  LayerSetLayerFn set_layer = nullptr;
  LayerSetAnchorFn set_anchor = nullptr;
  LayerSetMarginFn set_margin = nullptr;
  LayerSetKeyboardFn set_keyboard_mode = nullptr;
};

const LayerShellApi& layer_shell_api() noexcept {
  static LayerShellApi api = []() {
    LayerShellApi out{};
    out.probed = true;
    if (nve_as_linux_is_wayland() == 0u) return out;
    void* lib = dlopen("libgtk4-layer-shell.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (lib == nullptr) return out;
    out.is_supported = reinterpret_cast<LayerSupportedFn>(dlsym(lib, "gtk_layer_is_supported"));
    out.init_for_window = reinterpret_cast<LayerInitFn>(dlsym(lib, "gtk_layer_init_for_window"));
    out.set_layer = reinterpret_cast<LayerSetLayerFn>(dlsym(lib, "gtk_layer_set_layer"));
    out.set_anchor = reinterpret_cast<LayerSetAnchorFn>(dlsym(lib, "gtk_layer_set_anchor"));
    out.set_margin = reinterpret_cast<LayerSetMarginFn>(dlsym(lib, "gtk_layer_set_margin"));
    out.set_keyboard_mode = reinterpret_cast<LayerSetKeyboardFn>(dlsym(lib, "gtk_layer_set_keyboard_mode"));
    out.available = out.is_supported != nullptr && out.init_for_window != nullptr &&
                    out.set_layer != nullptr && out.set_anchor != nullptr &&
                    out.set_margin != nullptr && out.is_supported() != FALSE;
    return out;
  }();
  return api;
}

}  // namespace

GtkAppSceneHost::GtkAppSceneHost(NveDirectEventSink event_sink, GtkApplication* app,
                                 std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate)
    : AppSceneHostBase(event_sink),
      gate_(dispatch_gate ? std::move(dispatch_gate)
                          : std::make_shared<nve::os_modules::UiDispatchGate>()),
      app_(app) {}

GtkAppSceneHost::~GtkAppSceneHost() {
  shutdown();
  update_app_hold_on_main(false);
}

void GtkAppSceneHost::set_application(GtkApplication* app) noexcept {
  if (app_ == app) return;
  const bool was_held = app_held_;
  update_app_hold_on_main(false);
  app_ = app;
  if (was_held) update_app_hold_on_main(true);
}

void GtkAppSceneHost::set_desktop_app_uri(std::string app_uri) {
  desktop_app_uri_ = std::move(app_uri);
}

void GtkAppSceneHost::update_app_hold_on_main(bool want_hold) noexcept {
  if (app_ == nullptr || app_held_ == want_hold) return;
  if (want_hold) {
    g_application_hold(G_APPLICATION(app_));
    app_held_ = true;
  } else {
    g_application_release(G_APPLICATION(app_));
    app_held_ = false;
  }
}

bool GtkAppSceneHost::configure_flyout_window(GtkWindow* window, const nve::hybrid::ScreenRect& rect,
                                              nve::hybrid::FlyoutEdge edge) noexcept {
  if (window == nullptr) return false;
  gtk_window_set_decorated(window, FALSE);
  gtk_window_set_resizable(window, FALSE);
  gtk_window_set_default_size(window, std::max(1, static_cast<int>(std::lround(rect.width))),
                              std::max(1, static_cast<int>(std::lround(rect.height))));
  const LayerShellApi& ls = layer_shell_api();
  if (!ls.available) return false;
  // gtk4-layer-shell enum values: LAYER_OVERLAY=3, EDGE_LEFT=0, RIGHT=1, TOP=2, BOTTOM=3, KB_ON_DEMAND=2.
  ls.init_for_window(window);
  ls.set_layer(window, 3);
  if (ls.set_keyboard_mode != nullptr) ls.set_keyboard_mode(window, 2);
  const int anchor_v = (edge == nve::hybrid::FlyoutEdge::Top) ? 3 : 2;
  ls.set_anchor(window, anchor_v, TRUE);
  ls.set_anchor(window, 0, TRUE);
  ls.set_margin(window, 0, std::max(0, static_cast<int>(std::lround(rect.x))));
  ls.set_margin(window, anchor_v, std::max(0, static_cast<int>(std::lround(rect.y))));
  return true;
}

nve::hybrid::AppSceneCapabilities GtkAppSceneHost::capabilities(NveSurfaceToken) {
  const bool wayland = nve_as_linux_is_wayland() != 0u;
  const bool has_layer_shell = wayland && layer_shell_api().available;
  return nve::hybrid::AppSceneCapabilities{
      .supportsMultiSurface = true,
      .supportsAccessoryMode = true,
      .supportsAnchoredFlyout = true,
      .supportsStatusItemAnchor = true,
      .supportsGlobalPositioning = !wayland || has_layer_shell,
      .supportsSheet = true,
      .supportsPip = false,
      .supportsBackdropMaterial = false,
      .supportsAppBadge = nve_as_linux_has_session_bus() != 0u,
      .reserved0 = 0u,
      .reserved1 = 0u,
      .reserved2 = 0u,
  };
}

void GtkAppSceneHost::setAppBadge(NveSurfaceToken, const std::optional<std::string>& label) {
  apply_linux_launcher_badge(desktop_app_uri_, label);
}

std::vector<nve::hybrid::DisplayInfo> GtkAppSceneHost::listDisplays(NveSurfaceToken) {
  return nve::os_modules::run_sync_on_gtk_main(gate_, []() -> std::vector<nve::hybrid::DisplayInfo> {
    std::vector<nve::hybrid::DisplayInfo> out;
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
        out.push_back(nve::hybrid::DisplayInfo{
            .displayId = static_cast<uint32_t>(i + 1u),
            .boundsX = static_cast<float>(geom.x),
            .boundsY = static_cast<float>(geom.y),
            .boundsWidth = static_cast<float>(std::max(1, geom.width)),
            .boundsHeight = static_cast<float>(std::max(1, geom.height)),
            .workX = static_cast<float>(geom.x),
            .workY = static_cast<float>(geom.y),
            .workWidth = static_cast<float>(std::max(1, geom.width)),
            .workHeight = static_cast<float>(std::max(1, geom.height)),
            .scaleFactor = scale,
            .isPrimary = (i == 0u),
            .reserved0 = 0u,
            .reserved1 = 0u,
            .reserved2 = 0u,
        });
        g_object_unref(mon);
      }
    }
    if (out.empty()) {
      out.push_back(detail::default_fallback_display());
    }
    return out;
  });
}

int32_t GtkAppSceneHost::apply_os_presence(nve::hybrid::AppPresence presence) noexcept {
  const bool resident = (presence == nve::hybrid::AppPresence::Accessory ||
                         presence == nve::hybrid::AppPresence::Adaptive);
  try {
    nve::os_modules::run_sync_on_gtk_main(gate_, [this, resident]() -> int {
      update_app_hold_on_main(resident);
      return 0;
    });
    return NVE_MOD_OK;
  } catch (const nve::host::DirectError& e) {
    return e.code();
  } catch (...) {
    return NVE_MOD_INTERNAL_ERROR;
  }
}

}  // namespace nve::app_scene
