#pragma once

#include "NveGtkHost.hpp"

#include <nve/host/window_manager.hpp>

#include <gtk/gtk.h>

#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace nve::gtk {

struct GtkWindowSpec {
  uint32_t surface_id{1};
  std::string title{"NVE GTK4 Host Shell"};
  int x{0}, y{0}, width{640}, height{420};
  uint32_t parent_surface_id{0};
  bool modal{false}, cascade_close{false}, borderless_flyout{false};
  bool transient_dismiss{false}, hibernate_on_dismiss{false}, intrinsic_sizing{false};
  uint8_t preferred_edge{0u};
  float min_width{0.0f}, min_height{0.0f}, max_width{0.0f}, max_height{0.0f};
  std::optional<NveWmRect> anchor_rect{};
};

/// Multi-window GTK4 lifecycle manager backed by `nve::host::WindowManagerHost`.
class NveGtkWindowManager {
 public:
  using CloseVetoCallback = std::function<bool(uint32_t)>;
  using WindowClosedCallback = std::function<void(uint32_t)>;
  using AllWindowsClosedCallback = std::function<void()>;
  using FlyoutDismissedCallback = std::function<void(uint32_t)>;

  NveGtkWindowManager() = default;
  ~NveGtkWindowManager();
  NveGtkWindowManager(const NveGtkWindowManager&) = delete;
  NveGtkWindowManager& operator=(const NveGtkWindowManager&) = delete;

  void set_application(GtkApplication* app) noexcept;
  void set_presence(uint8_t presence) noexcept;
  [[nodiscard]] uint8_t effective_presence() const noexcept { return wm_.effective_presence(); }
  [[nodiscard]] bool should_exit_on_last_window_closed() const noexcept { return wm_.should_exit_on_last_window_closed(); }
  [[nodiscard]] bool is_application_held() const noexcept { return app_held_; }
  [[nodiscard]] nve::host::ToggleDebounce& toggle_debounce() noexcept { return toggle_debounce_; }
  [[nodiscard]] nve::host::WindowManagerHost& wm() noexcept { return wm_; }

  NveGtkHost* open_window(const GtkWindowSpec& spec, GtkApplication* app = nullptr, bool present = false);
  NveGtkHost* open_headless_controller(uint32_t surface_id);
  bool hibernate_window(uint32_t surface_id);
  bool show_window(uint32_t surface_id, std::optional<NveWmRect> bounds = std::nullopt);
  bool measure_and_resize_flyout(uint32_t surface_id, NveWmRect work_area);

  GtkWindow* window_for_surface(uint32_t surface_id) const noexcept;
  GtkWidget* root_box_for_surface(uint32_t surface_id) const noexcept;
  NveGtkHost* host_for_surface(uint32_t surface_id) noexcept;
  const NveGtkHost* host_for_surface(uint32_t surface_id) const noexcept;
  const GtkWindowSpec* spec_for_surface(uint32_t surface_id) const noexcept { return nve::host::find_surface_spec(entries_, surface_id); }

  uint32_t active_modal_blocker(uint32_t surface_id) const noexcept { return wm_.active_modal_blocker(surface_id); }
  bool focus_window(uint32_t surface_id);
  bool set_title(uint32_t surface_id, std::string_view title);
  bool set_bounds(uint32_t surface_id, int width, int height);
  bool request_close(uint32_t surface_id);
  bool close_window(uint32_t surface_id);
  void close_all();

  size_t window_count() const noexcept { return entries_.size(); }
  size_t visible_window_count() const noexcept { return wm_.visible_count(); }
  uint32_t focused_surface_id() const noexcept { return wm_.focused_window(); }
  std::vector<uint32_t> active_surface_ids() const { return nve::host::sorted_surface_ids(entries_); }

  void set_should_close_callback(CloseVetoCallback cb) { should_close_ = std::move(cb); }
  void set_on_window_closed_callback(WindowClosedCallback cb) { on_window_closed_ = std::move(cb); }
  void set_on_all_windows_closed_callback(AllWindowsClosedCallback cb) { on_all_closed_ = std::move(cb); }
  void set_on_flyout_dismissed_callback(FlyoutDismissedCallback cb) { on_flyout_dismissed_ = std::move(cb); }

 private:
  struct SignalCtx { NveGtkWindowManager* manager{nullptr}; uint32_t surface_id{0}; };
  struct Entry {
    GtkWindowSpec spec{};
    bool headless_controller{false};
    bool hibernated{false};
    GtkWindow* window{nullptr};
    GtkWidget* root_box{nullptr};
    std::unique_ptr<NveGtkHost> host;
    std::unique_ptr<SignalCtx> signal_ctx;
    gulong close_handler{0}, active_handler{0}, unmap_handler{0};
  };

  static NveWmOpenDesc build_open_desc(const GtkWindowSpec& spec, bool is_first_primary) noexcept;
  static gboolean on_gtk_close_request(GtkWindow* window, gpointer user_data);
  static void on_gtk_active_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_gtk_unmap(GtkWidget* widget, gpointer user_data);
  void update_application_hold() noexcept;
  void teardown_closed_ids(const std::vector<uint32_t>& closed_ids);

  nve::host::WindowManagerHost wm_;
  nve::host::ToggleDebounce toggle_debounce_;
  GtkApplication* app_{nullptr};
  uint8_t presence_{1u};
  bool app_held_{false};
  std::map<uint32_t, Entry> entries_;
  CloseVetoCallback should_close_;
  WindowClosedCallback on_window_closed_;
  AllWindowsClosedCallback on_all_closed_;
  FlyoutDismissedCallback on_flyout_dismissed_;
};

}  // namespace nve::gtk
