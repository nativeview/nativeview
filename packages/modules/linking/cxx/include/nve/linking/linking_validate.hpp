// The `nve_linking::contract` deep-link contract for every C++/ObjC++/JNI Linking leaf: URL
// validation, the bounded per-surface pending queue, and the Win32 scheme policy. Conformance is
// checked against the generated `linking_contract_vectors.generated.hpp`; the caps are the
// generated `deep-link` policy.
#pragma once

#include <nve/host/ascii.hpp>
#include <nve/host/direct_hybrid.hpp>
#include <nve/linking/nve_deep_link_policy.generated.h>

#include <cstddef>
#include <cstdint>
#include <deque>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nve::linking_cxx {

inline constexpr uint32_t kBroadcastSurface = 0u;

[[nodiscard]] constexpr bool is_trim_byte(char c) noexcept {
  return c == ' ' || c == '\t' || c == '\n' || c == '\f' || c == '\r';
}

/// Validates a deep link per the contract (trim `SP HT LF FF CR`; 1..=8 KiB; no byte <= 0x20 or
/// 0x7F; RFC 3986 scheme; non-empty target), returning the trimmed slice. On failure writes a
/// static reason to `*err_msg` (when non-null).
[[nodiscard]] inline std::optional<std::string_view> try_validate_linking_url(
    std::string_view url, const char** err_msg = nullptr) noexcept {
  const auto fail = [err_msg](const char* msg) noexcept -> std::optional<std::string_view> {
    if (err_msg != nullptr) *err_msg = msg;
    return std::nullopt;
  };
  while (!url.empty() && is_trim_byte(url.front())) url.remove_prefix(1u);
  while (!url.empty() && is_trim_byte(url.back())) url.remove_suffix(1u);
  if (url.empty()) return fail("URL must not be empty");
  if (url.size() > NVE_MAX_URL_BYTES) return fail("URL exceeds 8 KiB");
  for (const char c : url) {
    const auto u = static_cast<unsigned char>(c);
    if (u <= 0x20u || u == 0x7Fu) return fail("URL must not contain whitespace or ASCII control characters");
  }
  const size_t colon = url.find(':');
  if (colon == std::string_view::npos) return fail("URL must include a scheme");
  const std::string_view scheme = url.substr(0u, colon);
  bool scheme_ok = !scheme.empty() && nve::host::ascii_alpha(scheme[0]);
  for (size_t i = 1u; scheme_ok && i < scheme.size(); ++i) {
    const char c = scheme[i];
    scheme_ok = nve::host::ascii_alnum(c) || c == '+' || c == '-' || c == '.';
  }
  if (!scheme_ok) return fail("URL scheme must match ALPHA *( ALPHA / DIGIT / \"+\" / \"-\" / \".\" )");
  if (colon + 1u >= url.size()) return fail("URL must include a target after the scheme");
  return url;
}

/// Throwing variant for Direct-FFI ops (`openUrl` / `canOpenUrl`), whose generated glue maps
/// `DirectError` to `NVE_MOD_INVALID_ARG`.
[[nodiscard]] inline std::string_view validate_linking_url(std::string_view url) {
  const char* err = "invalid URL";
  const auto trimmed = try_validate_linking_url(url, &err);
  if (!trimmed.has_value()) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, err);
  return *trimmed;
}

/// Thread-safe bounded FIFO of validated deep links shared by every C++/ObjC++/JNI Linking leaf.
///
/// Every operation is `noexcept` (safe inside GLib / AppKit / JNI callbacks): a URL that fails
/// validation, or an allocation failure, is reported as `false` and leaves the queue unchanged.
class PendingUrlQueue {
 public:
  PendingUrlQueue() = default;
  PendingUrlQueue(const PendingUrlQueue&) = delete;
  PendingUrlQueue& operator=(const PendingUrlQueue&) = delete;

  /// Validates `url` and appends it for `target` (`0` = broadcast), evicting the oldest entry
  /// when full.
  [[nodiscard]] bool try_enqueue(std::string_view url, uint32_t target) noexcept {
    return push(url, target, false);
  }

  /// Launch-URL replay: like `try_enqueue`, but a no-op (still `true`) while the identical
  /// `(target, url)` entry is pending, so a recreated runtime never sees it twice.
  [[nodiscard]] bool try_enqueue_launch(std::string_view url, uint32_t target) noexcept {
    return push(url, target, true);
  }

  /// Pops the oldest entry targeted at `surface_id` or broadcast.
  [[nodiscard]] std::optional<std::string> take(uint32_t surface_id) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    for (auto it = entries_.begin(); it != entries_.end(); ++it) {
      if (it->target == kBroadcastSurface || it->target == surface_id) {
        std::optional<std::string> url(std::move(it->url));
        entries_.erase(it);
        return url;
      }
    }
    return std::nullopt;
  }

  /// Drops every entry targeted at the destroyed `surface_id` (broadcast entries stay).
  void discard_surface(uint32_t surface_id) noexcept {
    if (surface_id == kBroadcastSurface) return;
    std::lock_guard<std::mutex> lock(mu_);
    std::erase_if(entries_, [surface_id](const Entry& e) { return e.target == surface_id; });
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
    uint32_t target = kBroadcastSurface;
    std::string url;
  };

  bool push(std::string_view raw, uint32_t target, bool launch) noexcept {
    const auto url = try_validate_linking_url(raw);
    if (!url.has_value()) return false;
    try {
      std::lock_guard<std::mutex> lock(mu_);
      if (launch) {
        for (const Entry& e : entries_) {
          if (e.target == target && e.url == *url) return true;
        }
      }
      if (entries_.size() >= NVE_MAX_PENDING_URLS) entries_.pop_front();
      entries_.push_back(Entry{target, std::string(*url)});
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
/// `tel`, and registered custom app deep-link schemes (`nve://...`, `myapp://...`).
[[nodiscard]] inline bool is_win32_safe_open_url(std::string_view trimmed_url) noexcept {
  if (trimmed_url.empty() || trimmed_url.size() > NVE_MAX_URL_BYTES) return false;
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
