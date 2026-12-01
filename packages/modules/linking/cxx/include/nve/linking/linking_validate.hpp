// The `nve_linking::contract` deep-link contract for every C++/ObjC++/JNI Linking leaf: URL
// validation, the bounded per-surface pending queue, and the Win32 scheme policy. Conformance is
// checked against the generated `linking_contract_vectors.generated.hpp`; the caps are the
// generated `deep-link` policy.
#pragma once

#include <nve/host/ascii.hpp>
#include <nve/host/direct_hybrid.hpp>
#include <nve/host/linking_queue_abi.h>
#include <nve/linking/nve_deep_link_policy.generated.h>

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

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

/// Thread-safe bounded FIFO of validated deep links backed by `nve_linking_queue_*` in
/// `libnve_runtime`. Every operation is `noexcept` (safe inside GLib / AppKit / JNI callbacks).
class PendingUrlQueue {
 public:
  PendingUrlQueue() noexcept : queue_(nve_linking_queue_create()) {}
  ~PendingUrlQueue() noexcept {
    if (queue_ != nullptr) {
      nve_linking_queue_destroy(queue_);
      queue_ = nullptr;
    }
  }
  PendingUrlQueue(const PendingUrlQueue&) = delete;
  PendingUrlQueue& operator=(const PendingUrlQueue&) = delete;

  [[nodiscard]] bool try_enqueue(std::string_view url, uint32_t target) noexcept {
    return queue_ != nullptr &&
           nve_linking_queue_enqueue(queue_, target, reinterpret_cast<const uint8_t*>(url.data()),
                                     url.size(), 0u) != 0u;
  }

  [[nodiscard]] bool try_enqueue_launch(std::string_view url, uint32_t target) noexcept {
    return queue_ != nullptr &&
           nve_linking_queue_enqueue(queue_, target, reinterpret_cast<const uint8_t*>(url.data()),
                                     url.size(), 1u) != 0u;
  }

  [[nodiscard]] std::optional<std::string> take(uint32_t surface_id) noexcept {
    if (queue_ == nullptr) return std::nullopt;
    uint8_t buf[NVE_LINKING_MAX_URL_BYTES];
    size_t len = 0u;
    if (nve_linking_queue_take(queue_, surface_id, buf, sizeof(buf), &len) == 0u) {
      return std::nullopt;
    }
    try {
      return std::string(reinterpret_cast<const char*>(buf), len);
    } catch (...) {
      return std::nullopt;
    }
  }

  void discard_surface(uint32_t surface_id) noexcept {
    if (queue_ != nullptr) nve_linking_queue_discard_surface(queue_, surface_id);
  }

  [[nodiscard]] size_t size() const noexcept {
    return queue_ != nullptr ? nve_linking_queue_len(queue_) : 0u;
  }

  void clear() noexcept {
    if (queue_ != nullptr) nve_linking_queue_clear(queue_);
  }

 private:
  NveLinkingQueue* queue_ = nullptr;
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
