// Portable RFC 8089 URI normalization, POSIX/Win32 access checks, and exception-safe local file
// I/O + grant dispatchers shared by desktop Filesystem leaves (Linux, Win32, GTK, Qt).
#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/host/api.h>
#include <nv/host/utf8.h>

#include <cerrno>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <functional>
#include <span>
#include <string>
#include <string_view>
#include <system_error>
#include <utility>
#include <vector>

#ifndef _WIN32
#include <unistd.h>
#endif

namespace nv::filesystem_cxx {

namespace detail {

[[nodiscard]] inline bool ascii_ieq(std::string_view a, std::string_view b) noexcept {
  if (a.size() != b.size()) return false;
  for (size_t i = 0u; i < a.size(); ++i) {
    unsigned char ca = static_cast<unsigned char>(a[i]);
    unsigned char cb = static_cast<unsigned char>(b[i]);
    if (ca >= 'A' && ca <= 'Z') ca = static_cast<unsigned char>(ca - 'A' + 'a');
    if (cb >= 'A' && cb <= 'Z') cb = static_cast<unsigned char>(cb - 'A' + 'a');
    if (ca != cb) return false;
  }
  return true;
}

[[nodiscard]] inline bool is_rfc3986_scheme(std::string_view scheme) noexcept {
  if (scheme.empty()) return false;
#ifdef _WIN32
  if (scheme.size() == 1u) return false;
#endif
  const unsigned char first = static_cast<unsigned char>(scheme[0]);
  if (!((first >= 'A' && first <= 'Z') || (first >= 'a' && first <= 'z'))) return false;
  for (size_t i = 1u; i < scheme.size(); ++i) {
    const unsigned char c = static_cast<unsigned char>(scheme[i]);
    const bool ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
                    c == '+' || c == '-' || c == '.';
    if (!ok) return false;
  }
  return true;
}

[[nodiscard]] inline bool strict_percent_decode(std::string_view src, std::string& out) {
  out.clear();
  out.reserve(src.size());
  for (size_t i = 0u; i < src.size(); ++i) {
    if (src[i] == '%') {
      if (i + 2u >= src.size()) return false;
      const int hi = nv_ascii_hex(static_cast<uint8_t>(src[i + 1u]));
      const int lo = nv_ascii_hex(static_cast<uint8_t>(src[i + 2u]));
      if (hi < 0 || lo < 0) return false;
      const char ch = static_cast<char>((hi << 4) | lo);
      if (ch == '\0') return false;
      out.push_back(ch);
      i += 2u;
      continue;
    }
    if (src[i] == '\0') return false;
    out.push_back(src[i]);
  }
  return nv_utf8_valid(reinterpret_cast<const uint8_t*>(out.data()), out.size()) != 0;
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

[[nodiscard]] inline int32_t map_errno_status(int saved_errno) noexcept {
  if (saved_errno == 0) return NV_MOD_IO_ERROR;
  return map_fs_error_code(std::error_code(saved_errno, std::generic_category()));
}

/// Normalizes a raw path or RFC 8089 `file://` URI into a `std::filesystem::path`.
[[nodiscard]] inline int32_t normalize_uri_to_path(
    std::string_view uri, std::filesystem::path& out) {
  if (uri.empty() || uri.find('\0') != std::string_view::npos) return NV_MOD_INVALID_ARG;
  const size_t sep = uri.find("://");
  if (sep != std::string_view::npos && detail::is_rfc3986_scheme(uri.substr(0u, sep))) {
    const std::string_view scheme = uri.substr(0u, sep);
    if (!detail::ascii_ieq(scheme, "file")) return NV_MOD_UNSUPPORTED;
    const std::string_view rest = uri.substr(sep + 3u);
    std::string_view authority;
    std::string_view path_part;
    if (rest.starts_with('/')) {
      path_part = rest;
    } else {
      const size_t slash = rest.find('/');
      if (slash == std::string_view::npos) return NV_MOD_INVALID_ARG;
      authority = rest.substr(0u, slash);
      path_part = rest.substr(slash);
    }
    if (!authority.empty() && !detail::ascii_ieq(authority, "localhost")) {
#ifdef _WIN32
      std::string dec_host;
      std::string dec_path;
      if (!detail::strict_percent_decode(authority, dec_host) || dec_host.empty() ||
          dec_host.find('/') != std::string::npos || dec_host.find('\\') != std::string::npos) {
        return NV_MOD_INVALID_ARG;
      }
      if (!detail::strict_percent_decode(path_part, dec_path) || dec_path.empty()) {
        return NV_MOD_INVALID_ARG;
      }
      for (char& ch : dec_path) {
        if (ch == '/') ch = '\\';
      }
      std::string unc = "\\\\" + dec_host + dec_path;
      out = std::filesystem::path(
          std::u8string_view(reinterpret_cast<const char8_t*>(unc.data()), unc.size()));
      return NV_MOD_OK;
#else
      return NV_MOD_INVALID_ARG;
#endif
    }
    std::string decoded;
    if (!detail::strict_percent_decode(path_part, decoded) || decoded.empty()) {
      return NV_MOD_INVALID_ARG;
    }
#ifdef _WIN32
    if (decoded.size() >= 3u && decoded[0] == '/' &&
        ((decoded[1] >= 'A' && decoded[1] <= 'Z') || (decoded[1] >= 'a' && decoded[1] <= 'z')) &&
        decoded[2] == ':') {
      decoded.erase(0u, 1u);
    }
#endif
    out = std::filesystem::path(
        std::u8string_view(reinterpret_cast<const char8_t*>(decoded.data()), decoded.size()));
    return NV_MOD_OK;
  }
  if (nv_utf8_valid(reinterpret_cast<const uint8_t*>(uri.data()), uri.size()) == 0) {
    return NV_MOD_INVALID_ARG;
  }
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
#ifndef _WIN32
  const int amode = (mode == nv::hybrid::AccessMode::Read) ? R_OK : (R_OK | W_OK);
  return ::access(path.c_str(), amode) == 0 ? nv::hybrid::GrantState::Granted
                                            : nv::hybrid::GrantState::Denied;
#else
  std::error_code ec;
  const auto status = std::filesystem::status(path, ec);
  if (ec || !std::filesystem::exists(status)) return nv::hybrid::GrantState::Denied;
  if (std::filesystem::is_directory(status)) {
    std::filesystem::directory_iterator it(path, ec);
    if (ec) return nv::hybrid::GrantState::Denied;
    if (mode == nv::hybrid::AccessMode::Read) return nv::hybrid::GrantState::Granted;
    const auto perms = status.permissions();
    const bool writable = (perms & std::filesystem::perms::owner_write) !=
                          std::filesystem::perms::none;
    return writable ? nv::hybrid::GrantState::Granted : nv::hybrid::GrantState::Denied;
  }
  if (mode == nv::hybrid::AccessMode::Read) {
    std::ifstream f(path, std::ios::binary);
    return f.is_open() ? nv::hybrid::GrantState::Granted : nv::hybrid::GrantState::Denied;
  }
  std::fstream f(path, std::ios::binary | std::ios::in | std::ios::out);
  return f.is_open() ? nv::hybrid::GrantState::Granted : nv::hybrid::GrantState::Denied;
#endif
}

inline void dispatch_local_read_file(
    std::string_view uri,
    const std::function<void(int32_t, std::vector<uint8_t>)>& on_done) {
  try {
    std::filesystem::path path;
    if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
      on_done(rc, {});
      return;
    }
    std::error_code ec;
    const auto st = std::filesystem::status(path, ec);
    if (ec) {
      on_done(map_fs_error_code(ec), {});
      return;
    }
    if (!std::filesystem::exists(st)) {
      on_done(NV_MOD_NOT_FOUND, {});
      return;
    }
    if (std::filesystem::is_directory(st)) {
      on_done(NV_MOD_IO_ERROR, {});
      return;
    }
    errno = 0;
    std::ifstream in(path, std::ios::binary);
    if (!in.is_open()) {
      const int saved_errno = errno;
      on_done(map_errno_status(saved_errno), {});
      return;
    }
    std::vector<uint8_t> bytes;
    if (std::filesystem::is_regular_file(st)) {
      const auto fsize = std::filesystem::file_size(path, ec);
      if (!ec && fsize > 0u && fsize <= static_cast<uintmax_t>(64u * 1024u * 1024u)) {
        bytes.reserve(static_cast<size_t>(fsize));
      }
    }
    char chunk[16384];
    while (in.read(chunk, static_cast<std::streamsize>(sizeof(chunk))) || in.gcount() > 0) {
      const auto n = static_cast<size_t>(in.gcount());
      const auto* raw = reinterpret_cast<const uint8_t*>(chunk);
      bytes.insert(bytes.end(), raw, raw + n);
    }
    if (in.bad()) {
      on_done(NV_MOD_IO_ERROR, {});
      return;
    }
    on_done(NV_MOD_OK, std::move(bytes));
  } catch (...) {
    on_done(NV_MOD_IO_ERROR, {});
  }
}

inline void dispatch_local_write_file(
    std::string_view uri,
    std::span<const uint8_t> data,
    const std::function<void(int32_t)>& on_done) {
  try {
    std::filesystem::path path;
    if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
      on_done(rc);
      return;
    }
    std::error_code ec;
    const auto st = std::filesystem::status(path, ec);
    if (!ec && std::filesystem::is_directory(st)) {
      on_done(NV_MOD_IO_ERROR);
      return;
    }
    errno = 0;
    std::ofstream out(path, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
      const int saved_errno = errno;
      on_done(map_errno_status(saved_errno));
      return;
    }
    if (!data.empty()) {
      out.write(
          reinterpret_cast<const char*>(data.data()), static_cast<std::streamsize>(data.size()));
    }
    out.flush();
    on_done(out.good() ? NV_MOD_OK : NV_MOD_IO_ERROR);
  } catch (...) {
    on_done(NV_MOD_IO_ERROR);
  }
}

inline void dispatch_local_delete_file(
    std::string_view uri, const std::function<void(int32_t)>& on_done) {
  try {
    std::filesystem::path path;
    if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
      on_done(rc);
      return;
    }
    std::error_code ec;
    const auto st = std::filesystem::symlink_status(path, ec);
    if (!ec && std::filesystem::is_directory(st)) {
      on_done(NV_MOD_IO_ERROR);
      return;
    }
    ec.clear();
    const bool removed = std::filesystem::remove(path, ec);
    if (ec) {
      on_done(map_fs_error_code(ec));
      return;
    }
    on_done(removed ? NV_MOD_OK : NV_MOD_NOT_FOUND);
  } catch (...) {
    on_done(NV_MOD_IO_ERROR);
  }
}

inline void dispatch_local_persist_grant(
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    const std::function<void(int32_t, std::string)>& on_done) {
  try {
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
  } catch (...) {
    on_done(NV_MOD_IO_ERROR, {});
  }
}

inline void dispatch_local_resolve_grant(
    std::string_view token, const std::function<void(int32_t, std::string)>& on_done) {
  try {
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
  } catch (...) {
    on_done(NV_MOD_IO_ERROR, {});
  }
}

inline void dispatch_local_check_grant(
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    const std::function<void(int32_t, nv::hybrid::GrantState)>& on_done) {
  try {
    std::filesystem::path path;
    if (const int32_t rc = normalize_uri_to_path(uri, path); rc != NV_MOD_OK) {
      on_done(rc, nv::hybrid::GrantState::Denied);
      return;
    }
    on_done(NV_MOD_OK, check_path_access(path, mode));
  } catch (...) {
    on_done(NV_MOD_IO_ERROR, nv::hybrid::GrantState::Denied);
  }
}

inline void dispatch_local_release_grant(
    std::string_view token, const std::function<void(int32_t)>& on_done) {
  try {
    std::filesystem::path path;
    on_done(normalize_uri_to_path(token, path));
  } catch (...) {
    on_done(NV_MOD_IO_ERROR);
  }
}

}  // namespace nv::filesystem_cxx
