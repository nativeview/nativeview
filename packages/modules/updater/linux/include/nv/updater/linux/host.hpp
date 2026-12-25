#pragma once

#include <nv/updater/policy.h>

#include <cstdint>

namespace nv::updater_linux {

/// Delegates Linux install-origin detection (Flatpak/Snap/AppImage/dpkg/rpm) to Rust `native/origin.rs`.
[[nodiscard]] uint8_t detect_origin() noexcept;

/// Registers the Linux `NvUpdatePlatformBridge` shim with `nativeview-updater`.
int32_t register_bridge() noexcept;

/// Unregisters the Linux `NvUpdatePlatformBridge` shim.
int32_t unregister_bridge() noexcept;

}  // namespace nv::updater_linux
