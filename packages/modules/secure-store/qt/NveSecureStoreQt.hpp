// Qt 6 Direct-FFI SecureStore host leaf (native OS backends: macOS Keychain `SecItem*`,
// Windows `Cred*W`, Linux Freedesktop `org.freedesktop.secrets` over GDBus, else `Unsupported`).
#pragma once

#include <nve/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nve::secure_store_qt {

class QtSecureStoreHost final : public nve::hybrid::HybridSecureStoreHost {
 public:
  QtSecureStoreHost() = default;
  ~QtSecureStoreHost() override = default;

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

}  // namespace nve::secure_store_qt
