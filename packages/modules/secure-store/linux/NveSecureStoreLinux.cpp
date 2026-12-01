#include "NveSecureStoreLinux.hpp"

#include "nve_secure_store_linux_core.h"

#include <nve/secure_store/secure_store_validate.hpp>

static_assert(NVE_SECURE_STORE_LINUX_OK == NVE_MOD_OK);
static_assert(NVE_SECURE_STORE_LINUX_OK_NONE == NVE_MOD_OK_NONE);
static_assert(NVE_SECURE_STORE_LINUX_UNSUPPORTED == NVE_MOD_UNSUPPORTED);
static_assert(NVE_SECURE_STORE_LINUX_PERMISSION_DENIED == NVE_MOD_PERMISSION_DENIED);
static_assert(NVE_SECURE_STORE_LINUX_INVALID_ARG == NVE_MOD_INVALID_ARG);
static_assert(NVE_SECURE_STORE_LINUX_IO_ERROR == NVE_MOD_IO_ERROR);
static_assert(NVE_SECURE_STORE_LINUX_INTERNAL_ERROR == NVE_MOD_INTERNAL_ERROR);

namespace nve::secure_store_linux {

namespace {

[[noreturn]] void throw_linux_sec_error(const char* op, int32_t rc) {
  throw nve::host::DirectError(rc < 0 ? rc : NVE_MOD_INTERNAL_ERROR, op);
}

}  // namespace

std::optional<std::vector<uint8_t>> LinuxSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  std::vector<uint8_t> out;
  const int32_t rc = nve_secure_store_linux_get(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &nve::secure_store_cxx::collect_secret_bytes,
      &out);
  if (rc == NVE_SECURE_STORE_LINUX_OK_NONE) return std::nullopt;
  if (rc != NVE_SECURE_STORE_LINUX_OK) {
    throw_linux_sec_error("Linux Secret Service get failed", rc);
  }
  return out;
}

void LinuxSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  const int32_t rc = nve_secure_store_linux_set(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      secret.empty() ? nullptr : secret.data(),
      secret.size());
  if (rc != NVE_SECURE_STORE_LINUX_OK) {
    throw_linux_sec_error("Linux Secret Service set failed", rc);
  }
}

bool LinuxSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  uint8_t deleted = 0u;
  const int32_t rc = nve_secure_store_linux_delete(
      service.empty() ? nullptr : reinterpret_cast<const uint8_t*>(service.data()),
      service.size(),
      account.empty() ? nullptr : reinterpret_cast<const uint8_t*>(account.data()),
      account.size(),
      &deleted);
  if (rc != NVE_SECURE_STORE_LINUX_OK) {
    throw_linux_sec_error("Linux Secret Service delete failed", rc);
  }
  return deleted != 0u;
}

}  // namespace nve::secure_store_linux
