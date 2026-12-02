// Thin GTK4 Direct-FFI app-scene toolkit leaf (`AppSceneHostBase` + GDK4 monitor enumeration +
// optional dynamic `gtk4-layer-shell` flyout anchoring + pure-GIO Linux launcher badge).
// Zero Apple/Win32 OS headers or platform macros (`[INV:os-module-single-source]`).
#pragma once

#include <gtk/gtk.h>

#include <memory>
#include <optional>
#include <string>
#include <vector>

#include <nve/app_scene/app_scene_common.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

namespace nve::app_scene {

class GtkAppSceneHost final : public AppSceneHostBase {
 public:
  explicit GtkAppSceneHost(
      NveDirectEventSink event_sink = {nullptr, nullptr},
      GtkApplication* app = nullptr,
      std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~GtkAppSceneHost() override;

  GtkAppSceneHost(const GtkAppSceneHost&) = delete;
  GtkAppSceneHost& operator=(const GtkAppSceneHost&) = delete;

  void set_application(GtkApplication* app) noexcept;
  void set_desktop_app_uri(std::string app_uri);
  [[nodiscard]] bool holds_application() const noexcept { return app_held_; }

  /// Configures an undecorated GTK4 flyout window: uses optional dynamic `gtk4-layer-shell`
  /// (`LAYER_OVERLAY`) when available on Wayland, else an honest undecorated utility window.
  static bool configure_flyout_window(GtkWindow* window, const nve::hybrid::ScreenRect& rect,
                                      nve::hybrid::FlyoutEdge edge) noexcept;

  nve::hybrid::AppSceneCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppBadge(NveSurfaceToken surface, const std::optional<std::string>& label) override;
  std::vector<nve::hybrid::DisplayInfo> listDisplays(NveSurfaceToken surface) override;

 protected:
  int32_t apply_os_presence(nve::hybrid::AppPresence presence) noexcept override;

 private:
  void update_app_hold_on_main(bool want_hold) noexcept;

  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  GtkApplication* app_ = nullptr;
  bool app_held_ = false;
  std::string desktop_app_uri_{"application://dev.nve.GtkShell.desktop"};
};

}  // namespace nve::app_scene
