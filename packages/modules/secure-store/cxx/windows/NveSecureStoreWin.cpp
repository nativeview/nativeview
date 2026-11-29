#include "NveSecureStoreWin.hpp"

#include <nve/host/utf16.hpp>
#include <nve/secure_store/secure_store_validate.hpp>

#include <cstring>
#include <string>

#if defined(_WIN32)
#include <windows.h>
#include <wincred.h>
#endif

namespace nve::secure_store_win {

namespace {

std::u16string encode_validated_target_u16(std::string_view service, std::string_view account) {
  const std::string target = nve::secure_store_cxx::format_win32_cred_target(service, account);
  const auto u16 = nve::host::utf8_to_utf16(target);
  if (!u16.has_value()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store target is not valid UTF-8");
  }
  if (u16->size() > nve::secure_store_cxx::kWin32CredMaxTargetChars) {
    throw nve::host::DirectError(
        NVE_MOD_INVALID_ARG, "secure store target exceeds Win32 CRED_MAX_GENERIC_TARGET_NAME_LENGTH");
  }
  return *u16;
}

std::u16string encode_validated_username_u16(std::string_view account) {
  const auto user_u16 = nve::host::utf8_to_utf16(account);
  if (!user_u16.has_value()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store account is not valid UTF-8");
  }
  if (user_u16->size() > nve::secure_store_cxx::kWin32CredMaxUsernameChars) {
    throw nve::host::DirectError(
        NVE_MOD_INVALID_ARG, "secure store account exceeds Win32 CRED_MAX_USERNAME_LENGTH");
  }
  return *user_u16;
}

}  // namespace

#if defined(_WIN32)

namespace {

struct CredGuard final {
  PCREDENTIALW ptr = nullptr;
  ~CredGuard() noexcept {
    if (ptr != nullptr) ::CredFree(ptr);
  }
  CredGuard() = default;
  CredGuard(const CredGuard&) = delete;
  CredGuard& operator=(const CredGuard&) = delete;
};

struct SecureBlobScrubber final {
  std::vector<uint8_t>& blob;
  explicit SecureBlobScrubber(std::vector<uint8_t>& b) noexcept : blob(b) {}
  ~SecureBlobScrubber() noexcept {
    if (!blob.empty()) ::SecureZeroMemory(blob.data(), blob.size());
  }
  SecureBlobScrubber(const SecureBlobScrubber&) = delete;
  SecureBlobScrubber& operator=(const SecureBlobScrubber&) = delete;
};

[[noreturn]] void throw_win32_cred_error(const char* op, DWORD err) {
  const int32_t code = (err == ERROR_ACCESS_DENIED) ? NVE_MOD_PERMISSION_DENIED : NVE_MOD_IO_ERROR;
  throw nve::host::DirectError(code, std::string(op) + " failed: " + std::to_string(err));
}

}  // namespace

std::optional<std::vector<uint8_t>> WinSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  const std::u16string target_u16 = encode_validated_target_u16(service, account);
  const std::wstring target(reinterpret_cast<const wchar_t*>(target_u16.data()), target_u16.size());
  CredGuard cred;
  if (::CredReadW(target.c_str(), CRED_TYPE_GENERIC, 0u, &cred.ptr) == FALSE) {
    const DWORD err = ::GetLastError();
    if (err == ERROR_NOT_FOUND) return std::nullopt;
    throw_win32_cred_error("Win32 CredReadW", err);
  }
  if (cred.ptr == nullptr || cred.ptr->CredentialBlob == nullptr ||
      cred.ptr->CredentialBlobSize == 0u) {
    return std::vector<uint8_t>{};
  }
  std::vector<uint8_t> out(cred.ptr->CredentialBlobSize);
  std::memcpy(out.data(), cred.ptr->CredentialBlob, cred.ptr->CredentialBlobSize);
  return out;
}

void WinSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  const std::u16string target_u16 = encode_validated_target_u16(service, account);
  nve::secure_store_cxx::validate_win32_secret_size(secret.size());
  const std::u16string user_u16 = encode_validated_username_u16(account);

  std::wstring target(reinterpret_cast<const wchar_t*>(target_u16.data()), target_u16.size());
  std::wstring user(reinterpret_cast<const wchar_t*>(user_u16.data()), user_u16.size());
  std::vector<uint8_t> blob(secret.begin(), secret.end());
  SecureBlobScrubber scrub{blob};

  CREDENTIALW cred{};
  cred.Type = CRED_TYPE_GENERIC;
  cred.TargetName = target.data();
  cred.CredentialBlobSize = static_cast<DWORD>(blob.size());
  cred.CredentialBlob = blob.empty() ? nullptr : blob.data();
  cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
  cred.UserName = user.data();

  if (::CredWriteW(&cred, 0u) == FALSE) {
    throw_win32_cred_error("Win32 CredWriteW", ::GetLastError());
  }
}

bool WinSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  const std::u16string target_u16 = encode_validated_target_u16(service, account);
  const std::wstring target(reinterpret_cast<const wchar_t*>(target_u16.data()), target_u16.size());
  if (::CredDeleteW(target.c_str(), CRED_TYPE_GENERIC, 0u) != FALSE) {
    return true;
  }
  const DWORD err = ::GetLastError();
  if (err == ERROR_NOT_FOUND) return false;
  throw_win32_cred_error("Win32 CredDeleteW", err);
}

#else

std::optional<std::vector<uint8_t>> WinSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  (void)encode_validated_target_u16(service, account);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 Credential Manager requires Windows");
}

void WinSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  (void)encode_validated_target_u16(service, account);
  nve::secure_store_cxx::validate_win32_secret_size(secret.size());
  (void)encode_validated_username_u16(account);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 Credential Manager requires Windows");
}

bool WinSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  (void)encode_validated_target_u16(service, account);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 Credential Manager requires Windows");
}

#endif

}  // namespace nve::secure_store_win
