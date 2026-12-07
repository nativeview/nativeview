#pragma once

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/nv_notifications_policy.generated.h>

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::notifications_detail {

inline void throw_if_status_error(int32_t rc, const char* context) {
  if (rc != NV_MOD_OK) {
    throw nv::host::DirectError(rc, context);
  }
}

inline void validate_id(std::string_view id) {
  if (id.empty() || id.size() > NV_MAX_NOTIFICATION_ID_BYTES) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "notification id must be 1..=128 UTF-8 bytes");
  }
}

[[nodiscard]] inline const uint8_t* bytes_or_null(std::string_view s) noexcept {
  return s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data());
}

/// Zero-allocation stack-backed view of `NotificationRequest::actionLabels`.
struct ActionSlicePack {
  std::array<const uint8_t*, NV_MAX_NOTIFICATION_ACTION_LABELS> ptrs{};
  std::array<size_t, NV_MAX_NOTIFICATION_ACTION_LABELS> lens{};
  size_t count = 0u;

  static ActionSlicePack pack(const std::vector<std::string>& labels) {
    if (labels.size() > NV_MAX_NOTIFICATION_ACTION_LABELS) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "too many notification action labels");
    }
    ActionSlicePack out{};
    out.count = labels.size();
    for (size_t i = 0u; i < out.count; ++i) {
      out.ptrs[i] = bytes_or_null(labels[i]);
      out.lens[i] = labels[i].size();
    }
    return out;
  }
};

/// Thread-safe bounded FIFO event ring + optional Direct-FFI push event sink shared by Apple,
/// Linux, and Windows C++ notification hosts.
class PendingEventRing final {
 public:
  void set_event_sink(NvDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    sink_ = sink;
  }

  void push(uint8_t kind_raw, const uint8_t* id_ptr, size_t id_len, uint32_t action_index_raw,
            uint32_t no_action_sentinel) noexcept {
    if (id_ptr == nullptr || id_len == 0u) return;
    if (!nv::hybrid::is_valid_NotificationEventKind(kind_raw)) return;
    try {
      const auto kind = static_cast<nv::hybrid::NotificationEventKind>(kind_raw);
      std::string id_str(reinterpret_cast<const char*>(id_ptr), id_len);
      std::optional<uint32_t> action_idx;
      if (action_index_raw != no_action_sentinel) {
        action_idx = action_index_raw;
      }
      NvDirectEventSink sink{nullptr, nullptr};
      {
        std::lock_guard<std::mutex> lock(mu_);
        sink = sink_;
        nv::hybrid::NotificationEventRecord rec{};
        rec.kind = kind;
        rec.id = id_str;
        rec.actionIndex = action_idx;
        while (queue_.size() >= NV_MAX_NOTIFICATION_PENDING_EVENTS) {
          queue_.pop_front();
        }
        queue_.push_back(std::move(rec));
      }
      if (sink.emit_fn != nullptr) {
        constexpr NvSurfaceToken kBroadcast{0u, 0u};
        if (kind == nv::hybrid::NotificationEventKind::Clicked) {
          (void)nv::hybrid::NotificationsHostRegistration::pushClicked(
              sink, kBroadcast, id_str, action_idx);
        } else if (kind == nv::hybrid::NotificationEventKind::Dismissed) {
          (void)nv::hybrid::NotificationsHostRegistration::pushDismissed(sink, kBroadcast, id_str);
        }
      }
    } catch (...) {
      // Never propagate C++ exceptions across C callback boundaries.
    }
  }

  [[nodiscard]] std::vector<nv::hybrid::NotificationEventRecord> drain() {
    std::deque<nv::hybrid::NotificationEventRecord> taken;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (queue_.empty()) return {};
      taken.swap(queue_);
    }
    std::vector<nv::hybrid::NotificationEventRecord> out;
    out.reserve(taken.size());
    for (auto& ev : taken) {
      out.push_back(std::move(ev));
    }
    return out;
  }

 private:
  std::mutex mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
  std::deque<nv::hybrid::NotificationEventRecord> queue_;
};

/// Bounded cancellation tracker for in-flight and pre-cancelled `requestPermission` calls.
class PermCancelTracker final {
 public:
  static constexpr size_t kMaxTombstones = 256u;

  /// Registers `request_id` and returns a cancellation token, or `nullptr` if already cancelled or
  /// the host is being destroyed.
  [[nodiscard]] std::shared_ptr<std::atomic<bool>> register_or_suppress(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    if (destroyed_) return nullptr;
    if (tombstones_.erase(request_id) > 0u) return nullptr;
    auto flag = std::make_shared<std::atomic<bool>>(false);
    active_[request_id] = flag;
    return flag;
  }

  /// Consumes a pre-cancellation tombstone for synchronous permission backends.
  [[nodiscard]] bool consume_if_cancelled_or_destroyed(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    if (destroyed_) return true;
    return tombstones_.erase(request_id) > 0u;
  }

  /// Removes an active request token on completion and returns `true` if suppressed.
  [[nodiscard]] bool finish_and_check_suppressed(uint64_t request_id,
                                                 const std::shared_ptr<std::atomic<bool>>& flag) {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = active_.find(request_id);
    if (it != active_.end() && it->second == flag) {
      active_.erase(it);
    }
    return destroyed_ || (flag != nullptr && flag->load(std::memory_order_acquire));
  }

  void cancel(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = active_.find(request_id);
    if (it != active_.end()) {
      it->second->store(true, std::memory_order_release);
      active_.erase(it);
      return;
    }
    if (tombstones_.insert(request_id).second) {
      tombstone_order_.push_back(request_id);
      if (tombstone_order_.size() > kMaxTombstones) {
        tombstones_.erase(tombstone_order_.front());
        tombstone_order_.pop_front();
      }
    }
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

/// Shared synchronous permission-request helper for OS backends whose permission check is sync.
template <typename Host>
inline void run_sync_request_permission(
    Host& host,
    PermCancelTracker& tracker,
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) {
  if (tracker.consume_if_cancelled_or_destroyed(request_id)) return;
  if (!on_done) return;
  try {
    const auto perm = host.checkPermission(surface);
    on_done(NV_MOD_OK, perm);
  } catch (const nv::host::DirectError& err) {
    on_done(err.code(), nv::hybrid::NotificationPermission::NotDetermined);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR, nv::hybrid::NotificationPermission::NotDetermined);
  }
}

}  // namespace nv::notifications_detail
