// Qt 6 Widgets (`QMenuBar` + non-blocking `QMenu::popup` + `QSystemTrayIcon`) Direct-FFI host leaf
// for `hosts/qt-shell` (`QT_NO_KEYWORDS` clean, `UiDispatchGate` marshaled, `SinkGuard` teardown-safe).
#pragma once

#include <cstdint>
#include <memory>
#include <optional>

#include <QAction>
#include <QMenuBar>
#include <QWidget>

#include <nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

namespace nv::desktop_menu {

class QtDesktopMenuHost final : public nv::hybrid::HybridDesktopMenuHost {
 public:
  explicit QtDesktopMenuHost(
      NvDirectEventSink event_sink = {nullptr, nullptr},
      std::shared_ptr<nv::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~QtDesktopMenuHost() override;

  QtDesktopMenuHost(const QtDesktopMenuHost&) = delete;
  QtDesktopMenuHost& operator=(const QtDesktopMenuHost&) = delete;

  void set_event_sink(NvDirectEventSink sink) noexcept;
  void set_target_surface(NvSurfaceToken token) noexcept;
  void attach_window(uint32_t surface_id, QWidget* window, QMenuBar* menu_bar = nullptr);
  void detach_window(uint32_t surface_id);
  /// Invalidates event sink and closes active popups, bars, and trays cleanly on Qt main thread.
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

  // Inspection / native Qt CTest helpers.
  [[nodiscard]] QMenuBar* app_menu_bar() const noexcept;
  [[nodiscard]] QMenuBar* window_menu_bar(uint32_t surface_id) const noexcept;
  [[nodiscard]] QAction* action_for_item(uint32_t item_id) const noexcept;
  [[nodiscard]] size_t active_popup_count() const;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::desktop_menu
