// Shared abortable UI-thread dispatch gate for desktop Direct-FFI OS module leaves.
// Signals off-thread callers blocked on UI-thread marshaling to abort cleanly with
// `NVE_MOD_CANCELLED` before `unregister_host_ops()` waits for active leases to drain.
#pragma once

#include <atomic>
#include <condition_variable>
#include <mutex>
#include <thread>

namespace nve::os_modules {

class UiDispatchGate final {
 public:
  explicit UiDispatchGate(std::thread::id ui_thread = std::this_thread::get_id()) noexcept
      : ui_thread_(ui_thread) {}

  UiDispatchGate(const UiDispatchGate&) = delete;
  UiDispatchGate& operator=(const UiDispatchGate&) = delete;

  /// Marks the UI loop as shutting down and wakes every waiting off-thread sync caller.
  void close() noexcept {
    {
      std::lock_guard<std::mutex> lock(mu);
      closed_ = true;
    }
    cv.notify_all();
  }

  /// Re-opens the gate and binds it to `ui_thread` (used on `register_all()`).
  void reopen(std::thread::id ui_thread = std::this_thread::get_id()) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    ui_thread_ = ui_thread;
    closed_ = false;
  }

  [[nodiscard]] bool is_closed() const noexcept {
    std::lock_guard<std::mutex> lock(mu);
    return closed_;
  }

  /// Must be called only while holding `mu`.
  [[nodiscard]] bool is_closed_locked() const noexcept { return closed_; }

  [[nodiscard]] std::thread::id ui_thread_id() const noexcept {
    std::lock_guard<std::mutex> lock(mu);
    return ui_thread_;
  }

  [[nodiscard]] bool is_recorded_ui_thread() const noexcept {
    return std::this_thread::get_id() == ui_thread_id();
  }

  mutable std::mutex mu;
  std::condition_variable cv;

 private:
  std::thread::id ui_thread_;
  bool closed_ = false;
};

}  // namespace nve::os_modules
