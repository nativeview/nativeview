#pragma once

#include <nv/windows/host.hpp>
#if defined(_WIN32)
#include <nv/windows/host_window.hpp>
#endif

#include <nv/host/managed_window_ops.hpp>

#include <cstdint>
#include <functional>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace nv::win {

using WinManagedWindowSpec = nv::host::ManagedWindowSpec<std::string>;

struct WinManagedEntry {
  WinManagedWindowSpec spec{};
  bool headless_controller{false};
  bool hibernated{false};
  std::unique_ptr<NvWinHost> headless_host;
#if defined(_WIN32)
  std::unique_ptr<NvWinHostWindow> window;
#endif
};

/// Multi-window Win32 + portable lifecycle manager backed by a single `nv::host::WindowManagerHost`.
class NvWinWindowManager
    : public nv::host::ManagedWindowManagerBase<
          NvWinWindowManager, WinManagedEntry, WinManagedWindowSpec> {
  friend class nv::host::ManagedWindowManagerBase<
      NvWinWindowManager, WinManagedEntry, WinManagedWindowSpec>;

 public:
  NvWinWindowManager() = default;
  ~NvWinWindowManager();
  NvWinWindowManager(const NvWinWindowManager&) = delete;
  NvWinWindowManager& operator=(const NvWinWindowManager&) = delete;

  using HostInitializer = std::function<void(NvWinHost&)>;
  /// Optional callback invoked on every `NvWinHost` right after creation (e.g. registering component plugins).
  void set_host_initializer(HostInitializer init) { host_initializer_ = std::move(init); }

#if defined(_WIN32)
  void set_window_hooks(WinWindowHooks hooks) { window_hooks_ = std::move(hooks); }
  NvWinHostWindow* open_window(HINSTANCE instance, const WinManagedWindowSpec& spec,
                                bool show_window = true, bool sync_wm = true);
  NvWinHostWindow* window_for_surface(uint32_t surface_id) noexcept;
  const NvWinHostWindow* window_for_surface(uint32_t surface_id) const noexcept;
  int run_message_loop(WinMessageTranslator translator = {});
#endif
  NvWinHost* open_headless_window(const WinManagedWindowSpec& spec, bool sync_wm = true);
  NvWinHost* open_headless_controller(uint32_t surface_id, bool sync_wm = true);

  NvWinHost* host_for_surface(uint32_t surface_id) noexcept;
  const NvWinHost* host_for_surface(uint32_t surface_id) const noexcept;
  bool set_bounds(uint32_t surface_id, int x, int y, int width, int height, bool sync_wm = true);
  bool quit_posted() const noexcept { return quit_posted_; }

 private:
  using Entry = WinManagedEntry;

  bool register_entry(const WinManagedWindowSpec& spec, Entry&& entry, bool sync_wm);
  bool apply_managed_bounds(uint32_t sid, int x, int y, int w, int h, bool sync) {
    return set_bounds(sid, x, y, w, h, sync);
  }
  nv::host::HostSession* session_for_entry(Entry& e) noexcept;
  void native_hibernate(Entry& e);
  void native_show(Entry& e);
  void native_focus(Entry& e);
  bool native_set_title(Entry& e, std::string_view title);
  void teardown_closed_ids(const std::vector<uint32_t>& closed_ids, bool notify_closed);

#if defined(_WIN32)
  WinWindowHooks window_hooks_{};
#endif
  HostInitializer host_initializer_;
  bool quit_posted_{false};
};

}  // namespace nv::win
