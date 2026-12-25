#pragma once

#include <nv/updater/policy.h>

#include <cstdint>
#include <string>
#include <string_view>

namespace nv::updater_win {

/// Returns the MSIX package full name via `GetCurrentPackageFullName`, or empty if unpackaged.
[[nodiscard]] std::string current_msix_package_full_name();

/// Detects the Windows installation origin (`InstallOrigin` wire discriminant).
[[nodiscard]] uint8_t detect_origin() noexcept;

/// Verifies the Windows Authenticode signature of `file_path_utf8` using `WinVerifyTrust`.
/// Returns `0` when trusted, `< 0` when untrusted or unsupported.
int32_t verify_authenticode(std::string_view file_path_utf8) noexcept;

/// Probes Microsoft Store (`StoreContext::GetAppAndOptionalStorePackageUpdatesAsync`).
/// Returns `1` if updates are available, `0` if up to date, `< 0` on error/unsupported.
int32_t check_store_updates() noexcept;

/// Triggers Microsoft Store download & install.
int32_t request_store_update() noexcept;

/// Triggers an MSIX `.appinstaller` differential update via WinRT `PackageManager`.
int32_t request_msix_appinstaller_update(std::string_view appinstaller_uri) noexcept;

/// Registers the Windows `NvUpdatePlatformBridge` with `nativeview-updater`.
int32_t register_bridge() noexcept;

/// Unregisters the Windows `NvUpdatePlatformBridge`.
int32_t unregister_bridge() noexcept;

}  // namespace nv::updater_win
