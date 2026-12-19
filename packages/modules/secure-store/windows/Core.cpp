#include <nv/secure_store/windows/host.hpp>

#include "core.h"

#include <nv/secure_store/validate.hpp>

#include <string>

static_assert(NV_SECURE_STORE_WIN_OK == NV_MOD_OK);
static_assert(NV_SECURE_STORE_WIN_OK_NONE == NV_MOD_OK_NONE);
static_assert(NV_SECURE_STORE_WIN_UNSUPPORTED == NV_MOD_UNSUPPORTED);
static_assert(NV_SECURE_STORE_WIN_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED);
static_assert(NV_SECURE_STORE_WIN_INVALID_ARG == NV_MOD_INVALID_ARG);
static_assert(NV_SECURE_STORE_WIN_IO_ERROR == NV_MOD_IO_ERROR);
static_assert(NV_SECURE_STORE_WIN_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR);
static_assert(NV_SECURE_STORE_WIN_MAX_BLOB_BYTES == nv::secure_store_cxx::kWin32CredMaxBlobBytes);
static_assert(NV_SECURE_STORE_WIN_MAX_TARGET_CHARS == nv::secure_store_cxx::kWin32CredMaxTargetChars);
static_assert(NV_SECURE_STORE_WIN_MAX_USERNAME_CHARS == nv::secure_store_cxx::kWin32CredMaxUsernameChars);

namespace nv::secure_store_win {

namespace {

[[noreturn]] void throw_win_sec_error(const char* op, int32_t rc, uint32_t win_err) {
  std::string msg = std::string(op) + " failed";
  if (win_err != 0u) {
    msg += " (win32 error " + std::to_string(win_err) + ")";
  }
  throw nv::host::DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, std::move(msg));
}

}  // namespace

std::optional<std::vector<uint8_t>> WinSecureStoreHost::get(
    NvSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  std::vector<uint8_t> out;
  uint32_t win_err = 0u;
  const int32_t rc = nv_secure_store_win_get(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &nv::secure_store_cxx::collect_secret_bytes,
      &out,
      &win_err);
  if (rc == NV_SECURE_STORE_WIN_OK_NONE) return std::nullopt;
  if (rc != NV_SECURE_STORE_WIN_OK) {
    throw_win_sec_error("Win32 CredReadW", rc, win_err);
  }
  return out;
}

void WinSecureStoreHost::set(
    NvSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  uint32_t win_err = 0u;
  const int32_t rc = nv_secure_store_win_set(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      secret.empty() ? nullptr : secret.data(),
      secret.size(),
      &win_err);
  if (rc != NV_SECURE_STORE_WIN_OK) {
    throw_win_sec_error("Win32 CredWriteW", rc, win_err);
  }
}

bool WinSecureStoreHost::delete_(
    NvSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  uint8_t deleted = 0u;
  uint32_t win_err = 0u;
  const int32_t rc = nv_secure_store_win_delete(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &deleted,
      &win_err);
  if (rc != NV_SECURE_STORE_WIN_OK) {
    throw_win_sec_error("Win32 CredDeleteW", rc, win_err);
  }
  return deleted != 0u;
}

namespace {
struct SecureStoreWinAutoRegister {
  SecureStoreWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::SecureStoreProvider>(
        nv::hybrid::SecureStoreClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::SecureStoreProvider> {
          return std::make_shared<WinSecureStoreHost>();
        });
  }
};
const SecureStoreWinAutoRegister g_secure_store_win_autoregister{};
}  // namespace

}  // namespace nv::secure_store_win

extern "C" void nv_secure_store_win_autoregister_anchor() noexcept {}
