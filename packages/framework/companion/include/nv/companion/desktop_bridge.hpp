// Portable shared desktop Companion Shell bridge base (URI queue, polling, wake dispatch,
// actions, and isolated Dev Sheet surface lifecycle) inherited by GTK4 and Win32 bridges.
#pragma once

#include <nv/companion/api.h>
#include <nv/companion/session.hpp>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::companion {

/// Selects the initial Companion URI from launch options (`launch_url` takes precedence over
/// `pair_uri`). Returns `std::nullopt` if neither is a valid Companion URI.
[[nodiscard]] inline std::optional<std::string> select_initial_uri(
    std::string_view launch_url, std::string_view pair_uri, bool allow_local_dev = true) {
  const std::string_view trimmed_launch = detail::trim_ascii_ws(launch_url);
  if (!trimmed_launch.empty() && is_routable_uri(trimmed_launch, allow_local_dev)) {
    return std::string(trimmed_launch);
  }
  const std::string_view trimmed_pair = detail::trim_ascii_ws(pair_uri);
  if (!trimmed_pair.empty() && is_routable_uri(trimmed_pair, allow_local_dev)) {
    return std::string(trimmed_pair);
  }
  return std::nullopt;
}

/// Shared non-toolkit core for desktop Companion `Bridge` implementations (GTK4, Win32).
class DesktopBridgeBase {
 public:
  using OpenDevSheetFn = std::function<NvRuntimeHandle()>;
  using VoidFn = std::function<void()>;

  explicit DesktopBridgeBase(bool allow_local_dev) noexcept : allow_local_dev_(allow_local_dev) {}
  ~DesktopBridgeBase() = default;

  DesktopBridgeBase(const DesktopBridgeBase&) = delete;
  DesktopBridgeBase& operator=(const DesktopBridgeBase&) = delete;

  [[nodiscard]] bool initialized() const noexcept { return session_.valid(); }
  [[nodiscard]] bool allow_local_dev() const noexcept { return allow_local_dev_; }
  [[nodiscard]] const std::string& data_root() const noexcept { return data_root_; }
  [[nodiscard]] bool is_guest_active() const noexcept { return session_.is_guest_active(); }
  [[nodiscard]] bool is_dev_sheet_open() const noexcept { return dev_sheet_open_; }
  [[nodiscard]] NvCompanion* raw_handle() const noexcept { return session_.raw(); }

  /// Routes a single Companion URI immediately on the owner thread (`nv_companion_open_url`).
  [[nodiscard]] bool route_uri(std::string_view uri, std::string* out_error = nullptr) {
    if (!session_.valid()) {
      if (out_error != nullptr) *out_error = "Companion bridge not initialized";
      return false;
    }
    const std::string_view trimmed = detail::trim_ascii_ws(uri);
    if (!is_routable_uri(trimmed, allow_local_dev_)) {
      if (out_error != nullptr) *out_error = "unsupported Companion URI scheme";
      return false;
    }
    return session_.open_url(trimmed, out_error);
  }

  /// Thread-safely queues a validated Companion URI for owner-thread delivery in `poll()` and
  /// triggers the registered wake callback.
  [[nodiscard]] bool enqueue_uri(std::string_view uri) {
    const std::string_view trimmed = detail::trim_ascii_ws(uri);
    if (!is_routable_uri(trimmed, allow_local_dev_)) return false;
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      pending_uris_.emplace_back(trimmed);
    }
    VoidFn wake;
    {
      std::lock_guard<std::mutex> lock(wake_mu_);
      wake = wake_fn_;
    }
    if (wake) wake();
    return true;
  }

  /// Number of inbound URIs awaiting owner-thread `poll()`.
  [[nodiscard]] size_t pending_uri_count() const {
    std::lock_guard<std::mutex> lock(pending_mu_);
    return pending_uris_.size();
  }

  /// Drains queued inbound URIs into `nv_companion_open_url` and calls `nv_companion_poll`.
  [[nodiscard]] int32_t poll(std::string* out_error = nullptr) {
    if (!session_.valid()) {
      if (out_error != nullptr) *out_error = "Companion bridge not initialized";
      return NV_RUNTIME_INVALID_ARG;
    }
    std::vector<std::string> queued;
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      queued.swap(pending_uris_);
    }
    int32_t handled = 0;
    std::string first_error;
    for (const auto& uri : queued) {
      std::string err;
      if (route_uri(uri, &err)) {
        ++handled;
      } else if (first_error.empty()) {
        first_error = std::move(err);
      }
    }
    std::string poll_err;
    const int32_t polled = session_.poll(&poll_err);
    if (polled < 0) {
      if (out_error != nullptr) *out_error = !poll_err.empty() ? poll_err : first_error;
      return polled;
    }
    if (!first_error.empty() && out_error != nullptr) *out_error = first_error;
    return handled + polled;
  }

  /// Executes a `CompanionAction` (`DevSheet`, `Reload`, `ReturnHome`).
  [[nodiscard]] bool handle_action(CompanionAction action, std::string* out_error = nullptr) {
    switch (action) {
      case CompanionAction::DevSheet:
        return toggle_dev_sheet(out_error);
      case CompanionAction::Reload:
        return session_.valid() ? session_.reload(out_error) : false;
      case CompanionAction::ReturnHome:
        return session_.valid() ? session_.go_home(out_error) : false;
    }
    return false;
  }

  /// Attaches or detaches a host-owned Dev Sheet `SurfaceRuntime` handle directly.
  [[nodiscard]] bool attach_dev_sheet_runtime(
      NvRuntimeHandle dev_sheet_runtime, std::string* out_error = nullptr) {
    if (!session_.valid()) {
      if (out_error != nullptr) *out_error = "Companion bridge not initialized";
      return false;
    }
    if (!session_.attach_dev_sheet(dev_sheet_runtime, out_error)) return false;
    dev_sheet_open_ = (dev_sheet_runtime != nullptr);
    return true;
  }

  [[nodiscard]] bool detach_dev_sheet_runtime(std::string* out_error = nullptr) {
    dev_sheet_open_ = false;
    if (!session_.valid()) return true;
    return session_.detach_dev_sheet(out_error);
  }

  /// Registers host window callbacks for creating, closing, and focusing the Dev Sheet window.
  void set_dev_sheet_factory(OpenDevSheetFn open_fn, VoidFn close_fn, VoidFn focus_fn = {}) {
    open_dev_sheet_fn_ = std::move(open_fn);
    close_dev_sheet_fn_ = std::move(close_fn);
    focus_dev_sheet_fn_ = std::move(focus_fn);
  }

  /// Registers a thread-safe callback invoked when an inbound URI or session event wakes.
  void set_wake_callback(VoidFn wake_fn) {
    const bool has_cb = static_cast<bool>(wake_fn);
    {
      std::lock_guard<std::mutex> lock(wake_mu_);
      wake_fn_ = std::move(wake_fn);
    }
    if (session_.valid()) {
      session_.set_wake_callback(
          has_cb ? &DesktopBridgeBase::on_session_wake : nullptr, has_cb ? this : nullptr);
    }
  }

  /// Opens (or focuses if already open) the host-owned Dev Sheet surface.
  [[nodiscard]] bool open_dev_sheet(std::string* out_error = nullptr) {
    if (!session_.valid()) {
      if (out_error != nullptr) *out_error = "Companion bridge not initialized";
      return false;
    }
    if (dev_sheet_open_) {
      if (focus_dev_sheet_fn_) focus_dev_sheet_fn_();
      return true;
    }
    if (!open_dev_sheet_fn_) {
      if (out_error != nullptr) *out_error = "no Dev Sheet window factory registered";
      return false;
    }
    NvRuntimeHandle handle = open_dev_sheet_fn_();
    if (handle == nullptr) {
      if (out_error != nullptr) *out_error = "failed to create Dev Sheet surface";
      return false;
    }
    if (!attach_dev_sheet_runtime(handle, out_error)) {
      if (close_dev_sheet_fn_) close_dev_sheet_fn_();
      return false;
    }
    return true;
  }

  /// Closes and detaches the host-owned Dev Sheet surface.
  void close_dev_sheet() {
    const bool was_open = dev_sheet_open_;
    dev_sheet_open_ = false;
    if (session_.valid()) (void)session_.detach_dev_sheet();
    if (was_open && close_dev_sheet_fn_) close_dev_sheet_fn_();
  }

  /// Toggles the Dev Sheet window open/closed.
  [[nodiscard]] bool toggle_dev_sheet(std::string* out_error = nullptr) {
    if (dev_sheet_open_) {
      close_dev_sheet();
      return true;
    }
    return open_dev_sheet(out_error);
  }

 protected:
  static void on_session_wake(void* user_data) noexcept {
    auto* self = static_cast<DesktopBridgeBase*>(user_data);
    if (self == nullptr) return;
    VoidFn wake;
    {
      std::lock_guard<std::mutex> lock(self->wake_mu_);
      wake = self->wake_fn_;
    }
    if (wake) wake();
  }

  bool allow_local_dev_ = false;
  std::string data_root_;
  Session session_;
  bool dev_sheet_open_ = false;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);

  mutable std::mutex pending_mu_;
  std::vector<std::string> pending_uris_;

  mutable std::mutex wake_mu_;
  VoidFn wake_fn_;

  OpenDevSheetFn open_dev_sheet_fn_;
  VoidFn close_dev_sheet_fn_;
  VoidFn focus_dev_sheet_fn_;
};

}  // namespace nv::companion
