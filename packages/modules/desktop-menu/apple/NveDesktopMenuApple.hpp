// Apple `NSMenu` / non-blocking context menu / `NSStatusItem` Direct-FFI host leaf
// implementing `nve::hybrid::HybridDesktopMenuHost` (macOS AppKit; honest all-false on iOS).
#pragma once

#include <cstdint>
#include <memory>
#include <optional>
#include <string>

#include <nve/desktop_menu/DesktopMenuHybridSpec.generated.hpp>

namespace nve::desktop_menu {

class AppleDesktopMenuHost final : public nve::hybrid::HybridDesktopMenuHost {
 public:
  explicit AppleDesktopMenuHost(NveDirectEventSink event_sink = {nullptr, nullptr},
                                bool apply_to_nsapp = true);
  ~AppleDesktopMenuHost() override;

  AppleDesktopMenuHost(const AppleDesktopMenuHost&) = delete;
  AppleDesktopMenuHost& operator=(const AppleDesktopMenuHost&) = delete;

  void set_event_sink(NveDirectEventSink sink) noexcept;
  void set_target_surface(NveSurfaceToken token) noexcept;
  void bind_window(uint32_t surface_id, void* ns_window) noexcept;
  void unbind_window(uint32_t surface_id) noexcept;
  /// Invalidates the event sink and tears down owned AppKit menus, trays, and open popups safely.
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

  // Inspection / native test helpers (exercising real AppKit `NSMenu` & `NSStatusItem` handles).
  [[nodiscard]] void* app_menu_handle() const noexcept;
  [[nodiscard]] void* item_handle(uint32_t item_id) const noexcept;
  [[nodiscard]] void* tray_item_handle(uint32_t tray_id) const noexcept;
  [[nodiscard]] std::string item_title(uint32_t item_id) const;
  [[nodiscard]] bool item_enabled(uint32_t item_id) const;
  [[nodiscard]] bool item_checked(uint32_t item_id) const;
  [[nodiscard]] std::string item_key_equivalent(uint32_t item_id) const;
  [[nodiscard]] uint64_t item_modifier_mask(uint32_t item_id) const;
  /// Triggers the real AppKit `NSMenuItem` target-action selector for `item_id` (for native CTest).
  [[nodiscard]] bool perform_item_action(uint32_t item_id);
  /// Triggers the real `NSStatusBarButton` action for `tray_id` (for native CTest).
  [[nodiscard]] bool perform_tray_click(uint32_t tray_id, nve::hybrid::TrayTrigger trigger);
  /// Invokes the production `onTrayButton:` path with a synthetic `NSEvent*` without modal popup blocking.
  [[nodiscard]] bool dispatch_tray_event_for_test(uint32_t tray_id, void* ns_event,
                                                  bool* out_would_pop_menu = nullptr);
  /// Pure Cocoa bottom-left -> NVE top-left logical screen coordinate flip.
  static void flip_screen_rect(double origin_x, double origin_y, double width, double height,
                               double primary_height, float* out_x, float* out_y, float* out_w,
                               float* out_h) noexcept;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nve::desktop_menu
