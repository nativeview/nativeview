// Thin GTK4 Direct-FFI app-scene toolkit leaf (`AppSceneHostBase` + GDK4 monitor enumeration +
// optional dynamic `gtk4-layer-shell` flyout anchoring + pure-GIO Linux launcher badge).
// Zero Apple/Win32 OS headers or platform macros (`[INV:os-module-single-source]`).
#pragma once

#include <gtk/gtk.h>

#include <atomic>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#include <nve/app_scene/app_scene_common.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

namespace nve::app_scene {

struct LayerShellMargins {
  int left = 0;
  int vertical_edge = 2;  // 2 = EDGE_TOP, 3 = EDGE_BOTTOM
  int vertical_margin = 0;
};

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

  /// Pure monitor-relative margin calculation for `gtk4-layer-shell` (tested directly).
  [[nodiscard]] static LayerShellMargins compute_layer_shell_margins(
      const nve::hybrid::ScreenRect& rect,
      int mon_x,
      int mon_y,
      int mon_w,
      int mon_h,
      nve::hybrid::FlyoutEdge edge) noexcept;

  /// Configures an undecorated GTK4 flyout window: uses optional dynamic `gtk4-layer-shell`
  /// (`LAYER_OVERLAY`) when available on Wayland, else an honest undecorated utility window.
  static bool configure_flyout_window(GtkWindow* window, const nve::hybrid::ScreenRect& rect,
                                      nve::hybrid::FlyoutEdge edge) noexcept;

  /// Updates an existing `gtk4-layer-shell` flyout's target monitor and edge margins.
  static bool update_flyout_position(GtkWindow* window, const nve::hybrid::ScreenRect& rect,
                                     nve::hybrid::FlyoutEdge edge) noexcept;

  nve::hybrid::AppSceneCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppBadge(NveSurfaceToken surface, const std::optional<std::string>& label) override;
  std::vector<nve::hybrid::DisplayInfo> listDisplays(NveSurfaceToken surface) override;

 protected:
  int32_t apply_os_presence(nve::hybrid::AppPresence presence) noexcept override;
  void dispatch_ui_sync(std::function<void()> fn) override;

 private:
  void update_app_hold_on_main(bool want_hold) noexcept;
  bool query_layer_shell_supported() noexcept;

  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  GtkApplication* app_ = nullptr;
  bool want_hold_ = false;
  bool app_held_ = false;
  std::atomic<int> layer_shell_cached_{-1};
  std::string desktop_app_uri_{"application://dev.nve.GtkShell.desktop"};
};

}  // namespace nve::app_scene
