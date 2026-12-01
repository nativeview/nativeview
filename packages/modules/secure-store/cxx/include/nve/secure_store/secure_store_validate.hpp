// Portable key & credential-size validation helpers shared across desktop SecureStore leaves.
#pragma once

#include <nve/host/direct_hybrid.hpp>

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace nve::secure_store_cxx {

/// Shared C-ABI bytes callback collecting secret bytes into a `std::vector<uint8_t>`.
inline void collect_secret_bytes(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  auto* out = static_cast<std::vector<uint8_t>*>(ctx);
  if (ptr != nullptr && len > 0u) {
    out->assign(ptr, ptr + len);
  } else {
    out->clear();
  }
}

/// Windows Credential Manager `CRED_MAX_CREDENTIAL_BLOB_SIZE` (`5 * 512` bytes).
inline constexpr size_t kWin32CredMaxBlobBytes = 2560u;

/// Windows Credential Manager `CRED_MAX_GENERIC_TARGET_NAME_LENGTH` (`32767` UTF-16 code units).
inline constexpr size_t kWin32CredMaxTargetChars = 32767u;

/// Windows Credential Manager `CRED_MAX_USERNAME_LENGTH` (`513` UTF-16 code units).
inline constexpr size_t kWin32CredMaxUsernameChars = 513u;

/// Rejects empty `service`/`account` or embedded NUL bytes with `NVE_MOD_INVALID_ARG`.
inline void validate_secure_store_key(std::string_view service, std::string_view account) {
  if (service.empty()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store service must not be empty");
  }
  if (account.empty()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store account must not be empty");
  }
  if (service.find('\0') != std::string_view::npos || account.find('\0') != std::string_view::npos) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store key must not contain NUL bytes");
  }
}

/// Enforces Win32 `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 B) before touching `CredWriteW`.
inline void validate_win32_secret_size(size_t byte_len) {
  if (byte_len > kWin32CredMaxBlobBytes) {
    throw nve::host::DirectError(
        NVE_MOD_INVALID_ARG,
        "secure store secret exceeds Win32 CRED_MAX_CREDENTIAL_BLOB_SIZE (2560 bytes)");
  }
}

/// Formats the Win32 Credential Manager target name (`nve:<service>/<account>`), matching
/// `packages/modules/secure-store/src/native.rs`.
[[nodiscard]] inline std::string format_win32_cred_target(
    std::string_view service, std::string_view account) {
  validate_secure_store_key(service, account);
  std::string out;
  out.reserve(5u + service.size() + account.size());
  out.append("nve:");
  out.append(service);
  out.push_back('/');
  out.append(account);
  return out;
}

}  // namespace nve::secure_store_cxx
