#pragma once

#include <nv/updater/policy.h>

#include <cstdint>
#include <string_view>

namespace nv::updater_apple {

/// Detects the running Apple bundle's distribution origin (`InstallOrigin` wire discriminant).
[[nodiscard]] uint8_t detect_origin() noexcept;

/// Presents the App Store sheet (`SKStoreProductViewController` on iOS, `macappstore://` on macOS).
/// Returns `0` on success, `< 0` on error.
int32_t present_store_sheet(std::string_view app_store_id) noexcept;

/// Optional callback supplied by Swift/ObjC Apple host to probe store/Sparkle updates.
using StoreCheckHookFn = int32_t (*)(void) noexcept;

/// Registers (or clears with `nullptr`) the Apple store update check callback queried by `Host.mm`.
void register_store_check_hook(StoreCheckHookFn fn) noexcept;

/// Invalidates the cached App Store version lookup (e.g. on forced checks).
void invalidate_store_cache() noexcept;

/// Registers the Apple `NvUpdatePlatformBridge` with `nativeview-updater`.
int32_t register_bridge(std::string_view app_store_id = {}) noexcept;

/// Unregisters the Apple `NvUpdatePlatformBridge`.
int32_t unregister_bridge() noexcept;

}  // namespace nv::updater_apple
