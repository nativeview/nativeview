#pragma once

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/nv_notifications_policy.generated.h>
#include <nv/notifications/validation.h>

#include <array>
#include <atomic>
#include <condition_variable>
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
#include <utility>
#include <vector>

namespace nv::notifications_detail {

inline void throw_if_status_error(int32_t rc, const char* context) {
  if (rc != NV_MOD_OK) {
    throw nv::host::DirectError(rc, context);
  }
}

[[nodiscard]] inline const uint8_t* bytes_or_null(std::string_view s) noexcept {
  return s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data());
}

inline void validate_id(std::string_view id) {
  if (!nv_notif_validate_id(bytes_or_null(id), id.size())) {
    throw nv::host::DirectError(
        NV_MOD_INVALID_ARG,
        "notification id must be 1..=128 valid UTF-8 bytes without whitespace/control/bidi");
  }
}

inline void validate_tag(std::string_view tag) {
  if (!nv_notif_validate_tag(bytes_or_null(tag), tag.size())) {
    throw nv::host::DirectError(
        NV_MOD_INVALID_ARG,
        "notification tag must be 1..=128 valid UTF-8 bytes without whitespace/control/bidi");
  }
}

[[nodiscard]] inline std::string sanitize_single_line_str(std::string_view input) {
  std::string out(input.size(), '\0');
  size_t out_len = 0u;
  if (!nv_notif_sanitize_single_line(
          bytes_or_null(input), input.size(), reinterpret_cast<uint8_t*>(out.data()), out.size(),
          &out_len)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid UTF-8 notification text");
  }
  out.resize(out_len);
  return out;
}

[[nodiscard]] inline std::string sanitize_body_str(std::string_view input) {
  std::string out(input.size(), '\0');
  size_t out_len = 0u;
  if (!nv_notif_sanitize_body(
          bytes_or_null(input), input.size(), reinterpret_cast<uint8_t*>(out.data()), out.size(),
          &out_len)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid UTF-8 notification body");
  }
  out.resize(out_len);
  return out;
}

/// Zero-allocation stack-backed view of `NotificationRequest::actions`.
struct ActionSlicePack {
  std::array<const uint8_t*, NV_MAX_NOTIFICATION_ACTIONS> ptrs{};
  std::array<size_t, NV_MAX_NOTIFICATION_ACTIONS> lens{};
  size_t count = 0u;

  static ActionSlicePack pack(const std::vector<std::string>& labels) {
    if (labels.size() > NV_MAX_NOTIFICATION_ACTIONS) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "too many notification actions");
    }
    ActionSlicePack out{};
    out.count = labels.size();
    for (size_t i = 0u; i < out.count; ++i) {
      if (!nv_notif_validate_text(
              bytes_or_null(labels[i]), labels[i].size(),
              NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, 1)) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid notification action label");
      }
      out.ptrs[i] = bytes_or_null(labels[i]);
      out.lens[i] = labels[i].size();
    }
    return out;
  }
};

/// Validated & sanitized notification request owned by C++ host wrappers before calling C cores.
struct SanitizedShowRequest {
  std::string id;
  std::string title;
  std::string body;
  std::optional<std::string> subtitle;
  std::optional<std::string> tag;
  std::vector<std::string> action_labels;
  ActionSlicePack actions{};
};

[[nodiscard]] inline SanitizedShowRequest sanitize_show_request(
    const nv::hybrid::NotificationRequest& request) {
  validate_id(request.id);
  if (!nv_notif_validate_text(
          bytes_or_null(request.title), request.title.size(), NV_MAX_NOTIFICATION_TITLE_BYTES, 1)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid notification title");
  }
  if (!nv_notif_validate_text(
          bytes_or_null(request.body), request.body.size(), NV_MAX_NOTIFICATION_BODY_BYTES, 0)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid notification body");
  }
  if (request.subtitle.has_value() &&
      !nv_notif_validate_text(
          bytes_or_null(*request.subtitle), request.subtitle->size(),
          NV_MAX_NOTIFICATION_SUBTITLE_BYTES, 0)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid notification subtitle");
  }
  if (request.tag.has_value()) {
    validate_tag(*request.tag);
  }
  if (request.actions.size() > NV_MAX_NOTIFICATION_ACTIONS) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "too many notification actions");
  }

  SanitizedShowRequest out{};
  out.id = request.id;
  out.title = sanitize_single_line_str(request.title);
  out.body = sanitize_body_str(request.body);
  if (request.subtitle.has_value()) {
    std::string clean_sub = sanitize_single_line_str(*request.subtitle);
    if (nv_notif_has_visible_content(bytes_or_null(clean_sub), clean_sub.size())) {
      out.subtitle = std::move(clean_sub);
    }
  }
  if (request.tag.has_value()) {
    out.tag = *request.tag;
  }
  out.action_labels.reserve(request.actions.size());
  for (const auto& action : request.actions) {
    if (!nv_notif_validate_identifier(
            bytes_or_null(action.id), action.id.size(), NV_MAX_NOTIFICATION_ACTION_ID_BYTES)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid notification action id");
    }
    if (!nv_notif_validate_text(
            bytes_or_null(action.label), action.label.size(),
            NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, 1)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid notification action label");
    }
    out.action_labels.push_back(sanitize_single_line_str(action.label));
  }
  out.actions = ActionSlicePack::pack(out.action_labels);
  return out;
}

/// Thread-safe bounded FIFO event ring + optional Direct-FFI push event sink shared by Apple,
/// Linux, and Windows C++ notification hosts.
///
/// `set_event_sink` blocks until all in-flight emits on other threads return (while allowing
/// re-entrant clears from inside `emit_fn` without self-deadlock).
class PendingEventRing final {
 public:
  void set_event_sink(NvDirectEventSink sink) noexcept {
    const size_t self_depth = (tls_owner() == this) ? tls_depth() : 0u;
    std::unique_lock<std::mutex> lock(mu_);
    const bool had_prev = (sink_.emit_fn != nullptr);
    sink_ = sink;
    if (had_prev) {
      cv_.wait(lock, [this, self_depth]() noexcept { return in_flight_emits_ <= self_depth; });
    }
  }

  void push(uint8_t kind_raw, const uint8_t* id_ptr, size_t id_len, uint32_t action_index_raw,
            uint32_t no_action_sentinel) noexcept {
    if (!nv_notif_validate_id(id_ptr, id_len)) return;
    if (!nv::hybrid::is_valid_NotificationEventKind(kind_raw)) return;
    try {
      const auto kind = static_cast<nv::hybrid::NotificationEventKind>(kind_raw);
      std::string id_str(reinterpret_cast<const char*>(id_ptr), id_len);
      std::optional<uint32_t> action_idx;
      if ((kind == nv::hybrid::NotificationEventKind::Clicked ||
           kind == nv::hybrid::NotificationEventKind::Replied) &&
          action_index_raw != no_action_sentinel &&
          action_index_raw < static_cast<uint32_t>(NV_MAX_NOTIFICATION_ACTIONS)) {
        action_idx = action_index_raw;
      }
      nv::hybrid::NotificationEventRecord rec{};
      rec.kind = kind;
      rec.id = id_str;
      rec.actionIndex = action_idx;
      NvDirectEventSink sink{nullptr, nullptr};
      {
        std::lock_guard<std::mutex> lock(mu_);
        while (queue_.size() >= NV_MAX_NOTIFICATION_PENDING_EVENTS) {
          queue_.pop_front();
        }
        queue_.push_back(rec);
        sink = sink_;
        if (sink.emit_fn != nullptr) {
          in_flight_emits_ += 1u;
        }
      }
      if (sink.emit_fn != nullptr) {
        EmitGuard guard(*this);
        constexpr NvSurfaceToken kBroadcast{0u, 0u};
        if (kind == nv::hybrid::NotificationEventKind::Clicked ||
            kind == nv::hybrid::NotificationEventKind::Replied) {
          (void)nv::hybrid::NotificationsHostRegistration::pushClicked(sink, kBroadcast, rec);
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
  static const PendingEventRing*& tls_owner() noexcept {
    static thread_local const PendingEventRing* owner = nullptr;
    return owner;
  }

  static size_t& tls_depth() noexcept {
    static thread_local size_t depth = 0u;
    return depth;
  }

  struct EmitGuard final {
    PendingEventRing& ring;
    const PendingEventRing* prev_owner;
    size_t prev_depth;

    explicit EmitGuard(PendingEventRing& r) noexcept
        : ring(r), prev_owner(tls_owner()), prev_depth(tls_depth()) {
      tls_owner() = &ring;
      tls_depth() = (prev_owner == &ring) ? (prev_depth + 1u) : 1u;
    }

    ~EmitGuard() noexcept {
      tls_owner() = prev_owner;
      tls_depth() = prev_depth;
      std::lock_guard<std::mutex> lock(ring.mu_);
      ring.in_flight_emits_ -= 1u;
      ring.cv_.notify_all();
    }
  };

  std::mutex mu_;
  std::condition_variable cv_;
  NvDirectEventSink sink_{nullptr, nullptr};
  size_t in_flight_emits_ = 0u;
  std::deque<nv::hybrid::NotificationEventRecord> queue_;
};

/// Bounded cancellation tracker for in-flight and pre-cancelled `requestPermission` calls.
class PermCancelTracker final {
 public:
  static constexpr size_t kMaxTombstones = 256u;

  /// Registers `request_id` and returns a cancellation token, or `nullptr` if already cancelled or
  /// the host is being destroyed. Superseding a duplicate active `request_id` cancels the prior token.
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
/// Registers `request_id` before invoking `checkPermission` so an in-flight `cancel()` suppresses
/// `on_done`.
template <typename Host>
inline void run_sync_request_permission(
    Host& host,
    PermCancelTracker& tracker,
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) {
  auto flag = tracker.register_or_suppress(request_id);
  if (!flag || !on_done) return;
  int32_t status = NV_MOD_OK;
  auto perm = nv::hybrid::NotificationPermission::NotDetermined;
  try {
    perm = host.checkPermission(surface);
  } catch (const nv::host::DirectError& err) {
    status = err.code();
  } catch (...) {
    status = NV_MOD_INTERNAL_ERROR;
  }
  if (tracker.finish_and_check_suppressed(request_id, flag)) return;
  on_done(status, perm);
}

}  // namespace nv::notifications_detail
