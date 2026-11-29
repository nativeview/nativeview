// Win32 Direct-FFI SecureStore host leaf (`CredReadW` / `CredWriteW` / `CredDeleteW` via `advapi32`).
#pragma once

#include <nve/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nve::secure_store_win {

/// Win32 Credential Manager `HybridSecureStoreHost` enforcing key validation and
/// `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 bytes -> `NVE_MOD_INVALID_ARG`).
class WinSecureStoreHost final : public nve::hybrid::HybridSecureStoreHost {
 public:
  WinSecureStoreHost() = default;
  ~WinSecureStoreHost() override = default;

  std::optional<std::vector<uint8_t>> get(
      NveSurfaceToken surface, std::string_view service, std::string_view account) override;
  void set(
      NveSurfaceToken surface,
      std::string_view service,
      std::string_view account,
      std::span<const uint8_t> secret) override;
  bool delete_(
      NveSurfaceToken surface, std::string_view service, std::string_view account) override;
};

}  // namespace nve::secure_store_win
