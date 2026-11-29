#pragma once

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES

#import <Foundation/Foundation.h>
#include <nve/generated/nve_runtime_abi.generated.h>

#include <string_view>

namespace nve::ios {

/// Thin process-scoped lifecycle wiring registering all 6 Apple OS Direct-FFI leaves on iOS.
bool register_os_modules(const NveRuntimeApi* api) noexcept;
void unregister_os_modules() noexcept;
void notify_incoming_url(NSString* url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept;
void notify_theme_changed() noexcept;

}  // namespace nve::ios

#endif
