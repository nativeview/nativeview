// Pure GTK4 (`GMenu` + `GSimpleAction` + non-blocking `GtkPopoverMenu` + `GDBus` StatusNotifierItem)
// Direct-FFI host leaf for `hosts/gtk-shell` — ZERO GTK3 / `libappindicator`.
#pragma once

#include <cstdint>
#include <memory>
#include <optional>
#include <string>

#include <gtk/gtk.h>

#include <nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

namespace nv::desktop_menu {

class GtkDesktopMenuHost final : public nv::hybrid::HybridDesktopMenuHost {
 public:
  explicit GtkDesktopMenuHost(
      NvDirectEventSink event_sink = {nullptr, nullptr},
      GtkApplication* app = nullptr,
      std::shared_ptr<nv::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~GtkDesktopMenuHost() override;

  GtkDesktopMenuHost(const GtkDesktopMenuHost&) = delete;
  GtkDesktopMenuHost& operator=(const GtkDesktopMenuHost&) = delete;

  void set_event_sink(NvDirectEventSink sink) noexcept;
  void set_target_surface(NvSurfaceToken token) noexcept;
  void set_application(GtkApplication* app) noexcept;
  void attach_window(uint32_t surface_id, GtkWidget* window, GtkWidget* popover_parent = nullptr,
                     GtkWidget* menu_bar_box = nullptr);
  void detach_window(uint32_t surface_id);
  /// Invalidates the event sink and tears down popups, menu bars, accels, and SNI objects on GTK main.
  void shutdown() noexcept;

  // `HybridDesktopMenuHost` overrides.
  nv::hybrid::DesktopMenuCapabilities capabilities(NvSurfaceToken surface) override;
  void setAppMenu(NvSurfaceToken surface, const std::vector<nv::hybrid::MenuItemSpec>& items) override;
  void setWindowMenu(NvSurfaceToken surface, uint32_t surfaceId,
                     const std::vector<nv::hybrid::MenuItemSpec>& items) override;
  void updateItem(NvSurfaceToken surface, const nv::hybrid::MenuItemPatch& patch) override;
  void showContextMenu(NvSurfaceToken surface, const nv::hybrid::ContextMenuRequest& req) override;
  void setTrayIcon(NvSurfaceToken surface, const nv::hybrid::TrayIconSpec& spec) override;
  void updateTrayIcon(NvSurfaceToken surface, const nv::hybrid::TrayIconPatch& patch) override;
  void removeTrayIcon(NvSurfaceToken surface, uint32_t trayId) override;
  std::optional<nv::hybrid::TrayAnchorRect> getTrayAnchorRect(NvSurfaceToken surface,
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

}  // namespace nv::desktop_menu
