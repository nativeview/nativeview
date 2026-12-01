// Freedesktop Secret Service (`org.freedesktop.secrets` over GDBus) SecureStore host leaf.
// Uses only GLib/Gio (`<gio/gio.h>`), so both GTK4 and Linux Qt 6 hosts reuse it cleanly.
#pragma once

#include <nve/secure_store/SecureStoreHybridSpec.generated.hpp>

namespace nve::secure_store_gtk {

/// Freedesktop `org.freedesktop.secrets` `HybridSecureStoreHost` over `GDBus`.
///
/// Validates keys first (`NVE_MOD_INVALID_ARG` on empty/NUL), checks for an active session D-Bus
/// without spawning orphan `dbus-launch` daemons, and honestly returns `NVE_MOD_UNSUPPORTED`
/// when no Secret Service daemon is available (e.g. headless CI or macOS).
class GtkSecureStoreHost final : public nve::hybrid::HybridSecureStoreHost {
 public:
  GtkSecureStoreHost() = default;
  ~GtkSecureStoreHost() override = default;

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

}  // namespace nve::secure_store_gtk
