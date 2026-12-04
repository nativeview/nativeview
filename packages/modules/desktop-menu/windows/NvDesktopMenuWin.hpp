// Win32 (`CreateMenu` / `CreatePopupMenu` / `PostMessageW(WM_NV_SHOW_CONTEXT_MENU)` ->
// `TrackPopupMenuEx` / `CreateAcceleratorTableW` / `Shell_NotifyIconW` v4 + `TaskbarCreated`)
// + portable desktop-menu Direct-FFI host leaf (`nv::hybrid::HybridDesktopMenuHost`) for
// `hosts/windows-shell`, wrapping the single canonical C11 `nv_desktop_menu_win_core`.
#pragma once

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#include <nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

namespace nv::desktop_menu {

/// Custom Win32 messages posted asynchronously to the target window's WndProc so
/// `TrackPopupMenuEx` never runs inside `SurfaceRuntime::tick()` or holds any lock.
inline constexpr uint32_t kWmNvShowContextMenu = 0x8000u + 0x4E1u;
inline constexpr uint32_t kWmNvTrayCallback = 0x8000u + 0x4E2u;
/// Synchronous UI-thread marshal message (`SendMessageW`).
inline constexpr uint32_t kWmNvMenuInvoke = 0x8000u + 0x4E3u;

/// Portable representation of one Win32 `ACCEL` table entry (`fVirt`, `key`, `cmd`).
struct WinAccelEntry {
  uint8_t virt_flags = 0u;  // bit 0: FVIRTKEY, bit 2: FSHIFT, bit 3: FCONTROL, bit 4: FALT
  uint16_t vk_code = 0u;
  uint16_t cmd_id = 0u;
};

/// Queued non-blocking context-menu request preserving the caller's target `NvSurfaceToken`.
struct PendingContextMenu {
  NvSurfaceToken surface{0u, 0u};
  nv::hybrid::ContextMenuRequest req;
};

class WinDesktopMenuHost final : public nv::hybrid::HybridDesktopMenuHost {
 public:
  explicit WinDesktopMenuHost(NvDirectEventSink event_sink = {nullptr, nullptr},
                              bool own_message_window = false);
  ~WinDesktopMenuHost() override;

  WinDesktopMenuHost(const WinDesktopMenuHost&) = delete;
  WinDesktopMenuHost& operator=(const WinDesktopMenuHost&) = delete;

  void set_event_sink(NvDirectEventSink sink) noexcept;
  void set_target_surface(NvSurfaceToken token) noexcept;
  void shutdown() noexcept;

  /// Returns the registered `TaskbarCreated` Win32 broadcast message ID (0 on non-Win32).
  [[nodiscard]] static uint32_t taskbar_created_message() noexcept;

#ifdef _WIN32
  void bind_window_hwnd(uint32_t surface_id, HWND hwnd);
  void unbind_window_hwnd(uint32_t surface_id);
  /// Handles `WM_COMMAND`, `kWmNvShowContextMenu`, `kWmNvTrayCallback`, `kWmNvMenuInvoke`,
  /// and `TaskbarCreated`.
  bool handle_window_message(uint32_t surface_id, HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);
  [[nodiscard]] HACCEL accelerator_table(uint32_t surface_id) const noexcept;
  [[nodiscard]] HACCEL accelerator_table_for_hwnd(HWND hwnd) const noexcept;
#endif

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

  // Portable dispatch & inspection helpers (exercised directly on macOS/Linux & Win32 CTest).
  [[nodiscard]] bool dispatch_command(uint32_t surface_id, uint32_t item_id,
                                      nv::hybrid::MenuEventSource source =
                                          nv::hybrid::MenuEventSource::WindowMenuBar,
                                      NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u});
  /// Resolves a 16-bit Win32 `WM_COMMAND` / `ACCEL` command ID back to its 32-bit `item_id`.
  [[nodiscard]] std::optional<uint32_t> resolve_window_command_id(uint32_t surface_id, uint16_t cmd_id) const;
  [[nodiscard]] std::optional<uint16_t> command_id_for_item(uint32_t surface_id, uint32_t item_id) const;
  [[nodiscard]] bool dispatch_tray_event(uint32_t tray_id, nv::hybrid::TrayTrigger trigger,
                                         const nv::hybrid::TrayAnchorRect& anchor);
  [[nodiscard]] std::optional<nv::hybrid::ContextMenuRequest> pop_pending_context_menu();
  [[nodiscard]] std::optional<PendingContextMenu> take_pending_context_menu(uint64_t request_id);
  void notify_context_menu_closed(uint64_t request_id,
                                  NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u});
  [[nodiscard]] std::optional<nv::hybrid::MenuItemSpec> find_item(uint32_t item_id) const;
  [[nodiscard]] std::optional<nv::hybrid::MenuItemSpec> find_window_item(uint32_t surface_id,
                                                                          uint32_t item_id) const;
  [[nodiscard]] std::optional<nv::hybrid::MenuItemSpec> find_tray_item(uint32_t tray_id,
                                                                        uint32_t item_id) const;
  [[nodiscard]] std::vector<WinAccelEntry> accelerator_entries(uint32_t surface_id) const;
  [[nodiscard]] size_t tray_count() const;
  [[nodiscard]] bool tray_visible(uint32_t tray_id) const;
  [[nodiscard]] std::string tray_tooltip(uint32_t tray_id) const;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::desktop_menu
