#pragma once

#include "NveWinHost.hpp"
#if defined(_WIN32)
#include "NveWinHostWindow.hpp"
#endif

#include <nve/host/window_manager.hpp>

#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace nve::desktop_menu {
class WinDesktopMenuHost;
}

namespace nve::win {

struct WinManagedWindowSpec {
  uint32_t surface_id{1};
  std::string title{"NVE Windows Host Shell"};
  int x{0}, y{0}, width{640}, height{420};
  uint32_t parent_surface_id{0};
  bool modal{false}, always_on_top{false}, cascade_close{false};
  bool borderless_flyout{false}, tool_window{false}, transient_dismiss{false};
  bool hibernate_on_dismiss{false}, intrinsic_sizing{false};
  uint8_t material{0u};
  float min_width{0.0f}, min_height{0.0f}, max_width{0.0f}, max_height{0.0f};
  std::optional<NveWmRect> anchor_rect{};
};

/// Multi-window Win32 + portable lifecycle manager backed by `nve::host::WindowManagerHost`.
class NveWinWindowManager {
 public:
  using CloseVetoCallback = std::function<bool(uint32_t)>;
  using WindowClosedCallback = std::function<void(uint32_t)>;
  using AllWindowsClosedCallback = std::function<void()>;
  using FlyoutDismissedCallback = std::function<void(uint32_t)>;

  NveWinWindowManager() = default;
  ~NveWinWindowManager();
  NveWinWindowManager(const NveWinWindowManager&) = delete;
  NveWinWindowManager& operator=(const NveWinWindowManager&) = delete;

#if defined(_WIN32)
  NveWinHostWindow* open_window(HINSTANCE instance, const WinManagedWindowSpec& spec, bool show_window = true);
  NveWinHostWindow* window_for_surface(uint32_t surface_id) noexcept;
  const NveWinHostWindow* window_for_surface(uint32_t surface_id) const noexcept;
  int run_message_loop(nve::desktop_menu::WinDesktopMenuHost* menu = nullptr);
#endif
  NveWinHost* open_headless_window(const WinManagedWindowSpec& spec);
  NveWinHost* open_headless_controller(uint32_t surface_id);
  bool hibernate_window(uint32_t surface_id);
  bool show_window(uint32_t surface_id, std::optional<NveWmRect> bounds = std::nullopt);
  bool measure_and_resize_flyout(uint32_t surface_id, NveWmRect work_area);

  void set_presence(uint8_t presence) noexcept { (void)wm_.set_presence(presence); }
  [[nodiscard]] uint8_t effective_presence() const noexcept { return wm_.effective_presence(); }
  [[nodiscard]] bool should_exit_on_last_window_closed() const noexcept { return wm_.should_exit_on_last_window_closed(); }
  [[nodiscard]] nve::host::ToggleDebounce& toggle_debounce() noexcept { return toggle_debounce_; }
  [[nodiscard]] nve::host::WindowManagerHost& wm() noexcept { return wm_; }

  NveWinHost* host_for_surface(uint32_t surface_id) noexcept;
  const NveWinHost* host_for_surface(uint32_t surface_id) const noexcept;
  const WinManagedWindowSpec* spec_for_surface(uint32_t surface_id) const noexcept { return nve::host::find_surface_spec(entries_, surface_id); }

  uint32_t active_modal_blocker(uint32_t surface_id) const noexcept { return wm_.active_modal_blocker(surface_id); }
  bool focus_window(uint32_t surface_id);
  bool set_title(uint32_t surface_id, std::string_view title);
  bool set_bounds(uint32_t surface_id, int x, int y, int width, int height);
  bool request_close(uint32_t surface_id);
  bool close_window(uint32_t surface_id);
  void close_all();

  size_t window_count() const noexcept { return entries_.size(); }
  size_t visible_window_count() const noexcept { return wm_.visible_count(); }
  uint32_t focused_surface_id() const noexcept { return wm_.focused_window(); }
  bool quit_posted() const noexcept { return quit_posted_; }
  std::vector<uint32_t> active_surface_ids() const { return nve::host::sorted_surface_ids(entries_); }

  void set_should_close_callback(CloseVetoCallback cb) { should_close_ = std::move(cb); }
  void set_on_window_closed_callback(WindowClosedCallback cb) { on_window_closed_ = std::move(cb); }
  void set_on_all_windows_closed_callback(AllWindowsClosedCallback cb) { on_all_closed_ = std::move(cb); }
  void set_on_flyout_dismissed_callback(FlyoutDismissedCallback cb) { on_flyout_dismissed_ = std::move(cb); }

 private:
  struct Entry {
    WinManagedWindowSpec spec{};
    bool headless_controller{false};
    bool hibernated{false};
    std::unique_ptr<NveWinHost> headless_host;
#if defined(_WIN32)
    std::unique_ptr<NveWinHostWindow> window;
#endif
  };

  static NveWmOpenDesc build_open_desc(const WinManagedWindowSpec& spec, bool is_first_primary) noexcept;
  bool register_entry(const WinManagedWindowSpec& spec, Entry&& entry);
  void teardown_closed_ids(const std::vector<uint32_t>& closed_ids);

  nve::host::WindowManagerHost wm_;
  nve::host::ToggleDebounce toggle_debounce_;
  std::map<uint32_t, Entry> entries_;
  bool quit_posted_{false};
  CloseVetoCallback should_close_;
  WindowClosedCallback on_window_closed_;
  AllWindowsClosedCallback on_all_closed_;
  FlyoutDismissedCallback on_flyout_dismissed_;
};

}  // namespace nve::win
