// Portable URL validation and launch-argument deep-link helpers shared by desktop Linking leaves.
#pragma once

#include <nve/host/ascii.hpp>
#include <nve/host/direct_hybrid.hpp>

#include <optional>
#include <span>
#include <string>
#include <string_view>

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

/// Validates a non-empty RFC 3986-scheme URL without ASCII control characters (matching
/// `nve_host_services::validate_url`), returning the trimmed slice or throwing `DirectError`.
[[nodiscard]] inline std::string_view validate_linking_url(std::string_view url) {
  const std::string_view trimmed = trim_ascii_ws(url);
  if (trimmed.empty()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL must not be empty");
  }
  for (const char c : trimmed) {
    const auto u = static_cast<unsigned char>(c);
    if (u < 0x20u || u == 0x7Fu) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL must not contain ASCII control characters");
    }
  }
  const size_t colon = trimmed.find(':');
  if (colon == std::string_view::npos || colon == 0u || colon + 1u >= trimmed.size()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL must include a non-empty scheme and target");
  }
  const std::string_view scheme = trimmed.substr(0u, colon);
  if (!nve::host::ascii_alpha(scheme[0])) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL scheme must start with an ASCII letter");
  }
  for (size_t i = 1u; i < scheme.size(); ++i) {
    const char c = scheme[i];
    if (!nve::host::ascii_alnum(c) && c != '+' && c != '-' && c != '.') {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL scheme contains invalid character");
    }
  }
  return trimmed;
}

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
  const std::string_view scheme = extract_url_scheme(trimmed_url);
  if (scheme.size() < 2u) return false;  // rejects drive letters like `C:\cmd.exe`
  const std::string_view rest = trimmed_url.substr(scheme.size() + 1u);
  if (rest.empty()) return false;

  static constexpr std::string_view kDeniedSchemes[] = {
      "file",      "javascript", "vbscript", "data",    "cmd",
      "shell",     "ms-msdt",    "search-ms", "ms-cxh", "mhtml",
      "jscript",   "wsh",        "powershell",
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

/// Extracts a launch deep-link URI from command-line arguments (skipping NVE host flags and their
/// values); returns `std::nullopt` when no valid multi-char-scheme URI argument was passed.
[[nodiscard]] inline std::optional<std::string> extract_initial_url_from_args(
    std::span<const std::string_view> args) {
  static constexpr std::string_view kValueFlags[] = {
      "--dylib",          "--pair",           "--pair-token", "--pair-transport",
      "--state",          "--schema-version", "--width",      "--height",
      "--screenshot",     "--scale",
  };
  for (size_t i = 1u; i < args.size(); ++i) {
    const std::string_view arg = args[i];
    if (arg.empty()) continue;
    bool takes_value = false;
    for (const std::string_view flag : kValueFlags) {
      if (arg == flag) {
        takes_value = true;
        break;
      }
    }
    if (takes_value) {
      ++i;  // skip flag's value
      continue;
    }
    if (arg.front() == '-') continue;
    try {
      const std::string_view valid = validate_linking_url(arg);
      if (extract_url_scheme(valid).size() >= 2u) {
        return std::string(valid);
      }
    } catch (...) {
    }
  }
  return std::nullopt;
}

}  // namespace nve::linking_cxx
