// Win32 (`CreateMenu` / `CreatePopupMenu` / `PostMessageW(WM_NVE_SHOW_CONTEXT_MENU)` ->
// `TrackPopupMenuEx` / `CreateAcceleratorTableW` / `Shell_NotifyIconW`) + portable desktop-menu
// Direct-FFI host leaf (`nve::hybrid::HybridDesktopMenuHost`) for `hosts/windows-shell`.
#pragma once

#include <cstdint>
#include <deque>
#include <memory>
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

struct SinkGuard;

/// Custom Win32 messages posted asynchronously to the target window's WndProc so
/// `TrackPopupMenuEx` never runs inside `SurfaceRuntime::tick()` or holds any lock.
inline constexpr uint32_t kWmNveShowContextMenu = 0x8000u + 0x4E1u;
inline constexpr uint32_t kWmNveTrayCallback = 0x8000u + 0x4E2u;
/// Synchronous UI-thread marshal message (`SendMessageW(..., lparam = std::function<void()>*)`).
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
  explicit WinDesktopMenuHost(NveDirectEventSink event_sink = {nullptr, nullptr});
  ~WinDesktopMenuHost() override;

  WinDesktopMenuHost(const WinDesktopMenuHost&) = delete;
  WinDesktopMenuHost& operator=(const WinDesktopMenuHost&) = delete;

  void set_event_sink(NveDirectEventSink sink) noexcept;
  void set_target_surface(NveSurfaceToken token) noexcept;
  void shutdown() noexcept;

#ifdef _WIN32
  void bind_window_hwnd(uint64_t window_id, HWND hwnd);
  void unbind_window_hwnd(uint64_t window_id);
  /// Handles `WM_COMMAND`, `kWmNveShowContextMenu`, `kWmNveTrayCallback`, and `kWmNveMenuInvoke`.
  bool handle_window_message(uint64_t window_id, HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);
  [[nodiscard]] HACCEL accelerator_table(uint64_t window_id) const noexcept;
  [[nodiscard]] HACCEL accelerator_table_for_hwnd(HWND hwnd) const noexcept;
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
                                          nve::hybrid::MenuEventSource::WindowMenuBar,
                                      NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u});
  /// Resolves a 16-bit Win32 `WM_COMMAND` / `ACCEL` command ID back to its 32-bit `item_id`.
  [[nodiscard]] std::optional<uint32_t> resolve_window_command_id(uint64_t window_id, uint16_t cmd_id) const;
  [[nodiscard]] std::optional<uint16_t> command_id_for_item(uint64_t window_id, uint32_t item_id) const;
  [[nodiscard]] bool dispatch_tray_event(uint32_t tray_id, nve::hybrid::TrayTrigger trigger,
                                         float x, float y);
  [[nodiscard]] std::optional<nve::hybrid::ContextMenuRequest> pop_pending_context_menu();
  [[nodiscard]] std::optional<PendingContextMenu> take_pending_context_menu(uint64_t request_id);
  void notify_context_menu_closed(uint64_t request_id,
                                  NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u});
  [[nodiscard]] std::optional<nve::hybrid::MenuItemSpec> find_item(uint32_t item_id) const;
  [[nodiscard]] std::optional<nve::hybrid::MenuItemSpec> find_window_item(uint64_t window_id,
                                                                          uint32_t item_id) const;
  [[nodiscard]] std::optional<nve::hybrid::MenuItemSpec> find_tray_item(uint32_t tray_id,
                                                                        uint32_t item_id) const;
  [[nodiscard]] std::vector<WinAccelEntry> accelerator_entries(uint64_t window_id) const;
  [[nodiscard]] size_t tray_count() const;

 private:
#ifdef _WIN32
  struct SubmenuLocation {
    HMENU parent = nullptr;
    UINT position = 0u;
  };
#endif

  struct WindowMenuState {
    std::vector<nve::hybrid::MenuItemSpec> items;
    std::unordered_map<uint32_t, uint16_t> item_to_cmd;
    std::unordered_map<uint16_t, uint32_t> cmd_to_item;
    std::vector<WinAccelEntry> accels;
#ifdef _WIN32
    HWND hwnd = nullptr;
    HMENU hmenu = nullptr;
    HACCEL haccel = nullptr;
    std::unordered_map<uint32_t, SubmenuLocation> submenus;
#endif
  };

  struct TrayState {
    nve::hybrid::TrayIconSpec spec;
#ifdef _WIN32
    HWND hwnd = nullptr;
    HICON hicon = nullptr;
#endif
  };

#ifdef _WIN32
  HWND find_ui_hwnd_locked(uint64_t preferred_window_id) const noexcept;
#endif

  mutable std::mutex mu_;
  bool shutting_down_ = false;
  std::shared_ptr<SinkGuard> sink_guard_;
  std::unordered_map<uint64_t, WindowMenuState> windows_;
  std::unordered_map<uint32_t, TrayState> trays_;
  std::deque<PendingContextMenu> pending_context_menus_;
};

}  // namespace nve::desktop_menu
