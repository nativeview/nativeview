// Shared internal C++ helpers for clipboard host leaves (Apple, Win32, GTK4, Qt 6):
// bounded cancel-tombstone tracking, UTF-8 callback collector, and DirectError mapping.
#pragma once

#include <nv/host/direct_hybrid.hpp>

#include <cstdint>
#include <deque>
#include <functional>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_set>

namespace nv::clipboard_detail {

inline void collect_utf8_bytes(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  auto* out = static_cast<std::string*>(ctx);
  if (out != nullptr && ptr != nullptr && len > 0u) {
    out->assign(reinterpret_cast<const char*>(ptr), len);
  }
}

inline void throw_if_status_error(int32_t rc, const char* op) {
  if (rc != NV_MOD_OK) {
    throw nv::host::DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, op);
  }
}

/// Bounded FIFO set of pre-cancelled async `request_id` tombstones (max 256 entries).
class CancelTombstones final {
 public:
  static constexpr size_t kMaxEntries = 256u;

  [[nodiscard]] bool consume(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    return consume_unlocked(request_id);
  }

  void record(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    record_unlocked(request_id);
  }

  [[nodiscard]] bool consume_unlocked(uint64_t request_id) {
    return set_.erase(request_id) > 0u;
  }

  void record_unlocked(uint64_t request_id) {
    if (set_.insert(request_id).second) {
      order_.push_back(request_id);
      while (order_.size() > kMaxEntries) {
        const uint64_t oldest = order_.front();
        order_.pop_front();
        set_.erase(oldest);
      }
    }
  }

 private:
  std::mutex mu_;
  std::deque<uint64_t> order_;
  std::unordered_set<uint64_t> set_;
};

template <typename Map, typename Entry>
inline void erase_pending_if_match(
    std::mutex& mu, Map& pending, uint64_t request_id, const Entry& entry) {
  std::lock_guard<std::mutex> lock(mu);
  if (const auto it = pending.find(request_id); it != pending.end() && it->second == entry) {
    pending.erase(it);
  }
}

template <typename Entry>
inline void complete_pending_cancelled(Entry& entry) {
  if (!entry.completed.exchange(true, std::memory_order_acq_rel)) {
    if (auto cb = std::move(entry.on_read_done)) cb(NV_MOD_CANCELLED, std::nullopt);
    if (auto cb = std::move(entry.on_write_done)) cb(NV_MOD_CANCELLED);
  }
}

template <typename Host>
inline void run_sync_read_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::function<void(int32_t, std::optional<std::string>)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    on_done(NV_MOD_OK, host.readText(surface));
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

template <typename Host>
inline void run_sync_write_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    std::string_view text,
    const std::function<void(int32_t)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    host.writeText(surface, text);
    on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR);
  }
}

template <typename Host, typename Payload>
inline void run_sync_read_rich_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::function<void(int32_t, std::optional<Payload>)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    on_done(NV_MOD_OK, host.readRich(surface));
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

template <typename Host, typename Payload>
inline void run_sync_write_rich_async(
    Host& host,
    CancelTombstones& tombstones,
    NvSurfaceToken surface,
    uint64_t request_id,
    const Payload& payload,
    const std::function<void(int32_t)>& on_done) {
  if (tombstones.consume(request_id)) return;
  try {
    host.writeRich(surface, payload);
    on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    on_done(NV_MOD_INTERNAL_ERROR);
  }
}

}  // namespace nv::clipboard_detail
