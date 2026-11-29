// Helpers shared by the `NveWinHostWindow` translation units (window, messages, UIA).
#pragma once

namespace nve::win::host_window_internal {

/// RAII: sets a re-entrancy flag for one scope and restores its previous value on exit.
class ScopedFlag {
 public:
  explicit ScopedFlag(bool& flag) noexcept : flag_(flag), prev_(flag) { flag_ = true; }
  ~ScopedFlag() noexcept { flag_ = prev_; }
  ScopedFlag(const ScopedFlag&) = delete;
  ScopedFlag& operator=(const ScopedFlag&) = delete;

 private:
  bool& flag_;
  bool prev_;
};

}  // namespace nve::win::host_window_internal
