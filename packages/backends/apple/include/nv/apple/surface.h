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

/// Resolves `<caches_dir>/<bundle_id>/frame0.nv02` (or `nil`, deleting stale cache + `.snap`
/// siblings when `info[@"NvDisableFrame0Cache"]` is truthy).
NSString *_Nullable nv_apple_resolve_frame0_path(NSString *_Nullable bundle_id,
                                                 NSString *_Nullable caches_dir,
                                                 NSDictionary *_Nullable info);

/// Reads `NvPrivacyScreen` from `info` (or `NSBundle.mainBundle.infoDictionary` when `nil`).
bool nv_apple_privacy_screen_plist_enabled(NSDictionary *_Nullable info);
void nv_apple_privacy_veil_reset(void);
void nv_apple_privacy_veil_set_enabled(bool enabled);
bool nv_apple_privacy_veil_is_enabled(void);
bool nv_apple_privacy_veil_scene_resign_active(uint64_t scene_id);
bool nv_apple_privacy_veil_scene_enter_background(uint64_t scene_id);
bool nv_apple_privacy_veil_scene_become_active(uint64_t scene_id);
bool nv_apple_privacy_veil_scene_disconnect(uint64_t scene_id);
uint32_t nv_apple_privacy_veil_active_count(void);
bool nv_apple_privacy_veil_is_scene_veiled(uint64_t scene_id);

#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
#endif
