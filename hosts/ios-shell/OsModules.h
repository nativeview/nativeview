#pragma once

#import <Foundation/Foundation.h>

@class UIStackView;
@class UITextView;
@class UIView;

namespace nv::ios {

/// Resolves an overridden or bundled iOS app dylib (`NV_APP_DYLIB`, `NvApp.framework/NvApp`, or `libnv_app.dylib`).
NSString* resolve_app_dylib_path() noexcept;
/// Builds and attaches the selectable error overlay + Copy Error button inside `host_view`.
UIStackView* install_error_overlay(UIView* host_view,
                                   UITextView* __strong* out_text_view);

}  // namespace nv::ios

#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES

#include <nv/generated/nv_runtime_abi.generated.h>

@class NvUiKitSurfaceView;

namespace nv::ios {

/// Thin process-scoped lifecycle wiring registering all Apple OS Direct-FFI leaves on iOS.
bool register_os_modules(const NvRuntimeApi* api) noexcept;
void unregister_os_modules() noexcept;
void register_view_plugins(NvUiKitSurfaceView* componentView) noexcept;
void notify_incoming_url(NSString* url, NvSurfaceToken target = NvSurfaceToken{0u, 0u}) noexcept;
/// Drops undrained deep links targeted at a destroyed scene's surface.
void discard_surface_urls(uint32_t surface_id) noexcept;
void notify_theme_changed() noexcept;
void attach_splash_window(void* window) noexcept;
void notify_splash_first_frame() noexcept;
void force_hide_splash() noexcept;

}  // namespace nv::ios

#endif
