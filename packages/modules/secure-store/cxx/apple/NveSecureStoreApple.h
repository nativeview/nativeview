#pragma once

#include <nve/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nve::secure_store::apple {

/// Shared Apple (macOS & iOS `Security.framework` Keychain) Direct-FFI SecureStore host leaf.
class AppleSecureStoreHost final : public nve::hybrid::HybridSecureStoreHost {
 public:
  AppleSecureStoreHost() = default;
  ~AppleSecureStoreHost() override = default;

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

}  // namespace nve::secure_store::apple
