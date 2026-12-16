// Windows Win32/Direct2D Companion Shell bridge over `nv/companion/api.h`.
//
// Core path resolution, URI routing, `WM_COPYDATA` payload validation, accelerator/menu command
// dispatch, and `NvCompanion` lifecycle run portably on every OS (so host C++20 unit tests
// exercise them without Win32). Win32 windowing (`HWND_MESSAGE` poll loop, `HACCEL`, `HMENU`,
// single-instance `WM_COPYDATA` IPC listener/forwarder, and secondary tool-window Dev Sheet)
// compiles when `NV_COMPANION_WITH_WIN32` is defined (full Windows shell build).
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

#if defined(NV_COMPANION_WITH_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <nv/desktop_menu/windows/host.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/linking/windows/ipc.hpp>
#include <nv/windows/host_window.hpp>
#include <nv/windows/window_manager.hpp>
#endif

namespace nv::companion::windows {

/// `COPYDATASTRUCT.dwData` magic (`'NVLK'`) shared with `packages/modules/linking/windows`.
inline constexpr uintptr_t kCopyDataMagic = 0x4E564C4Bu;

/// Private Win32 menu / accelerator command IDs (high non-colliding range).
inline constexpr uint16_t kCmdDevSheet = 0xD401u;
inline constexpr uint16_t kCmdReload = 0xD402u;
inline constexpr uint16_t kCmdReturnHome = 0xD403u;

/// Reserved secondary surface ID for the host-owned Dev Sheet tool window.
inline constexpr uint32_t kDevSheetSurfaceId = 0x7F000001u;

/// Win32 message posted to the bridge's `HWND_MESSAGE` poll window on wake/URI arrival.
inline constexpr uint32_t kWmPoll = 0x8000u + 0x520u;

/// Configuration for `nv::companion::windows::Bridge`.
struct BridgeConfig {
  std::string data_root_override;
  std::string ipc_channel = "NativeView.Companion.Ipc";
  std::optional<bool> allow_local_dev;
  int dev_sheet_width = 440;
  int dev_sheet_height = 680;
  uint32_t poll_interval_ms = 50u;
};

/// Resolves the Windows Companion data root (`%LOCALAPPDATA%\NativeViewCompanion`, falling back
/// to `%USERPROFILE%\AppData\Local\NativeViewCompanion`, or `%NV_COMPANION_DATA_ROOT%` when set
/// and no overrides are supplied).
[[nodiscard]] std::string resolve_data_root(
    std::string_view local_app_data_override = {},
    std::string_view user_profile_override = {});

/// Resolves the Windows Companion cache directory (`<data_root>\cache`).
[[nodiscard]] std::string resolve_cache_root(std::string_view data_root);

/// Validates a `WM_COPYDATA` payload (`kCopyDataMagic` + trimmed UTF-8 Companion URI, stripping
/// an optional trailing NUL byte). Portable so unit tests verify the exact wire contract.
[[nodiscard]] std::optional<std::string> decode_copydata_uri(
    uintptr_t dw_data, std::span<const uint8_t> payload, bool allow_local_dev = true);

/// Selects the initial Companion URI from launch options (`launch_url` takes precedence over
/// `pair_uri`). Returns `std::nullopt` if neither is a valid Companion URI.
[[nodiscard]] std::optional<std::string> select_initial_uri(
    std::string_view launch_url, std::string_view pair_uri, bool allow_local_dev = true);

/// Scans CLI arguments for the first Companion-routable URI (`nv://open`, `nv://pair`,
/// `nv://home`, `https://`, or `http://` when `allow_local_dev` is true).
[[nodiscard]] std::optional<std::string> extract_cli_uri(
    std::span<const std::string_view> args, bool allow_local_dev = true);

/// Returns true when the keystroke matches the Companion Dev Sheet shortcut (`Ctrl+Shift+K`).
[[nodiscard]] bool is_dev_sheet_shortcut(
    uint32_t vk_code, bool ctrl, bool shift, bool alt) noexcept;

/// Maps a Win32 menu / accelerator command ID (`kCmd*`) to a `CompanionAction`.
[[nodiscard]] std::optional<CompanionAction> action_for_command(uint16_t cmd_id) noexcept;

/// Win32 Companion Shell bridge coordinating `NvCompanion`, URI/IPC routing, `Ctrl+Shift+K` +
/// `Companion` menu actions, polling, and the isolated Dev Sheet window.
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

  /// Detaches the Dev Sheet, stops IPC/timers, destroys native handles, and frees `NvCompanion`.
  void shutdown() noexcept;

  [[nodiscard]] bool initialized() const noexcept { return session_.valid(); }
  [[nodiscard]] bool allow_local_dev() const noexcept { return allow_local_dev_; }
  [[nodiscard]] const std::string& data_root() const noexcept { return data_root_; }
  [[nodiscard]] bool is_guest_active() const noexcept { return session_.is_guest_active(); }
  [[nodiscard]] bool is_dev_sheet_open() const noexcept { return dev_sheet_open_; }
  [[nodiscard]] NvCompanion* raw_handle() const noexcept { return session_.raw(); }

  /// Routes a single Companion URI immediately on the owner thread (`nv_companion_open_url`).
  [[nodiscard]] bool route_uri(std::string_view uri, std::string* out_error = nullptr);

  /// Extracts the first routable Companion URI from `args` and routes it on the owner thread.
  /// Returns `false` if no routable URI was present or if routing failed.
  [[nodiscard]] bool route_cli_args(
      std::span<const std::string_view> args, std::string* out_error = nullptr);

  /// Thread-safely queues a validated Companion URI for owner-thread delivery in `poll()` and
  /// triggers the registered wake callback.
  [[nodiscard]] bool enqueue_uri(std::string_view uri);

  /// Decodes a `WM_COPYDATA` payload and enqueues it for owner-thread delivery in `poll()`.
  [[nodiscard]] bool handle_copydata_payload(
      uintptr_t dw_data, std::span<const uint8_t> payload);

  /// Number of inbound URIs awaiting owner-thread `poll()`.
  [[nodiscard]] size_t pending_uri_count() const;

  /// Drains queued inbound URIs into `nv_companion_open_url` and calls `nv_companion_poll`.
  /// Returns the total number of routed URIs + executed UI commands (>= 0), or `< 0` on error.
  [[nodiscard]] int32_t poll(std::string* out_error = nullptr);

  /// Executes a `CompanionAction` (`DevSheet`, `Reload`, `ReturnHome`).
  [[nodiscard]] bool handle_action(CompanionAction action, std::string* out_error = nullptr);

  /// Dispatches a Win32 `WM_COMMAND` / `HACCEL` ID (`kCmdDevSheet`, `kCmdReload`, `kCmdReturnHome`).
  [[nodiscard]] bool handle_command(uint16_t cmd_id, std::string* out_error = nullptr);

  /// Attaches or detaches a host-owned Dev Sheet `SurfaceRuntime` handle directly.
  [[nodiscard]] bool attach_dev_sheet_runtime(
      NvRuntimeHandle dev_sheet_runtime, std::string* out_error = nullptr);
  [[nodiscard]] bool detach_dev_sheet_runtime(std::string* out_error = nullptr);

  /// Registers host window callbacks for creating, closing, and focusing the Dev Sheet window.
  void set_dev_sheet_factory(
      OpenDevSheetFn open_fn, VoidFn close_fn, VoidFn focus_fn = {});

  /// Registers a thread-safe callback invoked when background IPC enqueues an inbound URI.
  void set_wake_callback(VoidFn wake_fn);

  /// Opens (or focuses if already open) the host-owned Dev Sheet surface.
  [[nodiscard]] bool open_dev_sheet(std::string* out_error = nullptr);
  /// Closes and detaches the host-owned Dev Sheet surface.
  void close_dev_sheet();
  /// Toggles the Dev Sheet window open/closed.
  [[nodiscard]] bool toggle_dev_sheet(std::string* out_error = nullptr);

  /// Notifies the bridge that the host closed the Dev Sheet window externally.
  void notify_dev_sheet_closed() noexcept;

#if defined(NV_COMPANION_WITH_WIN32)
  /// If another Companion instance owns `channel` and `opts` carries a routable URI, forwards
  /// it via `WM_COPYDATA` and returns `true` so the caller can exit cleanly.
  [[nodiscard]] static bool try_forward_launch_options(
      const nv::host::LaunchOptions& opts,
      std::string_view channel = "NativeView.Companion.Ipc");

  /// Full Win32 shell wiring: initializes `NvCompanion`, installs the `WM_COPYDATA` listener,
  /// installs the `Companion` menu bar + `Ctrl+Shift+K` accelerator + poll window, configures
  /// the secondary Dev Sheet tool window factory, and routes any initial CLI URI.
  [[nodiscard]] bool attach_to_shell(
      HINSTANCE hinst,
      nv::win::NvWinWindowManager& wm,
      nv::win::NvWinHostWindow* primary_window,
      nv::win::NvWinHost& primary_host,
      const nv::host::LaunchOptions& opts,
      nv::desktop_menu::WinDesktopMenuHost& desktop_menu);

  /// Wraps a `WinMessageTranslator` so `Ctrl+Shift+K` is intercepted before child-window dispatch.
  [[nodiscard]] nv::win::WinMessageTranslator wrap_message_translator(
      nv::win::WinMessageTranslator inner);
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

#if defined(NV_COMPANION_WITH_WIN32)
  static LRESULT CALLBACK poll_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);
  void install_companion_menu(HWND hwnd);
  void install_window_message_hook(
      nv::win::NvWinHostWindow& win, nv::desktop_menu::WinDesktopMenuHost& desktop_menu);
  [[nodiscard]] nv::win::NvWinHost* primary_host() noexcept;
  [[nodiscard]] HWND primary_hwnd() noexcept;

  HINSTANCE hinst_ = nullptr;
  nv::win::NvWinWindowManager* wm_ = nullptr;
  HWND poll_hwnd_ = nullptr;
  std::atomic<HWND> wake_hwnd_{nullptr};
  HACCEL accel_ = nullptr;
  nv::linking_win::InboundUrlListener ipc_listener_;
#endif
};

}  // namespace nv::companion::windows
