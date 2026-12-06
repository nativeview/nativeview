// Win32 Direct-FFI SecureStore host leaf (`CredReadW` / `CredWriteW` / `CredDeleteW` via `advapi32`).
#pragma once

#include <nv/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nv::secure_store_win {

/// Win32 Credential Manager `HybridSecureStoreHost` enforcing key validation and
/// `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 bytes -> `NV_MOD_INVALID_ARG`).
class WinSecureStoreHost final : public nv::hybrid::HybridSecureStoreHost {
 public:
  WinSecureStoreHost() = default;
  ~WinSecureStoreHost() override = default;

  std::optional<std::vector<uint8_t>> get(
      NvSurfaceToken surface, std::string_view service, std::string_view account) override;
  void set(
      NvSurfaceToken surface,
      std::string_view service,
      std::string_view account,
      std::span<const uint8_t> secret) override;
  bool delete_(
      NvSurfaceToken surface, std::string_view service, std::string_view account) override;
};

}  // namespace nv::secure_store_win
