#pragma once

#include <nv/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nv::secure_store::apple {

/// Shared Apple (macOS & iOS `Security.framework` Keychain) Direct-FFI SecureStore host leaf.
class AppleSecureStoreHost final : public nv::hybrid::HybridSecureStoreHost {
 public:
  AppleSecureStoreHost() = default;
  ~AppleSecureStoreHost() override = default;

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

}  // namespace nv::secure_store::apple
