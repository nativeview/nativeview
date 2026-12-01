#include "NveSecureStoreWin.hpp"

#include "nve_secure_store_win_core.h"

#include <nve/secure_store/secure_store_validate.hpp>

#include <string>

static_assert(NVE_SECURE_STORE_WIN_OK == NVE_MOD_OK);
static_assert(NVE_SECURE_STORE_WIN_OK_NONE == NVE_MOD_OK_NONE);
static_assert(NVE_SECURE_STORE_WIN_UNSUPPORTED == NVE_MOD_UNSUPPORTED);
static_assert(NVE_SECURE_STORE_WIN_PERMISSION_DENIED == NVE_MOD_PERMISSION_DENIED);
static_assert(NVE_SECURE_STORE_WIN_INVALID_ARG == NVE_MOD_INVALID_ARG);
static_assert(NVE_SECURE_STORE_WIN_IO_ERROR == NVE_MOD_IO_ERROR);
static_assert(NVE_SECURE_STORE_WIN_INTERNAL_ERROR == NVE_MOD_INTERNAL_ERROR);
static_assert(NVE_SECURE_STORE_WIN_MAX_BLOB_BYTES == nve::secure_store_cxx::kWin32CredMaxBlobBytes);
static_assert(NVE_SECURE_STORE_WIN_MAX_TARGET_CHARS == nve::secure_store_cxx::kWin32CredMaxTargetChars);
static_assert(NVE_SECURE_STORE_WIN_MAX_USERNAME_CHARS == nve::secure_store_cxx::kWin32CredMaxUsernameChars);

namespace nve::secure_store_win {

namespace {

[[noreturn]] void throw_win_sec_error(const char* op, int32_t rc, uint32_t win_err) {
  std::string msg = std::string(op) + " failed";
  if (win_err != 0u) {
    msg += " (win32 error " + std::to_string(win_err) + ")";
  }
  throw nve::host::DirectError(rc < 0 ? rc : NVE_MOD_INTERNAL_ERROR, std::move(msg));
}

}  // namespace

std::optional<std::vector<uint8_t>> WinSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  std::vector<uint8_t> out;
  uint32_t win_err = 0u;
  const int32_t rc = nve_secure_store_win_get(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &nve::secure_store_cxx::collect_secret_bytes,
      &out,
      &win_err);
  if (rc == NVE_SECURE_STORE_WIN_OK_NONE) return std::nullopt;
  if (rc != NVE_SECURE_STORE_WIN_OK) {
    throw_win_sec_error("Win32 CredReadW", rc, win_err);
  }
  return out;
}

void WinSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  uint32_t win_err = 0u;
  const int32_t rc = nve_secure_store_win_set(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      secret.empty() ? nullptr : secret.data(),
      secret.size(),
      &win_err);
  if (rc != NVE_SECURE_STORE_WIN_OK) {
    throw_win_sec_error("Win32 CredWriteW", rc, win_err);
  }
}

bool WinSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  uint8_t deleted = 0u;
  uint32_t win_err = 0u;
  const int32_t rc = nve_secure_store_win_delete(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &deleted,
      &win_err);
  if (rc != NVE_SECURE_STORE_WIN_OK) {
    throw_win_sec_error("Win32 CredDeleteW", rc, win_err);
  }
  return deleted != 0u;
}

}  // namespace nve::secure_store_win
