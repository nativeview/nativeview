// Win32 (`CreateMenu` / `CreatePopupMenu` / `PostMessageW(WM_NVE_SHOW_CONTEXT_MENU)` ->
// `TrackPopupMenuEx` / `CreateAcceleratorTableW` / `Shell_NotifyIconW` v4 + `TaskbarCreated`)
// + portable desktop-menu Direct-FFI host leaf (`nve::hybrid::HybridDesktopMenuHost`) for
// `hosts/windows-shell`, wrapping the single canonical C11 `nve_desktop_menu_win_core`.
#pragma once

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#include <nve/desktop_menu/DesktopMenuHybridSpec.generated.hpp>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

namespace nve::desktop_menu {

/// Custom Win32 messages posted asynchronously to the target window's WndProc so
/// `TrackPopupMenuEx` never runs inside `SurfaceRuntime::tick()` or holds any lock.
inline constexpr uint32_t kWmNveShowContextMenu = 0x8000u + 0x4E1u;
inline constexpr uint32_t kWmNveTrayCallback = 0x8000u + 0x4E2u;
/// Synchronous UI-thread marshal message (`SendMessageW`).
inline constexpr uint32_t kWmNveMenuInvoke = 0x8000u + 0x4E3u;

/// Portable representation of one Win32 `ACCEL` table entry (`fVirt`, `key`, `cmd`).
struct WinAccelEntry {
  uint8_t virt_flags = 0u;  // bit 0: FVIRTKEY, bit 2: FSHIFT, bit 3: FCONTROL, bit 4: FALT
  uint16_t vk_code = 0u;
  uint16_t cmd_id = 0u;
};

/// Queued non-blocking context-menu request preserving the caller's target `NveSurfaceToken`.
struct PendingContextMenu {
  NveSurfaceToken surface{0u, 0u};
  nve::hybrid::ContextMenuRequest req;
};

class WinDesktopMenuHost final : public nve::hybrid::HybridDesktopMenuHost {
 public:
  explicit WinDesktopMenuHost(NveDirectEventSink event_sink = {nullptr, nullptr},
                              bool own_message_window = false);
  ~WinDesktopMenuHost() override;

  WinDesktopMenuHost(const WinDesktopMenuHost&) = delete;
  WinDesktopMenuHost& operator=(const WinDesktopMenuHost&) = delete;

  void set_event_sink(NveDirectEventSink sink) noexcept;
  void set_target_surface(NveSurfaceToken token) noexcept;
  void shutdown() noexcept;

  /// Returns the registered `TaskbarCreated` Win32 broadcast message ID (0 on non-Win32).
  [[nodiscard]] static uint32_t taskbar_created_message() noexcept;

#ifdef _WIN32
  void bind_window_hwnd(uint32_t surface_id, HWND hwnd);
  void unbind_window_hwnd(uint32_t surface_id);
  /// Handles `WM_COMMAND`, `kWmNveShowContextMenu`, `kWmNveTrayCallback`, `kWmNveMenuInvoke`,
  /// and `TaskbarCreated`.
  bool handle_window_message(uint32_t surface_id, HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);
  [[nodiscard]] HACCEL accelerator_table(uint32_t surface_id) const noexcept;
  [[nodiscard]] HACCEL accelerator_table_for_hwnd(HWND hwnd) const noexcept;
#endif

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

  // Portable dispatch & inspection helpers (exercised directly on macOS/Linux & Win32 CTest).
  [[nodiscard]] bool dispatch_command(uint32_t surface_id, uint32_t item_id,
                                      nve::hybrid::MenuEventSource source =
                                          nve::hybrid::MenuEventSource::WindowMenuBar,
                                      NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u});
  /// Resolves a 16-bit Win32 `WM_COMMAND` / `ACCEL` command ID back to its 32-bit `item_id`.
  [[nodiscard]] std::optional<uint32_t> resolve_window_command_id(uint32_t surface_id, uint16_t cmd_id) const;
  [[nodiscard]] std::optional<uint16_t> command_id_for_item(uint32_t surface_id, uint32_t item_id) const;
  [[nodiscard]] bool dispatch_tray_event(uint32_t tray_id, nve::hybrid::TrayTrigger trigger,
                                         const nve::hybrid::TrayAnchorRect& anchor);
  [[nodiscard]] std::optional<nve::hybrid::ContextMenuRequest> pop_pending_context_menu();
  [[nodiscard]] std::optional<PendingContextMenu> take_pending_context_menu(uint64_t request_id);
  void notify_context_menu_closed(uint64_t request_id,
                                  NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u});
  [[nodiscard]] std::optional<nve::hybrid::MenuItemSpec> find_item(uint32_t item_id) const;
  [[nodiscard]] std::optional<nve::hybrid::MenuItemSpec> find_window_item(uint32_t surface_id,
                                                                          uint32_t item_id) const;
  [[nodiscard]] std::optional<nve::hybrid::MenuItemSpec> find_tray_item(uint32_t tray_id,
                                                                        uint32_t item_id) const;
  [[nodiscard]] std::vector<WinAccelEntry> accelerator_entries(uint32_t surface_id) const;
  [[nodiscard]] size_t tray_count() const;
  [[nodiscard]] bool tray_visible(uint32_t tray_id) const;
  [[nodiscard]] std::string tray_tooltip(uint32_t tray_id) const;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nve::desktop_menu
