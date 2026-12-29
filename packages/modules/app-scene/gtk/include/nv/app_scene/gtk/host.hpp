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

#include <nv/app_scene/common.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

namespace nv::app_scene {

struct LayerShellMargins {
  int left = 0;
  int vertical_edge = 2;  // 2 = EDGE_TOP, 3 = EDGE_BOTTOM
  int vertical_margin = 0;
};

class GtkAppSceneHost final : public AppSceneHostBase {
 public:
  explicit GtkAppSceneHost(
      NvDirectEventSink event_sink = {nullptr, nullptr},
      GtkApplication* app = nullptr,
      std::shared_ptr<nv::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~GtkAppSceneHost() override;

  GtkAppSceneHost(const GtkAppSceneHost&) = delete;
  GtkAppSceneHost& operator=(const GtkAppSceneHost&) = delete;

  void set_application(GtkApplication* app) noexcept;
  void set_desktop_app_uri(std::string app_uri);
  [[nodiscard]] bool holds_application() const noexcept { return app_held_; }

  /// Pure monitor-relative margin calculation for `gtk4-layer-shell` (tested directly).
  [[nodiscard]] static LayerShellMargins compute_layer_shell_margins(
      const nv::hybrid::ScreenRect& rect,
      int mon_x,
      int mon_y,
      int mon_w,
      int mon_h,
      nv::hybrid::FlyoutEdge edge) noexcept;

  /// Configures an undecorated GTK4 flyout window: uses optional dynamic `gtk4-layer-shell`
  /// (`LAYER_OVERLAY`) when available on Wayland, else an honest undecorated utility window.
  static bool configure_flyout_window(GtkWindow* window, const nv::hybrid::ScreenRect& rect,
                                      nv::hybrid::FlyoutEdge edge) noexcept;

  /// Updates an existing `gtk4-layer-shell` flyout's target monitor and edge margins.
  static bool update_flyout_position(GtkWindow* window, const nv::hybrid::ScreenRect& rect,
                                     nv::hybrid::FlyoutEdge edge) noexcept;

  /// Applies one morph frame (bounds, corner radius, vibrancy alpha) to a live GTK4 flyout.
  static bool apply_flyout_morph(GtkWindow* window, const nv::hybrid::ScreenRect& rect,
                                 nv::hybrid::FlyoutEdge edge, float corner_radius,
                                 float vibrancy_alpha) noexcept;

  nv::hybrid::AppSceneCapabilities capabilities(NvSurfaceToken surface) override;
  void setAppBadge(NvSurfaceToken surface, const std::optional<std::string>& label) override;
  std::vector<nv::hybrid::DisplayInfo> listDisplays(NvSurfaceToken surface) override;

 protected:
  void apply_progress(const detail::Progress& progress) noexcept override;
  int32_t apply_os_presence(nv::hybrid::AppPresence presence) noexcept override;
  void dispatch_ui_sync(std::function<void()> fn) override;

 private:
  void update_app_hold_on_main(bool want_hold) noexcept;
  bool query_layer_shell_supported() noexcept;

  std::shared_ptr<nv::os_modules::UiDispatchGate> gate_;
  GtkApplication* app_ = nullptr;
  bool want_hold_ = false;
  bool app_held_ = false;
  std::atomic<int> layer_shell_cached_{-1};
  std::string desktop_app_uri_{"application://io.github.nativeview.GtkShell.desktop"};
};

}  // namespace nv::app_scene
