// Portable URL validation, bounded pending deep-link queue, and Win32 scheme policy helpers shared
// by desktop, Apple, and Android C++ Linking leaves.
#pragma once

#include <nve/host/ascii.hpp>
#include <nve/host/direct_hybrid.hpp>

#include <cstdint>
#include <deque>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nve::linking_cxx {

[[nodiscard]] inline std::string_view trim_ascii_ws(std::string_view s) noexcept {
  while (!s.empty() &&
         (s.front() == ' ' || s.front() == '\t' || s.front() == '\r' || s.front() == '\n')) {
    s.remove_prefix(1u);
  }
  while (!s.empty() &&
         (s.back() == ' ' || s.back() == '\t' || s.back() == '\r' || s.back() == '\n')) {
    s.remove_suffix(1u);
  }
  return s;
}

/// Non-throwing URL validation matching `nve_host_services::validate_url`.
/// On failure writes a static reason to `*err_msg` (when non-null) and returns `std::nullopt`.
[[nodiscard]] inline std::optional<std::string_view> try_validate_linking_url(
    std::string_view url, const char** err_msg = nullptr) noexcept {
  const auto fail = [err_msg](const char* msg) noexcept -> std::optional<std::string_view> {
    if (err_msg != nullptr) *err_msg = msg;
    return std::nullopt;
  };
  const std::string_view trimmed = trim_ascii_ws(url);
  if (trimmed.empty()) {
    return fail("URL must not be empty");
  }
  for (const char c : trimmed) {
    const auto u = static_cast<unsigned char>(c);
    if (u < 0x20u || u == 0x7Fu) {
      return fail("URL must not contain ASCII control characters");
    }
  }
  const size_t colon = trimmed.find(':');
  if (colon == std::string_view::npos || colon == 0u || colon + 1u >= trimmed.size()) {
    return fail("URL must include a non-empty scheme and target");
  }
  const std::string_view scheme = trimmed.substr(0u, colon);
  if (!nve::host::ascii_alpha(scheme[0])) {
    return fail("URL scheme must start with an ASCII letter");
  }
  for (size_t i = 1u; i < scheme.size(); ++i) {
    const char c = scheme[i];
    if (!nve::host::ascii_alnum(c) && c != '+' && c != '-' && c != '.') {
      return fail("URL scheme contains invalid character");
    }
  }
  return trimmed;
}

/// Validates a non-empty RFC 3986-scheme URL without ASCII control characters (matching
/// `nve_host_services::validate_url`), returning the trimmed slice or throwing `DirectError`.
[[nodiscard]] inline std::string_view validate_linking_url(std::string_view url) {
  const char* err = "invalid URL";
  const auto trimmed = try_validate_linking_url(url, &err);
  if (!trimmed.has_value()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, err);
  }
  return *trimmed;
}

/// Thread-safe bounded FIFO deep-link queue shared by all C++/ObjC++/JNI Linking leaves.
///
/// Validates URLs via `validate_linking_url`, caps retention at `kMaxCapacity` (16, evicting the
/// oldest entry on overflow), tags each entry with `target_surface_id` (`0` = broadcast/any
/// surface), and pops the first entry where `target == 0 || target == surface_id`.
class PendingUrlQueue {
 public:
  static constexpr size_t kMaxCapacity = 16u;

  PendingUrlQueue() = default;
  PendingUrlQueue(const PendingUrlQueue&) = delete;
  PendingUrlQueue& operator=(const PendingUrlQueue&) = delete;

  /// Validates `url` via `validate_linking_url` (throwing `DirectError(NVE_MOD_INVALID_ARG)` on
  /// malformed input) and appends `(target_surface_id, trimmed)` to the FIFO queue.
  std::string enqueue(std::string_view url, uint32_t target_surface_id = 0u) {
    const std::string_view validated = validate_linking_url(url);
    std::string owned(validated);
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (entries_.size() >= kMaxCapacity) {
        entries_.pop_front();
      }
      entries_.push_back(Entry{target_surface_id, owned});
    }
    return owned;
  }

  /// Non-throwing variant: returns the validated trimmed URL on success, `std::nullopt` if invalid.
  [[nodiscard]] std::optional<std::string> try_enqueue(
      std::string_view url, uint32_t target_surface_id = 0u) noexcept {
    const auto validated = try_validate_linking_url(url);
    if (!validated.has_value()) return std::nullopt;
    try {
      std::string owned(*validated);
      std::lock_guard<std::mutex> lock(mu_);
      if (entries_.size() >= kMaxCapacity) {
        entries_.pop_front();
      }
      entries_.push_back(Entry{target_surface_id, owned});
      return owned;
    } catch (...) {
      return std::nullopt;
    }
  }

  /// Atomically pops the oldest entry matching `entry.target_surface_id == 0 || == surface_id`.
  [[nodiscard]] std::optional<std::string> take(uint32_t surface_id = 0u) {
    std::lock_guard<std::mutex> lock(mu_);
    for (auto it = entries_.begin(); it != entries_.end(); ++it) {
      if (it->target_surface_id == 0u || it->target_surface_id == surface_id) {
        std::string url = std::move(it->url);
        entries_.erase(it);
        return url;
      }
    }
    return std::nullopt;
  }

  [[nodiscard]] std::optional<std::string> take(NveSurfaceToken surface) {
    return take(surface.surface_id);
  }

  [[nodiscard]] size_t size() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return entries_.size();
  }

  void clear() noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    entries_.clear();
  }

 private:
  struct Entry {
    uint32_t target_surface_id = 0u;
    std::string url;
  };

  mutable std::mutex mu_;
  std::deque<Entry> entries_;
};

/// Returns the RFC 3986 scheme prefix of an already-validated URL slice.
[[nodiscard]] inline std::string_view extract_url_scheme(std::string_view trimmed_url) noexcept {
  const size_t colon = trimmed_url.find(':');
  return colon == std::string_view::npos ? std::string_view{} : trimmed_url.substr(0u, colon);
}

/// Strict scheme allow/deny gate for Win32 `ShellExecuteW` and `AssocQueryStringW`:
/// rejects single-letter Windows drive prefixes (`C:\...`), `file:`, script/shell schemes,
/// UNC/backslash injection, and malformed `http(s)` authorities while allowing `http(s)`, `mailto`,
/// `tel`, and registered custom app deep-link schemes (`nve://...`, `myapp://...`).
[[nodiscard]] inline bool is_win32_safe_open_url(std::string_view trimmed_url) noexcept {
  if (trimmed_url.empty() || trimmed_url.size() > 8192u) return false;
  // Reject quotes and ASCII whitespace to prevent `%1` command-line argument injection against
  // registered Windows protocol handlers invoked via `ShellExecuteW`.
  for (const char c : trimmed_url) {
    const auto u = static_cast<unsigned char>(c);
    if (u <= 0x20u || u == 0x7Fu || c == '"') return false;
  }
  const std::string_view scheme = extract_url_scheme(trimmed_url);
  if (scheme.size() < 2u) return false;  // rejects drive letters like `C:\cmd.exe`
  const std::string_view rest = trimmed_url.substr(scheme.size() + 1u);
  if (rest.empty()) return false;

  static constexpr std::string_view kDeniedSchemes[] = {
      "file",        "javascript",      "vbscript",      "data",        "cmd",
      "shell",       "ms-msdt",         "search",        "search-ms",   "ms-cxh",
      "ms-officecmd","ms-appinstaller", "ms-word",       "ms-excel",    "ms-powerpoint",
      "ms-access",   "ms-visio",        "ms-project",    "mhtml",       "jscript",
      "wsh",         "powershell",
  };
  for (const std::string_view denied : kDeniedSchemes) {
    if (nve::host::ascii_iequals(scheme, denied)) return false;
  }

  // Reject backslashes before query/fragment to prevent UNC/local path execution via ShellExecuteW.
  const size_t stop = rest.find_first_of("?#");
  const std::string_view before_query = stop == std::string_view::npos ? rest : rest.substr(0u, stop);
  if (before_query.find('\\') != std::string_view::npos) return false;

  if (nve::host::ascii_iequals(scheme, "http") || nve::host::ascii_iequals(scheme, "https")) {
    return rest.size() > 2u && rest[0] == '/' && rest[1] == '/' && rest[2] != '/' && rest[2] != '\\';
  }
  return true;
}

}  // namespace nve::linking_cxx
