#pragma once

#include "NveWinHost.hpp"
#if defined(_WIN32)
#include "NveWinHostWindow.hpp"
#endif

#include <nve/os_modules/managed_window_ops.hpp>

#include <cstdint>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace nve::desktop_menu {
class WinDesktopMenuHost;
}

namespace nve::win {

using WinManagedWindowSpec = nve::os_modules::ManagedWindowSpec<std::string>;

struct WinManagedEntry {
  WinManagedWindowSpec spec{};
  bool headless_controller{false};
  bool hibernated{false};
  std::unique_ptr<NveWinHost> headless_host;
#if defined(_WIN32)
  std::unique_ptr<NveWinHostWindow> window;
#endif
};

/// Multi-window Win32 + portable lifecycle manager backed by a single `nve::host::WindowManagerHost`.
class NveWinWindowManager
    : public nve::os_modules::ManagedWindowManagerBase<
          NveWinWindowManager, WinManagedEntry, WinManagedWindowSpec> {
  friend class nve::os_modules::ManagedWindowManagerBase<
      NveWinWindowManager, WinManagedEntry, WinManagedWindowSpec>;

 public:
  NveWinWindowManager() = default;
  ~NveWinWindowManager();
  NveWinWindowManager(const NveWinWindowManager&) = delete;
  NveWinWindowManager& operator=(const NveWinWindowManager&) = delete;

#if defined(_WIN32)
  NveWinHostWindow* open_window(HINSTANCE instance, const WinManagedWindowSpec& spec,
                                bool show_window = true, bool sync_wm = true);
  NveWinHostWindow* window_for_surface(uint32_t surface_id) noexcept;
  const NveWinHostWindow* window_for_surface(uint32_t surface_id) const noexcept;
  int run_message_loop(nve::desktop_menu::WinDesktopMenuHost* menu = nullptr);
#endif
  NveWinHost* open_headless_window(const WinManagedWindowSpec& spec, bool sync_wm = true);
  NveWinHost* open_headless_controller(uint32_t surface_id, bool sync_wm = true);

  NveWinHost* host_for_surface(uint32_t surface_id) noexcept;
  const NveWinHost* host_for_surface(uint32_t surface_id) const noexcept;
  bool set_bounds(uint32_t surface_id, int x, int y, int width, int height, bool sync_wm = true);
  bool quit_posted() const noexcept { return quit_posted_; }

 private:
  using Entry = WinManagedEntry;

  bool register_entry(const WinManagedWindowSpec& spec, Entry&& entry, bool sync_wm);
  bool apply_managed_bounds(uint32_t sid, int x, int y, int w, int h, bool sync) {
    return set_bounds(sid, x, y, w, h, sync);
  }
  nve::host::HostSession* session_for_entry(Entry& e) noexcept;
  void native_hibernate(Entry& e);
  void native_show(Entry& e);
  void native_focus(Entry& e);
  bool native_set_title(Entry& e, std::string_view title);
  void teardown_closed_ids(const std::vector<uint32_t>& closed_ids, bool notify_closed);

  bool quit_posted_{false};
};

}  // namespace nve::win
