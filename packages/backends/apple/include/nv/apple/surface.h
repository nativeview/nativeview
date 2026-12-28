#pragma once

#import <TargetConditionals.h>

#if !TARGET_OS_WATCH
#import <nv/apple/component_view_base.h>
#import <nv/apple/text_fast_path.h>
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

/// Evaluates one `keyboardLayoutGuide` sync sample, returning `true` when the observer must push
/// `out_effective_height` to the runtime (forcing a canonical first sample after view recycling so
/// a detached keyboard hide still clears the runtime's visible keyboard latch on reattachment).
bool nv_apple_keyboard_guide_sync_eval(float guide_height, float safe_area_bottom,
                                       float current_height, bool interactive_guide_active,
                                       bool needs_initial_sync,
                                       bool *_Nullable out_next_interactive_active,
                                       float *_Nullable out_effective_height);

#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
#endif
