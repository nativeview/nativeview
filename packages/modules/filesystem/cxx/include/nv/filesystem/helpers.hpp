// Portable file-dialog filter normalization, C-ABI packing, and async dialog worker helpers shared
// by desktop Filesystem leaves (Apple, Win32, Linux, GTK, Qt).
#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/filesystem/helpers_c.h>
#include <nv/host/utf16.hpp>

#include <cstdint>
#include <filesystem>
#include <fstream>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <system_error>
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

namespace detail {

[[nodiscard]] inline int hex_nibble(char c) noexcept {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

[[nodiscard]] inline bool has_other_uri_scheme(std::string_view s) noexcept {
  const size_t pos = s.find("://");
  if (pos == std::string_view::npos || pos < 2u) return false;
  for (size_t i = 0u; i < pos; ++i) {
    const unsigned char c = static_cast<unsigned char>(s[i]);
    const bool ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
                    (c >= '0' && c <= '9') || c == '+' || c == '-' || c == '.';
    if (!ok) return false;
  }
  return true;
}

}  // namespace detail

/// Maps a `std::error_code` onto the closest `NV_MOD_*` status code.
[[nodiscard]] inline int32_t map_fs_error_code(const std::error_code& ec) noexcept {
  if (!ec) return NV_MOD_OK;
  if (ec == std::errc::no_such_file_or_directory) return NV_MOD_NOT_FOUND;
  if (ec == std::errc::permission_denied || ec == std::errc::operation_not_permitted) {
    return NV_MOD_PERMISSION_DENIED;
  }
  if (ec == std::errc::invalid_argument) return NV_MOD_INVALID_ARG;
  return NV_MOD_IO_ERROR;
}

/// Normalizes a raw path or `file://` URI into a `std::filesystem::path`.
[[nodiscard]] inline int32_t normalize_uri_to_path(
    std::string_view uri, std::filesystem::path& out) {
  if (uri.empty() || uri.find('\0') != std::string_view::npos) return NV_MOD_INVALID_ARG;
  if (uri.starts_with("file://")) {
    std::string_view rest = uri.substr(7u);
    if (rest.starts_with("localhost/")) rest = rest.substr(9u);
    std::string decoded;
    decoded.reserve(rest.size());
    for (size_t i = 0u; i < rest.size(); ++i) {
      if (rest[i] == '%' && i + 2u < rest.size()) {
        const int hi = detail::hex_nibble(rest[i + 1u]);
        const int lo = detail::hex_nibble(rest[i + 2u]);
        if (hi >= 0 && lo >= 0) {
          const char ch = static_cast<char>((hi << 4) | lo);
          if (ch == '\0') return NV_MOD_INVALID_ARG;
          decoded.push_back(ch);
          i += 2u;
          continue;
        }
      }
      if (rest[i] == '\0') return NV_MOD_INVALID_ARG;
      decoded.push_back(rest[i]);
    }
#ifdef _WIN32
    if (decoded.size() >= 3u && decoded[0] == '/' &&
        ((decoded[1] >= 'A' && decoded[1] <= 'Z') || (decoded[1] >= 'a' && decoded[1] <= 'z')) &&
        decoded[2] == ':') {
      decoded.erase(0u, 1u);
    }
#endif
    if (decoded.empty()) return NV_MOD_INVALID_ARG;
    out = std::filesystem::path(std::u8string_view(
        reinterpret_cast<const char8_t*>(decoded.data()), decoded.size()));
    return NV_MOD_OK;
  }
  if (detail::has_other_uri_scheme(uri)) return NV_MOD_UNSUPPORTED;
  out = std::filesystem::path(
      std::u8string_view(reinterpret_cast<const char8_t*>(uri.data()), uri.size()));
  return NV_MOD_OK;
}

[[nodiscard]] inline std::string path_to_utf8(const std::filesystem::path& p) {
  const std::u8string u8 = p.u8string();
  return std::string(reinterpret_cast<const char*>(u8.data()), u8.size());
}

[[nodiscard]] inline nv::hybrid::FilesystemCapabilities make_desktop_capabilities(
    bool supports_pick_files = true,
    bool supports_pick_directories = true,
    bool supports_save_in_place = true) noexcept {
  nv::hybrid::FilesystemCapabilities caps{};
  caps.supportsAppStorage = true;
  caps.supportsUserDirs = true;
  caps.supportsPickFiles = supports_pick_files;
  caps.supportsPickDirectories = supports_pick_directories;
  caps.supportsSaveInPlace = supports_save_in_place;
  caps.supportsFileIo = true;
  caps.supportsPersistableGrants = true;
  caps.supportsRawPaths = true;
  return caps;
}

[[nodiscard]] inline nv::hybrid::GrantState check_path_access(
    const std::filesystem::path& path, nv::hybrid::AccessMode mode) {
  std::error_code ec;
  const auto status = std::filesystem::status(path, ec);
  if (ec || !std::filesystem::exists(status)) return nv::hybrid::GrantState::Denied;
  if (std::filesystem::is_directory(status)) {
    std::filesystem::directory_iterator it(path, ec);
    if (ec) return nv::hybrid::GrantState::Denied;
    if (mode == nv::hybrid::AccessMode::Read) return nv::hybrid::GrantState::Granted;
    const auto perms = status.permissions();
    const bool writable = (perms & (std::filesystem::perms::owner_write |
                                    std::filesystem::perms::group_write |
                                    std::filesystem::perms::others_write)) !=
                          std::filesystem::perms::none;
    return writable ? nv::hybrid::GrantState::Granted : nv::hybrid::GrantState::Denied;
  }
  if (mode == nv::hybrid::AccessMode::Read) {
    std::ifstream f(path, std::ios::binary);
    return f.is_open() ? nv::hybrid::GrantState::Granted : nv::hybrid::GrantState::Denied;
  }
  std::fstream f(path, std::ios::binary | std::ios::in | std::ios::out);
  return f.is_open() ? nv::hybrid::GrantState::Granted : nv::hybrid::GrantState::Denied;
}

inline void dispatch_local_read_file(
    std::string_view uri,
    const std::function<void(int32_t, std::vector<uint8_t>)>& on_done) {
  std::filesystem::path path;
  if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
    on_done(rc, {});
    return;
  }
  std::error_code ec;
  if (!std::filesystem::exists(path, ec)) {
    on_done(ec ? map_fs_error_code(ec) : NV_MOD_NOT_FOUND, {});
    return;
  }
  std::ifstream in(path, std::ios::binary | std::ios::ate);
  if (!in.is_open()) {
    on_done(NV_MOD_PERMISSION_DENIED, {});
    return;
  }
  const std::streampos end = in.tellg();
  if (end < 0) {
    on_done(NV_MOD_IO_ERROR, {});
    return;
  }
  std::vector<uint8_t> bytes(static_cast<size_t>(end));
  in.seekg(0, std::ios::beg);
  if (!bytes.empty() && !in.read(reinterpret_cast<char*>(bytes.data()),
                                 static_cast<std::streamsize>(bytes.size()))) {
    on_done(NV_MOD_IO_ERROR, {});
    return;
  }
  on_done(NV_MOD_OK, std::move(bytes));
}

inline void dispatch_local_write_file(
    std::string_view uri,
    std::span<const uint8_t> data,
    const std::function<void(int32_t)>& on_done) {
  std::filesystem::path path;
  if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
    on_done(rc);
    return;
  }
  std::ofstream out(path, std::ios::binary | std::ios::trunc);
  if (!out.is_open()) {
    std::error_code ec;
    const auto parent = path.parent_path();
    if (!parent.empty() && !std::filesystem::exists(parent, ec)) {
      on_done(NV_MOD_NOT_FOUND);
    } else {
      on_done(NV_MOD_PERMISSION_DENIED);
    }
    return;
  }
  if (!data.empty()) {
    out.write(reinterpret_cast<const char*>(data.data()), static_cast<std::streamsize>(data.size()));
  }
  out.flush();
  on_done(out.good() ? NV_MOD_OK : NV_MOD_IO_ERROR);
}

inline void dispatch_local_delete_file(
    std::string_view uri, const std::function<void(int32_t)>& on_done) {
  std::filesystem::path path;
  if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
    on_done(rc);
    return;
  }
  std::error_code ec;
  const bool removed = std::filesystem::remove(path, ec);
  if (ec) {
    on_done(map_fs_error_code(ec));
    return;
  }
  on_done(removed ? NV_MOD_OK : NV_MOD_NOT_FOUND);
}

inline void dispatch_local_persist_grant(
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    const std::function<void(int32_t, std::string)>& on_done) {
  std::filesystem::path path;
  if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
    on_done(rc, {});
    return;
  }
  std::error_code ec;
  const auto canonical = std::filesystem::canonical(path, ec);
  if (ec) {
    on_done(map_fs_error_code(ec), {});
    return;
  }
  if (check_path_access(canonical, mode) != nv::hybrid::GrantState::Granted) {
    on_done(NV_MOD_PERMISSION_DENIED, {});
    return;
  }
  on_done(NV_MOD_OK, path_to_utf8(canonical));
}

inline void dispatch_local_resolve_grant(
    std::string_view token, const std::function<void(int32_t, std::string)>& on_done) {
  std::filesystem::path path;
  if (const int32_t rc = normalize_uri_to_path(token, path); rc != NV_MOD_OK) {
    on_done(rc, {});
    return;
  }
  std::error_code ec;
  const auto canonical = std::filesystem::canonical(path, ec);
  if (ec) {
    on_done(map_fs_error_code(ec), {});
    return;
  }
  on_done(NV_MOD_OK, path_to_utf8(canonical));
}

inline void dispatch_local_check_grant(
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    const std::function<void(int32_t, nv::hybrid::GrantState)>& on_done) {
  std::filesystem::path path;
  if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
    on_done(rc, nv::hybrid::GrantState::Denied);
    return;
  }
  on_done(NV_MOD_OK, check_path_access(path, mode));
}

inline void dispatch_local_release_grant(
    std::string_view token, const std::function<void(int32_t)>& on_done) {
  std::filesystem::path path;
  on_done(normalize_uri_to_path(token, path));
}

}  // namespace nv::filesystem_cxx
