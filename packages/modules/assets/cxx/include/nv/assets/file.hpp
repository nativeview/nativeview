// Header-only C++20 `asset://<rel>` file resolver shared by the desktop C++ image leaves (GTK, Qt,
// Windows): `<executable dir>/assets` root, the `path.h` path policy, canonical
// (symlink-resolved) containment, regular files only (FIFOs/devices/directories are never opened
// blocking), and a byte cap enforced against the file size and while reading. Mirrors
// `nativeview_resources::read_contained_file`; replayed against `tests/fixtures/relative_paths.tsv`
// by `cxx/tests/file.cpp`.
#pragma once
#ifndef NV_ASSETS_FILE_HPP
#define NV_ASSETS_FILE_HPP 1
#endif

#include <atomic>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <string>
#include <string_view>
#include <system_error>
#include <vector>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

#include <cerrno>
#if defined(__APPLE__)
#include <mach-o/dyld.h>
#endif
#endif

#include "path.h"

namespace nv::assets {

/// The bytes of an `asset://` read, or the `NvAssetStatus` that refused it (`size` holds the
/// observed size for `NV_ASSET_TOO_LARGE`).
struct AssetBytes {
  NvAssetStatus status = NV_ASSET_IO;
  std::vector<uint8_t> bytes;
  uint64_t size = 0u;

  [[nodiscard]] bool ok() const noexcept { return status == NV_ASSET_OK; }
};

/// Directory of the running executable; empty when the OS cannot report it.
[[nodiscard]] inline std::filesystem::path executable_dir() {
  std::error_code ec;
#if defined(_WIN32)
  std::wstring buf(MAX_PATH, L'\0');
  for (;;) {
    const DWORD n = ::GetModuleFileNameW(nullptr, buf.data(), static_cast<DWORD>(buf.size()));
    if (n == 0u) return {};
    if (n < buf.size()) {
      buf.resize(n);
      break;
    }
    if (buf.size() >= 32768u) return {};
    buf.resize(buf.size() * 2u);
  }
  const std::filesystem::path exe(buf);
#elif defined(__APPLE__)
  uint32_t size = 0u;
  (void)::_NSGetExecutablePath(nullptr, &size);
  std::string buf(size, '\0');
  if (size == 0u || ::_NSGetExecutablePath(buf.data(), &size) != 0) return {};
  buf.resize(std::strlen(buf.c_str()));
  const std::filesystem::path exe(buf);
#else
  const std::filesystem::path exe = std::filesystem::read_symlink("/proc/self/exe", ec);
  if (ec) return {};
#endif
  const std::filesystem::path real = std::filesystem::canonical(exe, ec);
  return (ec ? exe : real).parent_path();
}

/// The desktop `asset://` root: `<executable dir>/assets` (empty when the executable is unknown).
[[nodiscard]] inline std::filesystem::path default_root() {
  const std::filesystem::path dir = executable_dir();
  return dir.empty() ? dir : dir / "assets";
}

namespace detail {

[[nodiscard]] inline NvAssetStatus fs_status(const std::error_code& ec) noexcept {
  return ec == std::errc::no_such_file_or_directory || ec == std::errc::not_a_directory ? NV_ASSET_NOT_FOUND
                                                                                         : NV_ASSET_IO;
}

/// `true` when every component of `root` prefixes `target` (component-wise, so `/a/root-evil` is
/// outside `/a/root`).
[[nodiscard]] inline bool contains(const std::filesystem::path& root, const std::filesystem::path& target) {
  auto t = target.begin();
  for (auto r = root.begin(); r != root.end(); ++r, ++t) {
    if (r->empty()) continue;  // trailing separator of a filesystem root
    if (t == target.end() || *r != *t) return false;
  }
  return true;
}

/// Reads at most `max_bytes` through `read_some` (bytes read, 0 at EOF, < 0 on error), growing from
/// `hint`; a file that grows past the cap mid-read is TOO_LARGE.
template <class ReadSome>
inline void read_capped(AssetBytes& out, uint64_t hint, uint64_t max_bytes, ReadSome read_some) {
  out.bytes.resize(static_cast<size_t>(hint));
  size_t filled = 0u;
  for (;;) {
    if (filled == out.bytes.size()) {
      if (filled >= max_bytes) {
        uint8_t probe = 0u;
        if (read_some(&probe, 1u) > 0) {
          out.bytes.clear();
          out.size = static_cast<uint64_t>(filled) + 1u;
          out.status = NV_ASSET_TOO_LARGE;
          return;
        }
        break;
      }
      const uint64_t grown = static_cast<uint64_t>(out.bytes.size()) * 2u + 4096u;
      out.bytes.resize(static_cast<size_t>(grown > max_bytes ? max_bytes : grown));
    }
    const long long n = read_some(out.bytes.data() + filled, out.bytes.size() - filled);
    if (n < 0) {
      out.bytes.clear();
      out.status = NV_ASSET_IO;
      return;
    }
    if (n == 0) break;
    filled += static_cast<size_t>(n);
  }
  out.bytes.resize(filled);
  out.status = NV_ASSET_OK;
}

inline void read_regular(AssetBytes& out, const std::filesystem::path& file, uint64_t max_bytes) {
#if defined(_WIN32)
  HANDLE h = ::CreateFileW(file.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                           FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) {
    const DWORD err = ::GetLastError();
    out.status = err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND ? NV_ASSET_NOT_FOUND : NV_ASSET_IO;
    return;
  }
  LARGE_INTEGER len{};
  if (::GetFileType(h) != FILE_TYPE_DISK || !::GetFileSizeEx(h, &len) || len.QuadPart < 0) {
    ::CloseHandle(h);
    out.status = NV_ASSET_NOT_REGULAR_FILE;
    return;
  }
  const uint64_t size = static_cast<uint64_t>(len.QuadPart);
  if (size > max_bytes) {
    ::CloseHandle(h);
    out.size = size;
    out.status = NV_ASSET_TOO_LARGE;
    return;
  }
  read_capped(out, size, max_bytes, [h](uint8_t* dst, size_t cap) -> long long {
    DWORD got = 0u;
    const DWORD want = cap > 0x40000000u ? 0x40000000u : static_cast<DWORD>(cap);
    return ::ReadFile(h, dst, want, &got, nullptr) ? static_cast<long long>(got) : -1;
  });
  ::CloseHandle(h);
#else
  // O_NONBLOCK: a FIFO swapped in after the status check cannot block the open.
  const int fd = ::open(file.c_str(), O_RDONLY | O_NONBLOCK | O_CLOEXEC | O_NOFOLLOW);
  if (fd < 0) {
    out.status = errno == ENOENT || errno == ENOTDIR ? NV_ASSET_NOT_FOUND : NV_ASSET_IO;
    return;
  }
  struct stat st {};
  if (::fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)) {
    ::close(fd);
    out.status = NV_ASSET_NOT_REGULAR_FILE;
    return;
  }
  const uint64_t size = static_cast<uint64_t>(st.st_size);
  if (size > max_bytes) {
    ::close(fd);
    out.size = size;
    out.status = NV_ASSET_TOO_LARGE;
    return;
  }
  read_capped(out, size, max_bytes, [fd](uint8_t* dst, size_t cap) -> long long {
    for (;;) {
      const ssize_t n = ::read(fd, dst, cap);
      if (n >= 0 || errno != EINTR) return static_cast<long long>(n);
    }
  });
  ::close(fd);
#endif
}

}  // namespace detail

/// Reads `uri` (`asset://<rel>`) under `root`; `NV_ASSET_NOT_HANDLED` for any other URI.
[[nodiscard]] inline AssetBytes read_in_root(const std::filesystem::path& root, std::string_view uri,
                                             uint64_t max_bytes = NV_ASSET_DEFAULT_MAX_BYTES) {
  AssetBytes out;
  size_t rel_len = 0u;
  const char* rel = nv_asset_strip_scheme(uri.data(), uri.size(), &rel_len);
  if (rel == nullptr) {
    out.status = NV_ASSET_NOT_HANDLED;
    return out;
  }
  std::string decoded(rel_len + 1u, '\0');
  out.status = nv_asset_decode_relative(rel, rel_len, decoded.data(), decoded.size());
  if (out.status != NV_ASSET_OK) return out;
  decoded.resize(std::strlen(decoded.c_str()));
  if (root.empty()) {
    out.status = NV_ASSET_NOT_FOUND;
    return out;
  }
  std::error_code ec;
  const std::filesystem::path root_real = std::filesystem::canonical(root, ec);
  if (ec) {
    out.status = detail::fs_status(ec);
    return out;
  }
  const std::filesystem::path target_real =
      std::filesystem::canonical(root_real / std::filesystem::path(std::u8string(decoded.begin(), decoded.end())), ec);
  if (ec) {
    out.status = detail::fs_status(ec);
    return out;
  }
  if (!detail::contains(root_real, target_real)) {
    out.status = NV_ASSET_PATH_TRAVERSAL;
    return out;
  }
  // `status` never opens the file, so a FIFO is refused before anything could block on it.
  const std::filesystem::file_status st = std::filesystem::status(target_real, ec);
  if (ec) {
    out.status = detail::fs_status(ec);
    return out;
  }
  if (!std::filesystem::is_regular_file(st)) {
    out.status = NV_ASSET_NOT_REGULAR_FILE;
    return out;
  }
  detail::read_regular(out, target_real, max_bytes);
  return out;
}

/// Optional remote fallback callback (e.g. wired to `nv::hybrid::AssetsClient` or
/// `nv_assets_hybrid_resolve_default` by desktop shells linking `nativeview-assets`).
using RemoteFallbackFn = NvAssetStatus (*)(std::string_view uri, uint64_t max_bytes,
                                           std::vector<uint8_t>& out_bytes, uint64_t& out_size);

/// Optional verified override resolver (e.g. wired to an active signed OTA slot) checked BEFORE
/// local bundled `asset://` files so OTA releases can add or replace bundled assets.
using OverrideResolverFn = RemoteFallbackFn;

namespace detail {
inline std::atomic<OverrideResolverFn>& override_resolver_slot() noexcept {
  static std::atomic<OverrideResolverFn> slot{nullptr};
  return slot;
}
inline std::atomic<RemoteFallbackFn>& remote_fallback_slot() noexcept {
  static std::atomic<RemoteFallbackFn> slot{nullptr};
  return slot;
}
}  // namespace detail

/// Installs (or clears when `nullptr`) the process-wide override resolver checked BEFORE local
/// bundled `asset://` files.
inline void set_override_resolver(OverrideResolverFn fn) noexcept {
  detail::override_resolver_slot().store(fn, std::memory_order_release);
}

/// Installs (or clears when `nullptr`) the process-wide remote fallback invoked when a local
/// `asset://` lookup misses (`NV_ASSET_NOT_FOUND`).
inline void set_remote_fallback(RemoteFallbackFn fn) noexcept {
  detail::remote_fallback_slot().store(fn, std::memory_order_release);
}

/// Reads `uri` via any installed verified override resolver first, then under `default_root()`
/// (resolved once per process), falling back to the registered remote resolver on local miss.
[[nodiscard]] inline AssetBytes read(std::string_view uri, uint64_t max_bytes = NV_ASSET_DEFAULT_MAX_BYTES) {
  if (const OverrideResolverFn ov = detail::override_resolver_slot().load(std::memory_order_acquire)) {
    std::vector<uint8_t> ov_bytes;
    uint64_t ov_size = 0u;
    const NvAssetStatus ov_st = ov(uri, max_bytes, ov_bytes, ov_size);
    if (ov_st == NV_ASSET_OK) {
      AssetBytes out;
      out.status = NV_ASSET_OK;
      out.bytes = std::move(ov_bytes);
      out.size = out.bytes.size();
      return out;
    }
    if (ov_st != NV_ASSET_NOT_FOUND && ov_st != NV_ASSET_NOT_HANDLED) {
      AssetBytes out;
      out.status = ov_st;
      out.size = ov_size;
      return out;
    }
  }
  static const std::filesystem::path root = default_root();
  AssetBytes out = read_in_root(root, uri, max_bytes);
  if (out.status == NV_ASSET_NOT_FOUND) {
    if (const RemoteFallbackFn fn = detail::remote_fallback_slot().load(std::memory_order_acquire)) {
      std::vector<uint8_t> remote_bytes;
      uint64_t remote_size = 0u;
      const NvAssetStatus st = fn(uri, max_bytes, remote_bytes, remote_size);
      if (st == NV_ASSET_OK) {
        out.status = NV_ASSET_OK;
        out.bytes = std::move(remote_bytes);
        out.size = out.bytes.size();
      } else if (st == NV_ASSET_TOO_LARGE) {
        out.status = NV_ASSET_TOO_LARGE;
        out.size = remote_size;
      }
    }
  }
  return out;
}

}  // namespace nv::assets
