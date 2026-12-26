#pragma once

#include <nv/updater/policy.h>

#include <cstdint>
#include <string>
#include <string_view>

namespace nv::updater_win {

/// Configures the owner window handle (`HWND`) on the UI thread for `IInitializeWithWindow` and
/// UI-thread async `StoreContext` dispatch (pass `nullptr` on window teardown).
void set_owner_hwnd(void* hwnd) noexcept;

/// Configures the HTTPS `.appinstaller` URI used for `InstallOrigin::MsixSideload` updates.
void set_appinstaller_uri(std::string_view uri);

/// Returns the MSIX package full name via `GetCurrentPackageFullName`, or empty if unpackaged.
[[nodiscard]] std::string current_msix_package_full_name();

/// Detects the Windows installation origin (`InstallOrigin` wire discriminant).
[[nodiscard]] uint8_t detect_origin() noexcept;

/// Verifies the Windows Authenticode signature of `file_path_utf8` using `WinVerifyTrust`.
int32_t verify_authenticode(std::string_view file_path_utf8) noexcept;

/// Probes Microsoft Store (`StoreContext`) or MSIX sideload (`Package::CheckUpdateAvailabilityAsync`).
int32_t check_store_updates() noexcept;

/// Dispatches Microsoft Store download & install asynchronously on the UI thread (`IInitializeWithWindow`),
/// or routes `InstallOrigin::MsixSideload` through `PackageManager::UpdatePackageAsync`.
int32_t request_store_update() noexcept;

/// Triggers an MSIX `.appinstaller` differential update via WinRT `PackageManager::UpdatePackageAsync`.
int32_t request_msix_appinstaller_update(std::string_view appinstaller_uri) noexcept;

/// Registers the Windows `NvUpdatePlatformBridge` with `nativeview-updater`.
int32_t register_bridge() noexcept;

/// Unregisters this instance's Windows `NvUpdatePlatformBridge` generation.
int32_t unregister_bridge() noexcept;

}  // namespace nv::updater_win
