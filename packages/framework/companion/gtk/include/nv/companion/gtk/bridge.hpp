// Linux GTK4 Companion Shell bridge over `nv/companion/api.h`.
//
// XDG data/cache path resolution, canonical URI routing, action dispatch, and `NvCompanion`
// lifecycle compile portably on every OS. GTK4 `GApplication` actions (`<Control><Shift>k`),
// `GMenu` menu bar, `GApplication::open` URI forwarding, GLib poll timer, and secondary
// `GtkWindow` Dev Sheet dialog compile when `NV_COMPANION_WITH_GTK4` (full GTK shell) or
// `NV_COMPANION_WITH_GTK4_ACTIONS` (GTK4 actions/menu tests without backend_gtk) is defined.
#pragma once

#include <nv/companion/api.h>
#include <nv/companion/session.hpp>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#if defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)
#include <gtk/gtk.h>
#endif

#if defined(NV_COMPANION_WITH_GTK4)
#include <nv/gtk/host.hpp>
#include <nv/gtk/window_manager.hpp>
#include <nv/host/launch_options.hpp>
#endif

namespace nv::companion::gtk {

/// Canonical GTK4 / FreeDesktop application ID for the Companion Shell.
inline constexpr const char* kAppId = "org.nativeview.companion";

/// GTK `GApplication` action names (registered under `app.<name>`).
inline constexpr const char* kActionDevSheet = "companion-dev-sheet";
inline constexpr const char* kActionReload = "companion-reload";
inline constexpr const char* kActionReturnHome = "companion-home";

/// GTK4 accelerator string for opening/toggling the host-isolated Dev Sheet (`Ctrl+Shift+K`).
inline constexpr const char* kDevSheetAccel = "<Control><Shift>k";

/// Reserved secondary surface ID for the host-owned Dev Sheet `GtkWindow` dialog.
inline constexpr uint32_t kDevSheetSurfaceId = 0x7F000001u;

/// Configuration for `nv::companion::gtk::Bridge`.
struct BridgeConfig {
  std::string data_root_override;
  std::optional<bool> allow_local_dev;
  int dev_sheet_width = 440;
  int dev_sheet_height = 680;
  uint32_t poll_interval_ms = 50u;
};

/// Resolves the Linux XDG data root (`$XDG_DATA_HOME/nativeview-companion`, falling back to
/// `$HOME/.local/share/nativeview-companion`, or `$NV_COMPANION_DATA_ROOT` when set and no
/// overrides are supplied).
[[nodiscard]] std::string resolve_data_root(
    std::string_view xdg_data_home_override = {},
    std::string_view home_override = {});

/// Resolves the Linux XDG cache directory (`$XDG_CACHE_HOME/nativeview-companion`, falling back
/// to `$HOME/.cache/nativeview-companion`).
[[nodiscard]] std::string resolve_cache_root(
    std::string_view xdg_cache_home_override = {},
    std::string_view home_override = {});

/// Maps a GTK `GApplication` action name (`kAction*`, with or without `"app."` prefix) to a
/// `CompanionAction`.
[[nodiscard]] std::optional<CompanionAction> action_for_name(
    std::string_view action_name) noexcept;

/// Selects the initial Companion URI from launch options (`launch_url` takes precedence over
/// `pair_uri`). Returns `std::nullopt` if neither is a valid Companion URI.
[[nodiscard]] std::optional<std::string> select_initial_uri(
    std::string_view launch_url, std::string_view pair_uri, bool allow_local_dev = true);

/// GTK4 Companion Shell bridge coordinating `NvCompanion`, `GApplication::open` URI routing,
/// `<Control><Shift>k` + menu bar actions, GLib polling, and the isolated Dev Sheet dialog.
class Bridge {
 public:
  using OpenDevSheetFn = std::function<NvRuntimeHandle()>;
  using VoidFn = std::function<void()>;

  explicit Bridge(BridgeConfig config = {});
  ~Bridge() noexcept;

  Bridge(const Bridge&) = delete;
  Bridge& operator=(const Bridge&) = delete;

  /// Creates the underlying `NvCompanion` handle and binds `primary_runtime`.
  [[nodiscard]] bool initialize(
      NvRuntimeHandle primary_runtime, std::string* out_error = nullptr);

  /// Detaches the Dev Sheet, removes GTK actions/timers, and frees `NvCompanion`.
  void shutdown() noexcept;

  [[nodiscard]] bool initialized() const noexcept { return session_.valid(); }
  [[nodiscard]] bool allow_local_dev() const noexcept { return allow_local_dev_; }
  [[nodiscard]] const std::string& data_root() const noexcept { return data_root_; }
  [[nodiscard]] bool is_guest_active() const noexcept { return session_.is_guest_active(); }
  [[nodiscard]] bool is_dev_sheet_open() const noexcept { return dev_sheet_open_; }
  [[nodiscard]] NvCompanion* raw_handle() const noexcept { return session_.raw(); }

  /// Routes a single Companion URI immediately on the owner thread (`nv_companion_open_url`).
  [[nodiscard]] bool route_uri(std::string_view uri, std::string* out_error = nullptr);

  /// Routes every routable URI in `uris` (or enqueues them if called before `initialize`).
  /// Returns the number of URIs routed or enqueued.
  [[nodiscard]] size_t route_or_enqueue_uris(
      std::span<const std::string_view> uris, std::string* out_error = nullptr);

  /// Thread-safely queues a validated Companion URI for owner-thread delivery in `poll()`.
  [[nodiscard]] bool enqueue_uri(std::string_view uri);

  /// Number of inbound URIs awaiting owner-thread `poll()`.
  [[nodiscard]] size_t pending_uri_count() const;

  /// Drains queued inbound URIs into `nv_companion_open_url` and calls `nv_companion_poll`.
  [[nodiscard]] int32_t poll(std::string* out_error = nullptr);

  /// Executes a `CompanionAction` (`DevSheet`, `Reload`, `ReturnHome`).
  [[nodiscard]] bool handle_action(CompanionAction action, std::string* out_error = nullptr);

  /// Dispatches a GTK action name (`kActionDevSheet`, `kActionReload`, `kActionReturnHome`).
  [[nodiscard]] bool handle_action_name(
      std::string_view action_name, std::string* out_error = nullptr);

  /// Attaches or detaches a host-owned Dev Sheet `SurfaceRuntime` handle directly.
  [[nodiscard]] bool attach_dev_sheet_runtime(
      NvRuntimeHandle dev_sheet_runtime, std::string* out_error = nullptr);
  [[nodiscard]] bool detach_dev_sheet_runtime(std::string* out_error = nullptr);

  /// Registers host window callbacks for creating, closing, and focusing the Dev Sheet window.
  void set_dev_sheet_factory(
      OpenDevSheetFn open_fn, VoidFn close_fn, VoidFn focus_fn = {});

  /// Registers a thread-safe callback invoked when an inbound URI is enqueued.
  void set_wake_callback(VoidFn wake_fn);

  /// Opens (or focuses if already open) the host-owned Dev Sheet dialog.
  [[nodiscard]] bool open_dev_sheet(std::string* out_error = nullptr);
  /// Closes and detaches the host-owned Dev Sheet dialog.
  void close_dev_sheet();
  /// Toggles the Dev Sheet dialog open/closed.
  [[nodiscard]] bool toggle_dev_sheet(std::string* out_error = nullptr);

  /// Notifies the bridge that GTK closed the Dev Sheet dialog externally.
  void notify_dev_sheet_closed() noexcept;

#if defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)
  /// Routes `GApplication::open` `GFile**` URIs (`nv://open`, `nv://pair`, `nv://home`,
  /// `https://`) directly into `nv_companion_open_url` (or queues them if pre-activate).
  void handle_gapplication_open(GFile** files, gint n_files);

  /// Registers `GSimpleAction`s, `<Control><Shift>k` accelerator, and `Companion` `GMenu`
  /// on `app` (and prepends a `GtkPopoverMenuBar` onto `root_box` when non-null).
  void install_menu_and_actions(GtkApplication* app, GtkWidget* root_box = nullptr);

  [[nodiscard]] GMenuModel* companion_menu_model() const noexcept { return menu_model_; }
#endif

#if defined(NV_COMPANION_WITH_GTK4)
  /// Full GTK4 shell wiring: initializes `NvCompanion`, installs actions/accelerator/menu bar,
  /// installs the GLib poll timer, configures the secondary `GtkWindow` Dev Sheet dialog factory,
  /// and drains any initial or `GApplication::open` URIs.
  [[nodiscard]] bool attach_to_shell(
      GtkApplication* app,
      nv::gtk::NvGtkWindowManager& wm,
      nv::gtk::NvGtkHost& primary_host,
      const nv::host::LaunchOptions& opts);
#endif

 private:
  BridgeConfig config_;
  bool allow_local_dev_ = false;
  std::string data_root_;
  Session session_;
  bool dev_sheet_open_ = false;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);

  mutable std::mutex pending_mu_;
  std::vector<std::string> pending_uris_;

  mutable std::mutex wake_mu_;
  VoidFn wake_fn_;

  static void on_session_wake(void* user_data) noexcept;

  OpenDevSheetFn open_dev_sheet_fn_;
  VoidFn close_dev_sheet_fn_;
  VoidFn focus_dev_sheet_fn_;

#if defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)
  static void on_action_dev_sheet(GSimpleAction* action, GVariant* param, gpointer user_data);
  static void on_action_reload(GSimpleAction* action, GVariant* param, gpointer user_data);
  static void on_action_return_home(GSimpleAction* action, GVariant* param, gpointer user_data);
  static gboolean on_poll_timeout(gpointer user_data);
  void remove_menu_bar_widget() noexcept;

  GWeakRef app_ref_{};
  bool has_app_ref_ = false;
  GMenuModel* menu_model_ = nullptr;
  GWeakRef menu_bar_ref_{};
  bool has_menu_bar_ref_ = false;
  guint poll_timer_id_ = 0u;
#endif

#if defined(NV_COMPANION_WITH_GTK4)
  static void on_dev_sheet_destroy(GtkWidget* widget, gpointer user_data);
  [[nodiscard]] nv::gtk::NvGtkHost* primary_host() noexcept;

  nv::gtk::NvGtkWindowManager* wm_ = nullptr;
#endif
};

}  // namespace nv::companion::gtk
