#import <nv/secure_store/apple/host.h>

#include "nv/secure_store/apple/core.h"

#include <nv/secure_store/validate.hpp>

#include <string>

static_assert(NV_SECURE_STORE_APPLE_OK == NV_MOD_OK);
static_assert(NV_SECURE_STORE_APPLE_OK_NONE == NV_MOD_OK_NONE);
static_assert(NV_SECURE_STORE_APPLE_UNSUPPORTED == NV_MOD_UNSUPPORTED);
static_assert(NV_SECURE_STORE_APPLE_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED);
static_assert(NV_SECURE_STORE_APPLE_INVALID_ARG == NV_MOD_INVALID_ARG);
static_assert(NV_SECURE_STORE_APPLE_NOT_FOUND == NV_MOD_NOT_FOUND);
static_assert(NV_SECURE_STORE_APPLE_CANCELLED == NV_MOD_CANCELLED);
static_assert(NV_SECURE_STORE_APPLE_IO_ERROR == NV_MOD_IO_ERROR);
static_assert(NV_SECURE_STORE_APPLE_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR);

namespace nv::secure_store::apple {

namespace {

[[noreturn]] void throw_apple_sec_error(const char *op, int32_t rc, int32_t os_status) {
  std::string msg = std::string(op) + " failed";
  if (os_status != 0) {
    msg += " with OSStatus " + std::to_string(os_status);
  }
  throw nv::host::DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, std::move(msg));
}

}  // namespace

std::optional<std::vector<uint8_t>> AppleSecureStoreHost::get(
    NvSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  std::vector<uint8_t> out;
  int32_t os_status = 0;
  const int32_t rc = nv_secure_store_apple_get(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t *>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t *>(account.data()),
      account.size(),
      &nv::secure_store_cxx::collect_secret_bytes,
      &out,
      &os_status);
  if (rc == NV_SECURE_STORE_APPLE_OK_NONE) return std::nullopt;
  if (rc != NV_SECURE_STORE_APPLE_OK) {
    throw_apple_sec_error("Apple Keychain get", rc, os_status);
  }
  return out;
}

void AppleSecureStoreHost::set(
    NvSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  int32_t os_status = 0;
  const int32_t rc = nv_secure_store_apple_set(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t *>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t *>(account.data()),
      account.size(),
      secret.empty() ? nullptr : secret.data(),
      secret.size(),
      &os_status);
  if (rc != NV_SECURE_STORE_APPLE_OK) {
    throw_apple_sec_error("Apple Keychain set", rc, os_status);
  }
}

bool AppleSecureStoreHost::delete_(
    NvSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  uint8_t deleted = 0u;
  int32_t os_status = 0;
  const int32_t rc = nv_secure_store_apple_delete(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t *>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t *>(account.data()),
      account.size(),
      &deleted,
      &os_status);
  if (rc != NV_SECURE_STORE_APPLE_OK) {
    throw_apple_sec_error("Apple Keychain delete", rc, os_status);
  }
  return deleted != 0u;
}

namespace {
struct SecureStoreAppleAutoRegister {
  SecureStoreAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::SecureStoreProvider>(
        nv::hybrid::SecureStoreClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::SecureStoreProvider> {
          return std::make_shared<AppleSecureStoreHost>();
        });
  }
};
const SecureStoreAppleAutoRegister g_secure_store_apple_autoregister{};
}  // namespace

}  // namespace nv::secure_store::apple

extern "C" void nv_secure_store_apple_autoregister_anchor() noexcept {}
