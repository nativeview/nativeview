/* Canonical Apple (macOS NSHapticFeedbackManager / iOS UIFeedbackGenerator / watchOS WatchKit)
 * C-ABI haptics core. Compiled identically by SwiftPM (`NativeViewHapticsAppleCore`), CMake
 * (`nv_haptics_apple`), `hosts/ios-shell/CMakeLists.txt`, and Cargo (`nativeview-haptics` `build.rs`). */
#ifndef NV_HAPTICS_APPLE_CORE_H
#define NV_HAPTICS_APPLE_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_HAPTICS_APPLE_OK 0
#define NV_HAPTICS_APPLE_UNSUPPORTED -2
#define NV_HAPTICS_APPLE_INVALID_ARG -4

/* Enum discriminants match `spec/haptics.nv.rs`. */
#define NV_HAPTICS_IMPACT_LIGHT 1u
#define NV_HAPTICS_IMPACT_MEDIUM 2u
#define NV_HAPTICS_IMPACT_HEAVY 3u
#define NV_HAPTICS_IMPACT_SOFT 4u
#define NV_HAPTICS_IMPACT_RIGID 5u

#define NV_HAPTICS_NOTIFY_SUCCESS 1u
#define NV_HAPTICS_NOTIFY_WARNING 2u
#define NV_HAPTICS_NOTIFY_ERROR 3u

#define NV_HAPTICS_INTERACTION_TOGGLE_ON 1u
#define NV_HAPTICS_INTERACTION_TOGGLE_OFF 2u
#define NV_HAPTICS_INTERACTION_LONG_PRESS 3u

#define NV_HAPTICS_STYLE_SELECTION 1u
#define NV_HAPTICS_STYLE_IMPACT_LIGHT 2u
#define NV_HAPTICS_STYLE_IMPACT_MEDIUM 3u
#define NV_HAPTICS_STYLE_IMPACT_HEAVY 4u
#define NV_HAPTICS_STYLE_IMPACT_SOFT 5u
#define NV_HAPTICS_STYLE_IMPACT_RIGID 6u
#define NV_HAPTICS_STYLE_NOTIFICATION_SUCCESS 7u
#define NV_HAPTICS_STYLE_NOTIFICATION_WARNING 8u
#define NV_HAPTICS_STYLE_NOTIFICATION_ERROR 9u
#define NV_HAPTICS_STYLE_TOGGLE_ON 10u
#define NV_HAPTICS_STYLE_TOGGLE_OFF 11u
#define NV_HAPTICS_STYLE_LONG_PRESS 12u

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_HAPTICS_APPLE_RUST_BUILD
#define nv_haptics_apple_impact nv_haptics_apple_rs_impact
#define nv_haptics_apple_notification nv_haptics_apple_rs_notification
#define nv_haptics_apple_selection nv_haptics_apple_rs_selection
#define nv_haptics_apple_interaction nv_haptics_apple_rs_interaction
#define nv_haptics_apple_prepare nv_haptics_apple_rs_prepare
#endif

/* Triggers an impact haptic pulse with `NV_HAPTICS_IMPACT_*` style (main-thread safe). */
int32_t nv_haptics_apple_impact(uint8_t style);

/* Triggers a notification haptic pulse with `NV_HAPTICS_NOTIFY_*` kind (main-thread safe). */
int32_t nv_haptics_apple_notification(uint8_t kind);

/* Triggers a lightweight selection-tick haptic pulse (main-thread safe). */
int32_t nv_haptics_apple_selection(void);

/* Triggers a semantic interaction haptic (`NV_HAPTICS_INTERACTION_*`, main-thread safe). */
int32_t nv_haptics_apple_interaction(uint8_t kind);

/* Pre-warms the cached singleton generator for `NV_HAPTICS_STYLE_*` (main-thread safe). */
int32_t nv_haptics_apple_prepare(uint8_t style);

#ifdef __cplusplus
}
#endif

#endif /* NV_HAPTICS_APPLE_CORE_H */
