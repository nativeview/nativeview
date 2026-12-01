/* Canonical Apple (macOS NSHapticFeedbackManager / iOS UIFeedbackGenerator / watchOS WatchKit)
 * C-ABI haptics core. Compiled identically by SwiftPM (`NveHapticsAppleCore`), CMake
 * (`nve_haptics_apple`), `hosts/ios-shell/run-simulator.sh`, and Cargo (`nve-haptics` `build.rs`). */
#ifndef NVE_HAPTICS_APPLE_CORE_H
#define NVE_HAPTICS_APPLE_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_HAPTICS_APPLE_OK 0
#define NVE_HAPTICS_APPLE_UNSUPPORTED -2
#define NVE_HAPTICS_APPLE_INVALID_ARG -4

/* Enum discriminants match `spec/haptics.nve.rs`. */
#define NVE_HAPTICS_IMPACT_LIGHT 1u
#define NVE_HAPTICS_IMPACT_MEDIUM 2u
#define NVE_HAPTICS_IMPACT_HEAVY 3u
#define NVE_HAPTICS_IMPACT_SOFT 4u
#define NVE_HAPTICS_IMPACT_RIGID 5u

#define NVE_HAPTICS_NOTIFY_SUCCESS 1u
#define NVE_HAPTICS_NOTIFY_WARNING 2u
#define NVE_HAPTICS_NOTIFY_ERROR 3u

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NVE_HAPTICS_APPLE_RUST_BUILD
#define nve_haptics_apple_impact nve_haptics_apple_rs_impact
#define nve_haptics_apple_notification nve_haptics_apple_rs_notification
#define nve_haptics_apple_selection nve_haptics_apple_rs_selection
#endif

/* Triggers an impact haptic pulse with `NVE_HAPTICS_IMPACT_*` style (main-thread safe). */
int32_t nve_haptics_apple_impact(uint8_t style);

/* Triggers a notification haptic pulse with `NVE_HAPTICS_NOTIFY_*` kind (main-thread safe). */
int32_t nve_haptics_apple_notification(uint8_t kind);

/* Triggers a lightweight selection-tick haptic pulse (main-thread safe). */
int32_t nve_haptics_apple_selection(void);

#ifdef __cplusplus
}
#endif

#endif /* NVE_HAPTICS_APPLE_CORE_H */
