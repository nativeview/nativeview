// Shared portable C++20 RAII wrapper and canonical URI classifier over `nv/companion/api.h`.
// Used by both `packages/framework/companion/windows` and `packages/framework/companion/gtk`
// to keep C ABI marshaling, error retrieval, and URI routing single-sourced.
#pragma once

#include <nv/companion/api.h>

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nv::companion {

/// Maximum accepted raw Companion URI byte length (matches `MAX_COMPANION_URI_BYTES` in `uri.rs`).
inline constexpr size_t kMaxUriBytes = 8u * 1024u;

/// Host-menu / keyboard-accelerator actions shared across desktop Companion shells.
enum class CompanionAction : uint8_t {
  DevSheet = 1u,
  Reload = 2u,
  ReturnHome = 3u,
};

/// Zero-allocation classification of an incoming Companion URI (mirrors `UriSchemeKind` in `uri.rs`).
enum class UriKind : uint8_t {
  Unknown = 0u,
  NvHome = 1u,
  NvOpen = 2u,
  NvPair = 3u,
  Https = 4u,
  Http = 5u,
};

namespace detail {

[[nodiscard]] inline constexpr char ascii_lower(char c) noexcept {
  return (c >= 'A' && c <= 'Z') ? static_cast<char>(c + ('a' - 'A')) : c;
}

[[nodiscard]] inline constexpr bool ascii_iequals(std::string_view a, std::string_view b) noexcept {
  if (a.size() != b.size()) return false;
  for (size_t i = 0u; i < a.size(); ++i) {
    if (ascii_lower(a[i]) != ascii_lower(b[i])) return false;
  }
  return true;
}

[[nodiscard]] inline constexpr std::optional<std::string_view> strip_ascii_prefix(
    std::string_view s, std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return std::nullopt;
  if (!ascii_iequals(s.substr(0u, prefix.size()), prefix)) return std::nullopt;
  return s.substr(prefix.size());
}

[[nodiscard]] inline constexpr std::string_view trim_ascii_ws(std::string_view s) noexcept {
  while (!s.empty() && (s.front() == ' ' || s.front() == '\t' || s.front() == '\r' || s.front() == '\n')) {
    s.remove_prefix(1u);
  }
  while (!s.empty() && (s.back() == ' ' || s.back() == '\t' || s.back() == '\r' || s.back() == '\n')) {
    s.remove_suffix(1u);
  }
  return s;
}

[[nodiscard]] inline NvStrSlice to_str_slice(std::string_view sv) noexcept {
  return NvStrSlice{
      sv.empty() ? nullptr : reinterpret_cast<const uint8_t*>(sv.data()),
      sv.size(),
  };
}

[[nodiscard]] inline std::string_view strip_trailing_separators(std::string_view path) noexcept {
  while (path.size() > 1u && (path.back() == '/' || path.back() == '\\')) {
    if (path.size() == 3u && path[1] == ':' && (path[2] == '\\' || path[2] == '/')) break;
    path.remove_suffix(1u);
  }
  return path;
}

}  // namespace detail

/// Classifies the leading scheme/command of `raw` with zero heap allocations.
[[nodiscard]] inline constexpr UriKind classify_uri(std::string_view raw) noexcept {
  const std::string_view trimmed = detail::trim_ascii_ws(raw);
  if (trimmed.empty() || trimmed.size() > kMaxUriBytes) return UriKind::Unknown;

  if (const auto rest = detail::strip_ascii_prefix(trimmed, "nv://"); rest.has_value()) {
    size_t end = rest->find_first_of("/?#");
    const std::string_view host = end == std::string_view::npos ? *rest : rest->substr(0u, end);
    if (detail::ascii_iequals(host, "home")) return UriKind::NvHome;
    if (detail::ascii_iequals(host, "open")) return UriKind::NvOpen;
    if (detail::ascii_iequals(host, "pair")) return UriKind::NvPair;
    return UriKind::Unknown;
  }
  if (detail::strip_ascii_prefix(trimmed, "https://").has_value()) return UriKind::Https;
  if (detail::strip_ascii_prefix(trimmed, "http://").has_value()) return UriKind::Http;
  return UriKind::Unknown;
}

/// Returns true when `raw` is a Companion-routable URI (`nv://home`, `nv://open`, `nv://pair`,
/// `https://`, or `http://` when `allow_local_dev` is enabled).
[[nodiscard]] inline constexpr bool is_routable_uri(
    std::string_view raw, bool allow_local_dev = true) noexcept {
  switch (classify_uri(raw)) {
    case UriKind::NvHome:
    case UriKind::NvOpen:
    case UriKind::NvPair:
    case UriKind::Https:
      return true;
    case UriKind::Http:
      return allow_local_dev;
    case UriKind::Unknown:
      return false;
  }
  return false;
}

/// Enables local dev mode (`http://` loopback loading) for an explicit override or a truthy
/// `NV_COMPANION_ALLOW_LOCAL_DEV` value read by the platform bridge.
[[nodiscard]] inline bool resolve_allow_local_dev(
    std::optional<bool> override_val, const auto& read_env) {
  if (override_val.has_value()) return *override_val;
  const auto raw = read_env("NV_COMPANION_ALLOW_LOCAL_DEV");
  const std::string_view v = detail::trim_ascii_ws(raw);
  return v == "1" || detail::ascii_iequals(v, "true") || detail::ascii_iequals(v, "yes");
}

/// Copies the calling thread's last `nv_companion_*` error message into a `std::string`.
[[nodiscard]] inline std::string last_error() {
  uint8_t stack_buf[512];
  const size_t full_len = nv_companion_last_error(stack_buf, sizeof(stack_buf));
  if (full_len == 0u) return {};
  if (full_len < sizeof(stack_buf)) {
    return std::string(reinterpret_cast<const char*>(stack_buf), full_len);
  }
  std::string out(full_len + 1u, '\0');
  const size_t got = nv_companion_last_error(reinterpret_cast<uint8_t*>(out.data()), out.size());
  out.resize(got < out.size() ? got : full_len);
  return out;
}

/// Move-only RAII wrapper around `NvCompanion*` (`nv_companion_*` C ABI).
class Session {
 public:
  Session() noexcept = default;
  ~Session() noexcept { reset(); }
  Session(const Session&) = delete;
  Session& operator=(const Session&) = delete;

  Session(Session&& other) noexcept : handle_(std::exchange(other.handle_, nullptr)) {}
  Session& operator=(Session&& other) noexcept {
    if (this != &other) {
      reset();
      handle_ = std::exchange(other.handle_, nullptr);
    }
    return *this;
  }

  /// Creates a Companion controller backed by `data_root_utf8` (empty = in-memory).
  [[nodiscard]] static std::optional<Session> create(
      std::string_view data_root_utf8, bool allow_local_dev = false,
      std::string* out_error = nullptr) {
    NvCompanion* raw_handle = nv_companion_create(
        detail::to_str_slice(data_root_utf8), allow_local_dev ? 1u : 0u);
    if (raw_handle == nullptr) {
      if (out_error != nullptr) *out_error = last_error();
      return std::nullopt;
    }
    return Session(raw_handle);
  }

  void reset() noexcept {
    if (handle_ != nullptr) {
      nv_companion_destroy(handle_);
      handle_ = nullptr;
    }
  }

  [[nodiscard]] bool valid() const noexcept { return handle_ != nullptr; }
  [[nodiscard]] NvCompanion* raw() const noexcept { return handle_; }

  [[nodiscard]] bool attach_primary(
      NvRuntimeHandle primary_runtime, std::string* out_error = nullptr) {
    return check_status(nv_companion_attach_primary(handle_, primary_runtime), out_error);
  }

  [[nodiscard]] bool attach_dev_sheet(
      NvRuntimeHandle dev_sheet_runtime, std::string* out_error = nullptr) {
    return check_status(nv_companion_attach_dev_sheet(handle_, dev_sheet_runtime), out_error);
  }

  [[nodiscard]] bool detach_dev_sheet(std::string* out_error = nullptr) {
    return attach_dev_sheet(nullptr, out_error);
  }

  [[nodiscard]] bool open_url(std::string_view url_utf8, std::string* out_error = nullptr) {
    return check_status(nv_companion_open_url(handle_, detail::to_str_slice(url_utf8)), out_error);
  }

  [[nodiscard]] bool go_home(std::string* out_error = nullptr) {
    return check_status(nv_companion_go_home(handle_), out_error);
  }

  [[nodiscard]] bool reload(std::string* out_error = nullptr) {
    return check_status(nv_companion_reload(handle_), out_error);
  }

  [[nodiscard]] bool is_guest_active() const noexcept {
    return handle_ != nullptr && nv_companion_is_guest_active(handle_) != 0u;
  }

  [[nodiscard]] int32_t poll(std::string* out_error = nullptr) {
    const int32_t rc = nv_companion_poll(handle_);
    if (rc < 0 && out_error != nullptr) *out_error = last_error();
    return rc;
  }

  void set_wake_callback(void (*callback)(void*), void* user_data) noexcept {
    if (handle_ != nullptr) {
      (void)nv_companion_set_wake_callback(handle_, callback, user_data);
    }
  }

 private:
  explicit Session(NvCompanion* h) noexcept : handle_(h) {}

  [[nodiscard]] static bool check_status(int32_t status, std::string* out_error) {
    if (status == NV_RUNTIME_OK) return true;
    if (out_error != nullptr) *out_error = last_error();
    return false;
  }

  NvCompanion* handle_ = nullptr;
};

}  // namespace nv::companion
