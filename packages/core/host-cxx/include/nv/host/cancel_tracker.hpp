// NV host runtime: `CancelTracker`, the bounded tracker of in-flight and pre-cancelled async
// Direct-FFI requests (`share`, `authenticate`, `requestPermission`, ...). A cancel that races
// ahead of its request leaves a tombstone so the late registration is suppressed.
#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <memory>
#include <mutex>
#include <unordered_map>
#include <unordered_set>

namespace nv::host {

class CancelTracker final {
 public:
  using Flag = std::shared_ptr<std::atomic<bool>>;
  static constexpr size_t kMaxTombstones = 256u;

  /// Registers `request_id` and returns its cancellation flag, or `nullptr` when it was already
  /// cancelled or the host is being destroyed. A duplicate active `request_id` cancels the prior
  /// flag.
  [[nodiscard]] Flag register_or_suppress(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    if (destroyed_ || tombstones_.erase(request_id) > 0u) return nullptr;
    if (auto existing = active_.find(request_id); existing != active_.end()) {
      existing->second->store(true, std::memory_order_release);
    }
    auto flag = std::make_shared<std::atomic<bool>>(false);
    active_[request_id] = flag;
    return flag;
  }

  /// Removes `request_id`'s flag on completion; `true` when its result must be suppressed.
  [[nodiscard]] bool finish_and_check_suppressed(uint64_t request_id, const Flag& flag) {
    std::lock_guard<std::mutex> lock(mu_);
    if (auto it = active_.find(request_id); it != active_.end() && it->second == flag) {
      active_.erase(it);
    }
    return destroyed_ || (flag != nullptr && flag->load(std::memory_order_acquire));
  }

  /// Cancels `request_id`; `true` when it was in flight, otherwise records a bounded tombstone.
  bool cancel(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    if (auto it = active_.find(request_id); it != active_.end()) {
      it->second->store(true, std::memory_order_release);
      active_.erase(it);
      return true;
    }
    if (tombstones_.insert(request_id).second) {
      tombstone_order_.push_back(request_id);
      if (tombstone_order_.size() > kMaxTombstones) {
        tombstones_.erase(tombstone_order_.front());
        tombstone_order_.pop_front();
      }
    }
    return false;
  }

  /// Cancels everything in flight and suppresses every later registration.
  void mark_destroyed() {
    std::lock_guard<std::mutex> lock(mu_);
    destroyed_ = true;
    for (auto& [_, flag] : active_) flag->store(true, std::memory_order_release);
    active_.clear();
    tombstones_.clear();
    tombstone_order_.clear();
  }

 private:
  std::mutex mu_;
  bool destroyed_ = false;
  std::unordered_map<uint64_t, Flag> active_;
  std::unordered_set<uint64_t> tombstones_;
  std::deque<uint64_t> tombstone_order_;
};

/// Lazily initializes `slot` under `mu` and returns a shared reference to the tracker.
[[nodiscard]] inline std::shared_ptr<CancelTracker> ensure_cancel_tracker(
    std::mutex& mu, std::shared_ptr<CancelTracker>& slot) {
  std::lock_guard<std::mutex> lock(mu);
  if (!slot) slot = std::make_shared<CancelTracker>();
  return slot;
}

}  // namespace nv::host
