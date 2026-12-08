#pragma once

#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/nv_share_policy.generated.h>
#include <nv/share/validation.h>

#include <array>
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
#include <utility>
#include <vector>

namespace nv::share_detail {

inline void throw_if_status_error(int32_t rc, const char* context) {
  if (rc != NV_MOD_OK) {
    throw nv::host::DirectError(rc, context);
  }
}

[[nodiscard]] inline const uint8_t* bytes_or_null(std::string_view s) noexcept {
  return s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data());
}

/// Zero-allocation stack-backed view of `SharePayload::filePaths`.
struct FileSlicePack {
  std::array<const uint8_t*, NV_MAX_SHARE_FILE_PATHS> ptrs{};
  std::array<size_t, NV_MAX_SHARE_FILE_PATHS> lens{};
  size_t count = 0u;

  static FileSlicePack pack(const std::vector<std::string>& paths) {
    if (paths.size() > NV_MAX_SHARE_FILE_PATHS) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "too many share file paths");
    }
    FileSlicePack out{};
    out.count = paths.size();
    for (size_t i = 0u; i < out.count; ++i) {
      if (!nv_share_validate_file_path(bytes_or_null(paths[i]), paths[i].size())) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid share file path");
      }
      out.ptrs[i] = bytes_or_null(paths[i]);
      out.lens[i] = paths[i].size();
    }
    return out;
  }
};

/// Validates a C++ `nv::hybrid::SharePayload` and returns its stack-backed file slice pack.
[[nodiscard]] inline FileSlicePack validate_payload_or_throw(
    const nv::hybrid::SharePayload& payload) {
  auto files = FileSlicePack::pack(payload.filePaths);
  const std::string_view title_sv =
      payload.title.has_value() ? std::string_view(*payload.title) : std::string_view{};
  const std::string_view text_sv =
      payload.text.has_value() ? std::string_view(*payload.text) : std::string_view{};
  const std::string_view url_sv =
      payload.url.has_value() ? std::string_view(*payload.url) : std::string_view{};
  const std::string_view subject_sv =
      payload.subject.has_value() ? std::string_view(*payload.subject) : std::string_view{};

  const int ok = nv_share_validate_raw_payload(
      bytes_or_null(title_sv), title_sv.size(),
      bytes_or_null(text_sv), text_sv.size(),
      bytes_or_null(url_sv), url_sv.size(), payload.url.has_value() ? 1 : 0,
      bytes_or_null(subject_sv), subject_sv.size(),
      files.count > 0u ? files.ptrs.data() : nullptr,
      files.count > 0u ? files.lens.data() : nullptr,
      files.count);
  if (!ok) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid share payload");
  }
  return files;
}

/// Bounded cancellation tracker for in-flight and pre-cancelled `share` calls.
class ShareCancelTracker final {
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

}  // namespace nv::share_detail
