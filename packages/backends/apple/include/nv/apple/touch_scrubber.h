#pragma once

#import <TargetConditionals.h>
#if !TARGET_OS_WATCH && !TARGET_OS_TV

#import <nv/apple/component_host.h>

NS_ASSUME_NONNULL_BEGIN

#ifdef __cplusplus
namespace nv::apple {
/// Minimum movement from scrub-down before native controls engage (matches `SCRUB_SLOP_PX`).
inline constexpr float kScrubSlopPx = 10.0f;
/// Whether `view` is an enabled native interactive control recognized by pointer scrubbing
/// (buttons, switches, sliders, segmented controls, steppers — excluding text fields).
bool is_scrub_control(NvPlatformView *_Nullable view);
/// The NV node a press/scrub at `point` (in `container`'s coordinates) would target, hit-tested
/// against live views (buttons, switches, sliders, toggles, pressable containers); 0 when none.
uint32_t scrub_target_in_view(NvPlatformView *_Nullable container, CGPoint point,
                              NvAppleComponentHost *_Nullable host);
/// Updates native highlight / live slider scrub / release commit for native controls under `point`
/// in `container` during a hold->drag->release scrub; returns `true` when `POINTER_UP` committed
/// a native control directly (callers must pass `nodeId = 0` to avoid double-activation in core).
bool scrub_drive_native_control(NvPlatformView *_Nullable container, CGPoint point,
                                NvInteractionEvent kind,
                                NvPlatformView *_Nullable __strong *_Nonnull active_control);
/// Performs the haptics core asks for in the `NV_POINTER_OUTCOME_*` bits of a dispatched sample
/// (press-drag-release over any menu: native, or drawn from scene nodes).
void perform_scrub_haptics(uint32_t outcome);
}  // namespace nv::apple
#endif

#if !TARGET_OS_OSX

/// Feeds the touch that opened a menu, and still holds it, to the core scrub state machine
/// (`NV_EVENT_FLAG_SCRUB`). Runs alongside every other recognizer and never prevents one.
@interface NvAppleTouchScrubber : UIGestureRecognizer <UIGestureRecognizerDelegate>
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvHost;
/// The node under `touch` right now (0: none), asked for on every sample.
@property (nonatomic, copy, nullable) uint32_t (^nodeUnderTouch)(UITouch *touch);
/// Optional callback driving native control highlight/scrub/commit on each sample; returns YES
/// when `POINTER_UP` committed a native control directly (suppressing duplicate core Press).
@property (nonatomic, copy, nullable) BOOL (^driveControlAtTouch)(UITouch *_Nullable touch, NvInteractionEvent kind);
/// The scrub ended: released, cancelled or dismissed.
@property (nonatomic, copy, nullable) void (^onEnd)(void);
- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host;
/// The menu opened: scrub with the touch that is down on this view, if any.
- (void)beginScrub;
/// Targets moved or appeared: samples the resting touch again.
- (void)resample;
/// The menu closes: ends the scrub without activation.
- (void)cancelScrub;
@end

#endif

NS_ASSUME_NONNULL_END
#endif
