// Linux Freedesktop Secret Service (`org.freedesktop.secrets` via GIO GDBus) Direct-FFI leaf.
// Zero GTK or Qt dependency; shared across `gtk-shell`, `qt-shell`, and `libnv_os_modules`.
#pragma once

#include <nv/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nv::secure_store_linux {

/// Linux Freedesktop Secret Service `HybridSecureStoreHost` delegating to
/// `nv_secure_store_linux_core.c`. Returns honest `NV_MOD_UNSUPPORTED` when GIO or a session
/// D-Bus Secret Service daemon is unavailable (never falls back to plaintext files).
class LinuxSecureStoreHost final : public nv::hybrid::HybridSecureStoreHost {
 public:
  LinuxSecureStoreHost() = default;
  ~LinuxSecureStoreHost() override = default;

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

}  // namespace nv::secure_store_linux
