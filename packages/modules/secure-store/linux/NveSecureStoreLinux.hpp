// Linux Freedesktop Secret Service (`org.freedesktop.secrets` via GIO GDBus) Direct-FFI leaf.
// Zero GTK or Qt dependency; shared across `gtk-shell`, `qt-shell`, and `libnve_os_modules`.
#pragma once

#include <nve/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nve::secure_store_linux {

/// Linux Freedesktop Secret Service `HybridSecureStoreHost` delegating to
/// `nve_secure_store_linux_core.c`. Returns honest `NVE_MOD_UNSUPPORTED` when GIO or a session
/// D-Bus Secret Service daemon is unavailable (never falls back to plaintext files).
class LinuxSecureStoreHost final : public nve::hybrid::HybridSecureStoreHost {
 public:
  LinuxSecureStoreHost() = default;
  ~LinuxSecureStoreHost() override = default;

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

}  // namespace nve::secure_store_linux
