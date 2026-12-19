// The `nativeview_linking::contract` deep-link contract for every C++/ObjC++/JNI Linking leaf: URL
// validation, the bounded per-surface pending queue, and the Win32 scheme policy. Conformance is
// checked against the generated `linking_contract_vectors.generated.hpp`; the caps are the
// generated `deep-link` policy.
#pragma once

#include <nv/host/ascii.hpp>
#include <nv/host/direct_hybrid.hpp>
#include <nv/linking/nv_deep_link_policy.generated.h>
#include <nv/linking/url_validate_c.h>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nv::linking_cxx {

/// Validates a deep link per `nativeview_linking::contract`, returning the trimmed slice.
/// On failure writes a static reason to `*err_msg` (when non-null).
[[nodiscard]] inline std::optional<std::string_view> try_validate_linking_url(
    std::string_view url, const char** err_msg = nullptr) noexcept {
  size_t start = 0u;
  size_t len = 0u;
  if (nv_linking_c_validate_url(reinterpret_cast<const uint8_t*>(url.data()), url.size(),
                                NV_MAX_URL_BYTES, &start, &len, nullptr) == 0u) {
    if (err_msg != nullptr) *err_msg = "invalid deep-link URL";
    return std::nullopt;
  }
  return url.substr(start, len);
}

/// Throwing variant for Direct-FFI ops (`openUrl` / `canOpenUrl`), whose generated glue maps
/// `DirectError` to `NV_MOD_INVALID_ARG`.
[[nodiscard]] inline std::string_view validate_linking_url(std::string_view url) {
  const char* err = "invalid URL";
  const auto trimmed = try_validate_linking_url(url, &err);
  if (!trimmed.has_value()) throw nv::host::DirectError(NV_MOD_INVALID_ARG, err);
  return *trimmed;
}

/// Thread-safe bounded FIFO of validated deep links (standalone, zero `libnv_runtime` link
/// dependency). Every operation is `noexcept` (safe inside GLib / AppKit / JNI callbacks).
class LinkingQueue {
 public:
  /// Bounded FIFO capacity enforced by `nv_deep_link_policy`.
  [[nodiscard]] static constexpr size_t capacity() noexcept { return NV_MAX_PENDING_URLS; }

  LinkingQueue() noexcept = default;

  [[nodiscard]] bool try_enqueue(std::string_view url, uint32_t target) noexcept {
    return enqueue_impl(url, target, false);
  }

  [[nodiscard]] bool try_enqueue_launch(std::string_view url, uint32_t target) noexcept {
    return enqueue_impl(url, target, true);
  }

  [[nodiscard]] std::optional<std::string> take(uint32_t surface_id) noexcept {
    try {
      std::lock_guard<std::mutex> lock(mu_);
      for (auto it = entries_.begin(); it != entries_.end(); ++it) {
        if (it->target == 0u || it->target == surface_id) {
          std::string out = std::move(it->url);
          entries_.erase(it);
          return out;
        }
      }
      return std::nullopt;
    } catch (...) {
      return std::nullopt;
    }
  }

  void discard_surface(uint32_t surface_id) noexcept {
    if (surface_id == 0u) return;
    try {
      std::lock_guard<std::mutex> lock(mu_);
      entries_.erase(
          std::remove_if(entries_.begin(), entries_.end(),
                         [surface_id](const Entry& e) { return e.target == surface_id; }),
          entries_.end());
    } catch (...) {
    }
  }

  [[nodiscard]] size_t size() const noexcept {
    try {
      std::lock_guard<std::mutex> lock(mu_);
      return entries_.size();
    } catch (...) {
      return 0u;
    }
  }

  void clear() noexcept {
    try {
      std::lock_guard<std::mutex> lock(mu_);
      entries_.clear();
    } catch (...) {
    }
  }

 private:
  struct Entry {
    uint32_t target;
    std::string url;
  };

  [[nodiscard]] bool enqueue_impl(std::string_view url, uint32_t target, bool is_launch) noexcept {
    const auto trimmed = try_validate_linking_url(url);
    if (!trimmed.has_value()) return false;
    try {
      std::lock_guard<std::mutex> lock(mu_);
      if (is_launch) {
        for (const auto& e : entries_) {
          if (e.target == target && e.url == *trimmed) return true;
        }
      }
      if (entries_.size() >= NV_MAX_PENDING_URLS) {
        entries_.pop_front();
      }
      entries_.push_back(Entry{target, std::string(*trimmed)});
      return true;
    } catch (...) {
      return false;
    }
  }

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
/// `tel`, and registered custom app deep-link schemes (`nv://...`, `myapp://...`).
[[nodiscard]] inline bool is_win32_safe_open_url(std::string_view trimmed_url) noexcept {
  if (trimmed_url.empty() || trimmed_url.size() > NV_MAX_URL_BYTES) return false;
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
    if (nv::host::ascii_iequals(scheme, denied)) return false;
  }

  // Reject backslashes before query/fragment to prevent UNC/local path execution via ShellExecuteW.
  const size_t stop = rest.find_first_of("?#");
  const std::string_view before_query = stop == std::string_view::npos ? rest : rest.substr(0u, stop);
  if (before_query.find('\\') != std::string_view::npos) return false;

  if (nv::host::ascii_iequals(scheme, "http") || nv::host::ascii_iequals(scheme, "https")) {
    return rest.size() > 2u && rest[0] == '/' && rest[1] == '/' && rest[2] != '/' && rest[2] != '\\';
  }
  return true;
}

}  // namespace nv::linking_cxx
