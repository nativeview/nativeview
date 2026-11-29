// Win32 (`CreateMenu` / `CreatePopupMenu` / `PostMessageW(WM_NVE_SHOW_CONTEXT_MENU)` ->
// `TrackPopupMenuEx` / `CreateAcceleratorTableW` / `Shell_NotifyIconW`) + portable desktop-menu
// Direct-FFI host leaf (`nve::hybrid::HybridDesktopMenuHost`) for `hosts/windows-shell`.
#pragma once

#include <cstdint>
#include <deque>
#include <mutex>
#include <optional>
#include <string>
#include <unordered_map>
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

/// Portable representation of one Win32 `ACCEL` table entry (`fVirt`, `key`, `cmd`).
struct WinAccelEntry {
  uint8_t virt_flags = 0u;  // bit 0: FVIRTKEY, bit 2: FSHIFT, bit 3: FCONTROL, bit 4: FALT
  uint16_t vk_code = 0u;
  uint16_t cmd_id = 0u;
};

class WinDesktopMenuHost final : public nve::hybrid::HybridDesktopMenuHost {
 public:
  explicit WinDesktopMenuHost(NveDirectEventSink event_sink = {nullptr, nullptr});
  ~WinDesktopMenuHost() override;

  WinDesktopMenuHost(const WinDesktopMenuHost&) = delete;
  WinDesktopMenuHost& operator=(const WinDesktopMenuHost&) = delete;

  void set_event_sink(NveDirectEventSink sink) noexcept;
  void set_target_surface(NveSurfaceToken token) noexcept;

#ifdef _WIN32
  void bind_window_hwnd(uint64_t window_id, HWND hwnd);
  void unbind_window_hwnd(uint64_t window_id);
  /// Handles `WM_COMMAND`, `kWmNveShowContextMenu`, and `kWmNveTrayCallback` inside `WndProc`.
  bool handle_window_message(uint64_t window_id, HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);
  [[nodiscard]] HACCEL accelerator_table(uint64_t window_id) const noexcept;
#endif

  // `HybridDesktopMenuHost` overrides.
  nve::hybrid::DesktopMenuCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppMenu(NveSurfaceToken surface, const std::vector<nve::hybrid::MenuItemSpec>& items) override;
  void setWindowMenu(NveSurfaceToken surface, uint64_t windowId,
                     const std::vector<nve::hybrid::MenuItemSpec>& items) override;
  void updateItem(NveSurfaceToken surface, const nve::hybrid::MenuItemPatch& patch) override;
  void showContextMenu(NveSurfaceToken surface, const nve::hybrid::ContextMenuRequest& req) override;
  void setTrayIcon(NveSurfaceToken surface, const nve::hybrid::TrayIconSpec& spec) override;
  void removeTrayIcon(NveSurfaceToken surface, uint32_t trayId) override;

  // Portable dispatch & inspection helpers (exercised directly on macOS/Linux & Win32 CTest).
  [[nodiscard]] bool dispatch_command(uint64_t window_id, uint32_t item_id,
                                      nve::hybrid::MenuEventSource source =
                                          nve::hybrid::MenuEventSource::WindowMenuBar);
  [[nodiscard]] bool dispatch_tray_event(uint32_t tray_id, nve::hybrid::TrayTrigger trigger,
                                         float x, float y);
  [[nodiscard]] std::optional<nve::hybrid::ContextMenuRequest> pop_pending_context_menu();
  void notify_context_menu_closed(uint64_t request_id);
  [[nodiscard]] std::optional<nve::hybrid::MenuItemSpec> find_item(uint32_t item_id) const;
  [[nodiscard]] std::vector<WinAccelEntry> accelerator_entries(uint64_t window_id) const;
  [[nodiscard]] size_t tray_count() const;

 private:
  struct WindowMenuState {
    std::vector<nve::hybrid::MenuItemSpec> items;
    std::vector<WinAccelEntry> accels;
#ifdef _WIN32
    HWND hwnd = nullptr;
    HMENU hmenu = nullptr;
    HACCEL haccel = nullptr;
#endif
  };

  struct TrayState {
    nve::hybrid::TrayIconSpec spec;
#ifdef _WIN32
    HWND hwnd = nullptr;
    HICON hicon = nullptr;
    HMENU hmenu = nullptr;
#endif
  };

  mutable std::mutex mu_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken target_surface_{0u, 0u};
  std::unordered_map<uint64_t, WindowMenuState> windows_;
  std::unordered_map<uint32_t, TrayState> trays_;
  std::deque<nve::hybrid::ContextMenuRequest> pending_context_menus_;
};

}  // namespace nve::desktop_menu
