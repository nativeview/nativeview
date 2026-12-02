// Pure GTK4 (`GMenu` + `GSimpleAction` + non-blocking `GtkPopoverMenu` + `GDBus` StatusNotifierItem)
// Direct-FFI host leaf for `hosts/gtk-shell` — ZERO GTK3 / `libappindicator`.
#pragma once

#include <cstdint>
#include <memory>
#include <optional>
#include <string>

#include <gtk/gtk.h>

#include <nve/desktop_menu/DesktopMenuHybridSpec.generated.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

namespace nve::desktop_menu {

class GtkDesktopMenuHost final : public nve::hybrid::HybridDesktopMenuHost {
 public:
  explicit GtkDesktopMenuHost(
      NveDirectEventSink event_sink = {nullptr, nullptr},
      GtkApplication* app = nullptr,
      std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~GtkDesktopMenuHost() override;

  GtkDesktopMenuHost(const GtkDesktopMenuHost&) = delete;
  GtkDesktopMenuHost& operator=(const GtkDesktopMenuHost&) = delete;

  void set_event_sink(NveDirectEventSink sink) noexcept;
  void set_target_surface(NveSurfaceToken token) noexcept;
  void set_application(GtkApplication* app) noexcept;
  void attach_window(uint32_t surface_id, GtkWidget* window, GtkWidget* popover_parent = nullptr,
                     GtkWidget* menu_bar_box = nullptr);
  void detach_window(uint32_t surface_id);
  /// Invalidates the event sink and tears down popups, menu bars, accels, and SNI objects on GTK main.
  void shutdown() noexcept;

  // `HybridDesktopMenuHost` overrides.
  nve::hybrid::DesktopMenuCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppMenu(NveSurfaceToken surface, const std::vector<nve::hybrid::MenuItemSpec>& items) override;
  void setWindowMenu(NveSurfaceToken surface, uint32_t surfaceId,
                     const std::vector<nve::hybrid::MenuItemSpec>& items) override;
  void updateItem(NveSurfaceToken surface, const nve::hybrid::MenuItemPatch& patch) override;
  void showContextMenu(NveSurfaceToken surface, const nve::hybrid::ContextMenuRequest& req) override;
  void setTrayIcon(NveSurfaceToken surface, const nve::hybrid::TrayIconSpec& spec) override;
  void updateTrayIcon(NveSurfaceToken surface, const nve::hybrid::TrayIconPatch& patch) override;
  void removeTrayIcon(NveSurfaceToken surface, uint32_t trayId) override;
  std::optional<nve::hybrid::TrayAnchorRect> getTrayAnchorRect(NveSurfaceToken surface,
                                                               uint32_t trayId) override;

  // Inspection & real `GMenu`/`GSimpleAction` activation test helpers.
  [[nodiscard]] GMenuModel* app_menu_model() const noexcept;
  [[nodiscard]] GMenuModel* window_menu_model(uint32_t surface_id) const noexcept;
  [[nodiscard]] GSimpleAction* action_for_item(uint32_t item_id) const noexcept;
  /// Activates the real `GSimpleAction` for `item_id` via `g_action_activate(...)`.
  [[nodiscard]] bool activate_item_action(uint32_t item_id);
  [[nodiscard]] bool item_enabled(uint32_t item_id) const;
  [[nodiscard]] bool item_checked(uint32_t item_id) const;
  [[nodiscard]] std::string item_label(uint32_t item_id) const;
  [[nodiscard]] std::string item_accel(uint32_t item_id) const;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nve::desktop_menu
