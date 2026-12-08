#pragma once

#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>
#include <nv/web_auth/nv_web_auth_policy.generated.h>
#include <nv/web_auth/validation.h>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>

namespace nv::web_auth_detail {

inline void throw_if_status_error(int32_t rc, const char* context) {
  if (rc != NV_MOD_OK) {
    throw nv::host::DirectError(rc, context);
  }
}

[[nodiscard]] inline const uint8_t* bytes_or_null(std::string_view s) noexcept {
  return s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data());
}

[[nodiscard]] inline bool validate_request(const nv::hybrid::WebAuthRequest& req) noexcept {
  return nv_web_auth_validate_request(
             bytes_or_null(req.url), req.url.size(), bytes_or_null(req.callbackScheme),
             req.callbackScheme.size()) != 0;
}

/// Bounded cancellation tracker for in-flight and pre-cancelled `authenticate` calls.
class AuthCancelTracker final {
 public:
  static constexpr size_t kMaxTombstones = 256u;

  [[nodiscard]] std::shared_ptr<std::atomic<bool>> register_or_suppress(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    if (destroyed_) return nullptr;
    if (tombstones_.erase(request_id) > 0u) return nullptr;
    if (auto existing = active_.find(request_id); existing != active_.end()) {
      existing->second->store(true, std::memory_order_release);
    }
    auto flag = std::make_shared<std::atomic<bool>>(false);
    active_[request_id] = flag;
    return flag;
  }

  [[nodiscard]] bool finish_and_check_suppressed(uint64_t request_id,
                                                 const std::shared_ptr<std::atomic<bool>>& flag) {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = active_.find(request_id);
    if (it != active_.end() && it->second == flag) {
      active_.erase(it);
    }
    return destroyed_ || (flag != nullptr && flag->load(std::memory_order_acquire));
  }

  /// Marks `request_id` cancelled and returns `true` if it was actively in-flight.
  bool cancel(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = active_.find(request_id);
    if (it != active_.end()) {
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

  void mark_destroyed() {
    std::lock_guard<std::mutex> lock(mu_);
    destroyed_ = true;
    for (auto& [_, flag] : active_) {
      flag->store(true, std::memory_order_release);
    }
    active_.clear();
    tombstones_.clear();
    tombstone_order_.clear();
  }

 private:
  std::mutex mu_;
  bool destroyed_ = false;
  std::unordered_map<uint64_t, std::shared_ptr<std::atomic<bool>>> active_;
  std::unordered_set<uint64_t> tombstones_;
  std::deque<uint64_t> tombstone_order_;
};

}  // namespace nv::web_auth_detail
