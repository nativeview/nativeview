#pragma once

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

#include <cstdint>

@class NvAppleComponentHost;
@class UIStackView;
@class UITextView;
@class UIView;

namespace nv::ios {

/// Resolves an overridden or bundled iOS app dylib (`NV_APP_DYLIB`, `NvApp.framework/NvApp`, or `libnv_app.dylib`).
NSString* resolve_app_dylib_path() noexcept;
/// Default sandboxed Frame-0 cache path (`Library/Caches/<bundle-id>/frame0.nv02`).
NSString* default_frame0_path() noexcept;
/// Stable XXH64 build identity derived from the app binary (`dylib_path` or main executable)
/// metadata and `Info.plist` version strings.
uint64_t compute_frame0_build_id(NSString* dylib_path) noexcept;
/// Stable XXH64 environment hash derived from appearance, display scale, and Dynamic Type size.
uint64_t compute_frame0_env_hash(BOOL dark_mode,
                                 CGFloat display_scale,
                                 NSString* content_size_category) noexcept;
/// Ensures the parent directory of `file_path` exists before atomic Frame-0 persistence.
BOOL ensure_parent_directory(NSString* file_path) noexcept;
/// Best-effort silent Frame-0 boot before live app attach; misses/mismatches are harmless no-ops.
void boot_frame0_if_available(NvAppleComponentHost* host,
                              NSString* dylib_path,
                              BOOL dark_mode,
                              CGFloat display_scale,
                              NSString* content_size_category) noexcept;
/// Atomically persists Frame-0 for a locally attached surface on backgrounding or termination.
void save_frame0_if_applicable(NvAppleComponentHost* host,
                               NSString* dylib_path,
                               BOOL dark_mode,
                               CGFloat display_scale,
                               NSString* content_size_category) noexcept;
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
