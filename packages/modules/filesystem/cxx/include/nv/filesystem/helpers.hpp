// Portable file-dialog filter normalization, C-ABI packing, and async dialog worker helpers shared
// by desktop Filesystem leaves (Apple, Win32, Linux, GTK, Qt).
#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/filesystem/helpers_c.h>
#include <nv/filesystem/io.hpp>
#include <nv/host/utf16.hpp>

#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::filesystem_cxx {

/// Normalizes a user-supplied file extension (`".png"`, `"*.png"`, `"png"`) to `"png"`.
/// Returns an empty string if the extension contains control chars, separators, or wildcards.
[[nodiscard]] inline std::string sanitize_extension(std::string_view raw) {
  size_t start = 0u;
  size_t len = 0u;
  if (nv_fs_c_sanitize_extension(raw.data(), raw.size(), &start, &len) == 0u) return {};
  return std::string(raw.substr(start, len));
}

/// Formats `FileFilter` entries into Qt `QFileDialog::setNameFilters` strings (`"Images (*.png *.jpg)"`).
[[nodiscard]] inline std::vector<std::string> format_qt_name_filters(
    const std::vector<nv::hybrid::FileFilter>& filters) {
  std::vector<std::string> out;
  out.reserve(filters.size());
  for (const auto& f : filters) {
    std::string patterns;
    for (const auto& raw_ext : f.extensions) {
      if (nv_fs_c_is_wildcard_ext(raw_ext.data(), raw_ext.size()) != 0u) {
        if (!patterns.empty()) patterns.push_back(' ');
        patterns.append("*");
        continue;
      }
      const std::string ext = sanitize_extension(raw_ext);
      if (ext.empty()) continue;
      if (!patterns.empty()) patterns.push_back(' ');
      patterns.append("*.");
      patterns.append(ext);
    }
    if (patterns.empty()) continue;
    const std::string label = f.name.empty() ? std::string("Files") : f.name;
    out.push_back(label + " (" + patterns + ")");
  }
  return out;
}

struct Win32FilterEntry {
  std::u16string name;
  std::u16string pattern;
};

/// Formats `FileFilter` entries into UTF-16LE `(name, L"*.png;*.jpg")` specs for Win32 `IFileDialog`.
[[nodiscard]] inline std::vector<Win32FilterEntry> build_win32_filter_entries(
    const std::vector<nv::hybrid::FileFilter>& filters) {
  std::vector<Win32FilterEntry> out;
  out.reserve(filters.size());
  for (const auto& f : filters) {
    std::string spec;
    for (const auto& raw_ext : f.extensions) {
      if (nv_fs_c_is_wildcard_ext(raw_ext.data(), raw_ext.size()) != 0u) {
        if (!spec.empty()) spec.push_back(';');
        spec.append("*.*");
        continue;
      }
      const std::string ext = sanitize_extension(raw_ext);
      if (ext.empty()) continue;
      if (!spec.empty()) spec.push_back(';');
      spec.append("*.");
      spec.append(ext);
    }
    if (spec.empty()) continue;
    const std::string label = f.name.empty() ? std::string("Files") : f.name;
    out.push_back(Win32FilterEntry{
        .name = nv::host::utf8_to_utf16_lossy(label),
        .pattern = nv::host::utf8_to_utf16_lossy(spec),
    });
  }
  return out;
}

/// Packs `std::vector<FileFilter>` into a C filter struct array (`NvFs{Apple,Win,Linux}Filter`).
template <typename CFilterT>
struct PackedCFilters {
  std::vector<std::vector<const char*>> ext_ptrs;
  std::vector<std::vector<size_t>> ext_lens;
  std::vector<CFilterT> filters;

  explicit PackedCFilters(const std::vector<nv::hybrid::FileFilter>& src) {
    ext_ptrs.resize(src.size());
    ext_lens.resize(src.size());
    filters.reserve(src.size());
    for (size_t i = 0u; i < src.size(); ++i) {
      ext_ptrs[i].reserve(src[i].extensions.size());
      ext_lens[i].reserve(src[i].extensions.size());
      for (const std::string& e : src[i].extensions) {
        ext_ptrs[i].push_back(e.data());
        ext_lens[i].push_back(e.size());
      }
      filters.push_back(CFilterT{
          .name = src[i].name.data(),
          .name_len = src[i].name.size(),
          .extensions = ext_ptrs[i].empty() ? nullptr : ext_ptrs[i].data(),
          .extension_lens = ext_lens[i].empty() ? nullptr : ext_lens[i].data(),
          .extension_count = ext_ptrs[i].size(),
      });
    }
  }
};

inline void collect_utf8_string(void* ctx, const uint8_t* ptr, size_t len) {
  static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(ptr), len);
}

struct PickResultCollect {
  int32_t status = NV_MOD_IO_ERROR;
  std::vector<std::string> paths;
};

inline void collect_pick_result(
    void* ctx, int32_t st, const uint8_t* const* paths, const size_t* lens, size_t count) {
  auto* out = static_cast<PickResultCollect*>(ctx);
  out->status = st;
  out->paths.clear();
  out->paths.reserve(count);
  for (size_t i = 0u; i < count; ++i) {
    if (paths[i] != nullptr && lens[i] > 0u) {
      out->paths.emplace_back(reinterpret_cast<const char*>(paths[i]), lens[i]);
    }
  }
}

struct SaveResultCollect {
  int32_t status = NV_MOD_IO_ERROR;
  std::optional<std::string> path;
};

inline void collect_save_result(
    void* ctx, int32_t st, const uint8_t* path, size_t len, uint8_t has_path) {
  auto* out = static_cast<SaveResultCollect*>(ctx);
  out->status = st;
  if (has_path != 0u && path != nullptr && len > 0u) {
    out->path.emplace(reinterpret_cast<const char*>(path), len);
  } else {
    out->path.reset();
  }
}

/// Removes `request_id` from `state->pending` under `state->mu` iff it still points to `expected`.
template <typename StateT, typename EntryT>
inline void untrack_pending(
    const std::shared_ptr<StateT>& state,
    uint64_t request_id,
    const std::shared_ptr<EntryT>& expected) {
  std::lock_guard<std::mutex> lock(state->mu);
  if (const auto it = state->pending.find(request_id);
      it != state->pending.end() && it->second == expected) {
    state->pending.erase(it);
  }
}

/// Shared non-blocking worker-thread pool with `request_id` cancellation and clean teardown join
/// used by `WinFilesystemHost` (COM STA) and `LinuxFilesystemHost` (XDG portal GDBus).
template <typename CancelHolder>
class AsyncDialogPool final : public std::enable_shared_from_this<AsyncDialogPool<CancelHolder>> {
 public:
  struct PendingRequest {
    CancelHolder cancel{};
    std::thread worker;
  };

  void reap_finished() {
    std::vector<std::thread> to_join;
    {
      std::lock_guard<std::mutex> lock(mu_);
      to_join.swap(finished_workers_);
    }
    for (std::thread& t : to_join) {
      if (t.joinable()) t.join();
    }
  }

  void archive(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu_);
    if (const auto it = pending_.find(request_id); it != pending_.end()) {
      if (it->second->worker.joinable()) finished_workers_.push_back(std::move(it->second->worker));
      pending_.erase(it);
    }
  }

  void shutdown() noexcept {
    std::vector<std::shared_ptr<PendingRequest>> active;
    {
      std::lock_guard<std::mutex> lock(mu_);
      closing_ = true;
      active.reserve(pending_.size());
      for (auto& [id, req] : pending_) {
        (void)id;
        active.push_back(req);
      }
      pending_.clear();
    }
    for (const auto& req : active) req->cancel.trigger();
    for (const auto& req : active) {
      if (req->worker.joinable()) req->worker.join();
    }
    reap_finished();
  }

  void cancel(uint64_t request_id) {
    std::shared_ptr<PendingRequest> req;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (const auto it = pending_.find(request_id); it != pending_.end()) req = it->second;
    }
    if (req != nullptr) req->cancel.trigger();
  }

  template <typename WorkerFn, typename RejectFn>
  void spawn(uint64_t request_id, WorkerFn&& worker_fn, RejectFn&& on_reject) {
    reap_finished();
    auto req = std::make_shared<PendingRequest>();
    auto self = this->shared_from_this();
    int32_t reject_status = 0;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (closing_) {
        reject_status = NV_MOD_CANCELLED;
      } else if (pending_.find(request_id) != pending_.end()) {
        reject_status = NV_MOD_INVALID_ARG;
      } else {
        try {
          auto [it, inserted] = pending_.emplace(request_id, req);
          (void)inserted;
          try {
            req->worker = std::thread(
                [self, req, request_id, fn = std::forward<WorkerFn>(worker_fn)]() mutable {
                  fn(req->cancel, [self, request_id]() { self->archive(request_id); });
                });
          } catch (...) {
            pending_.erase(it);
            throw;
          }
        } catch (...) {
          reject_status = NV_MOD_IO_ERROR;
        }
      }
    }
    if (reject_status != 0) on_reject(reject_status);
  }

 private:
  std::mutex mu_;
  bool closing_ = false;
  std::unordered_map<uint64_t, std::shared_ptr<PendingRequest>> pending_;
  std::vector<std::thread> finished_workers_;
};

}  // namespace nv::filesystem_cxx
