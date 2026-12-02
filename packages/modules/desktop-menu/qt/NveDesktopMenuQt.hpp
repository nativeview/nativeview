// Qt 6 Widgets (`QMenuBar` + non-blocking `QMenu::popup` + `QSystemTrayIcon`) Direct-FFI host leaf
// for `hosts/qt-shell` (`QT_NO_KEYWORDS` clean, `UiDispatchGate` marshaled, `SinkGuard` teardown-safe).
#pragma once

#include <cstdint>
#include <memory>
#include <optional>

#include <QAction>
#include <QMenuBar>
#include <QWidget>

#include <nve/desktop_menu/DesktopMenuHybridSpec.generated.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

namespace nve::desktop_menu {

class QtDesktopMenuHost final : public nve::hybrid::HybridDesktopMenuHost {
 public:
  explicit QtDesktopMenuHost(
      NveDirectEventSink event_sink = {nullptr, nullptr},
      std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~QtDesktopMenuHost() override;

  QtDesktopMenuHost(const QtDesktopMenuHost&) = delete;
  QtDesktopMenuHost& operator=(const QtDesktopMenuHost&) = delete;

  void set_event_sink(NveDirectEventSink sink) noexcept;
  void set_target_surface(NveSurfaceToken token) noexcept;
  void attach_window(uint32_t surface_id, QWidget* window, QMenuBar* menu_bar = nullptr);
  void detach_window(uint32_t surface_id);
  /// Invalidates event sink and closes active popups, bars, and trays cleanly on Qt main thread.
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

  // Inspection / native Qt CTest helpers.
  [[nodiscard]] QMenuBar* app_menu_bar() const noexcept;
  [[nodiscard]] QMenuBar* window_menu_bar(uint32_t surface_id) const noexcept;
  [[nodiscard]] QAction* action_for_item(uint32_t item_id) const noexcept;
  [[nodiscard]] size_t active_popup_count() const;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nve::desktop_menu
