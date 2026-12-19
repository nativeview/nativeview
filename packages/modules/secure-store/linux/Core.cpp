#include <nv/secure_store/linux/host.hpp>

#include <nv/secure_store/linux/core.h>

#include <nv/secure_store/validate.hpp>

static_assert(NV_SECURE_STORE_LINUX_OK == NV_MOD_OK);
static_assert(NV_SECURE_STORE_LINUX_OK_NONE == NV_MOD_OK_NONE);
static_assert(NV_SECURE_STORE_LINUX_UNSUPPORTED == NV_MOD_UNSUPPORTED);
static_assert(NV_SECURE_STORE_LINUX_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED);
static_assert(NV_SECURE_STORE_LINUX_INVALID_ARG == NV_MOD_INVALID_ARG);
static_assert(NV_SECURE_STORE_LINUX_IO_ERROR == NV_MOD_IO_ERROR);
static_assert(NV_SECURE_STORE_LINUX_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR);

namespace nv::secure_store_linux {

namespace {

[[noreturn]] void throw_linux_sec_error(const char* op, int32_t rc) {
  throw nv::host::DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, op);
}

}  // namespace

std::optional<std::vector<uint8_t>> LinuxSecureStoreHost::get(
    NvSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  std::vector<uint8_t> out;
  const int32_t rc = nv_secure_store_linux_get(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &nv::secure_store_cxx::collect_secret_bytes,
      &out);
  if (rc == NV_SECURE_STORE_LINUX_OK_NONE) return std::nullopt;
  if (rc != NV_SECURE_STORE_LINUX_OK) {
    throw_linux_sec_error("Linux Secret Service get failed", rc);
  }
  return out;
}

void LinuxSecureStoreHost::set(
    NvSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  const int32_t rc = nv_secure_store_linux_set(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      secret.empty() ? nullptr : secret.data(),
      secret.size());
  if (rc != NV_SECURE_STORE_LINUX_OK) {
    throw_linux_sec_error("Linux Secret Service set failed", rc);
  }
}

bool LinuxSecureStoreHost::delete_(
    NvSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  uint8_t deleted = 0u;
  const int32_t rc = nv_secure_store_linux_delete(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &deleted);
  if (rc != NV_SECURE_STORE_LINUX_OK) {
    throw_linux_sec_error("Linux Secret Service delete failed", rc);
  }
  return deleted != 0u;
}

namespace {
struct SecureStoreLinuxAutoRegister {
  SecureStoreLinuxAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::SecureStoreProvider>(
        nv::hybrid::SecureStoreClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::SecureStoreProvider> {
          return std::make_shared<LinuxSecureStoreHost>();
        });
  }
};
const SecureStoreLinuxAutoRegister g_secure_store_linux_autoregister{};
}  // namespace

}  // namespace nv::secure_store_linux

extern "C" void nv_secure_store_linux_autoregister_anchor() noexcept {}
