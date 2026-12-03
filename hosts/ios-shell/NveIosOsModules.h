#pragma once

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES

#import <Foundation/Foundation.h>
#include <nve/generated/nve_runtime_abi.generated.h>

@class RCTNveComponentView;

namespace nve::ios {

/// Thin process-scoped lifecycle wiring registering all Apple OS Direct-FFI leaves on iOS.
bool register_os_modules(const NveRuntimeApi* api) noexcept;
void unregister_os_modules() noexcept;
void register_view_plugins(RCTNveComponentView* componentView) noexcept;
void notify_incoming_url(NSString* url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept;
/// Drops undrained deep links targeted at a destroyed scene's surface.
void discard_surface_urls(uint32_t surface_id) noexcept;
void notify_theme_changed() noexcept;

}  // namespace nve::ios

#endif
