#pragma once

#import <TargetConditionals.h>

#if !TARGET_OS_WATCH
#import <nv/apple/component_view_base.h>
#if TARGET_OS_OSX
#import <nv/apple/appkit_surface_view.h>
#else
#import <nv/apple/uikit_surface_view.h>
#endif

NS_ASSUME_NONNULL_BEGIN

#ifdef __cplusplus
extern "C" {
#endif

/// Sets or clears an optional process-wide `NvRuntimeApi` override used by `NvAppleComponentHost`
/// when `libnv_runtime` is loaded dynamically (e.g. `dlopen` in SwiftPM tests).
void nv_apple_set_runtime_api_override(const NvRuntimeApi *_Nullable api);

#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
#endif
