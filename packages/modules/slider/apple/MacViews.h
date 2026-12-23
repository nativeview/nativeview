#pragma once

#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// Callback delegate implemented by `NvAppleSliderTarget` for fluid rubber-band stretch events.
@protocol NvMacSliderStretchDelegate <NSObject>
- (void)macSliderDidStretch:(float)stretchPx;
@end

/// Custom `NSSliderCell` subclass that preserves standard AppKit rendering when `fluid == NO`
/// and draws the thumbless fluid capsule track, active/bidirectional fill, and tick dots with
/// edge-to-edge hit mapping and overscroll tracking when `fluid == YES`.
@interface NvMacSliderCell : NSSliderCell
@property (nonatomic, assign) BOOL fluid;
@property (nonatomic, assign) BOOL rtl;
@property (nonatomic, assign) float stepValue;
@property (nonatomic, assign) BOOL hasNeutralValue;
@property (nonatomic, assign) float neutralValue;
@property (nonatomic, assign) uint16_t fluidTickCount;
@property (nonatomic, assign) BOOL fluidSnapToTicks;
@property (nonatomic, strong, nullable) NSColor *fluidTintColor;
@end

/// Native `NSSlider` subclass supporting both `SliderStyle::Default` (standard AppKit knob/bar)
/// and `SliderStyle::Fluid` (custom `NvMacSliderCell` capsule, press expansion in
/// `NSRunLoopCommonModes`, and unclipped centered `CATransform3D` rubber-band overscroll).
@interface NvMacSlider : NSSlider <NvContinuousDragView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@property (nonatomic, weak, nullable) id<NvMacSliderStretchDelegate> nvStretchDelegate;

@property (nonatomic, assign) BOOL nvFluid;
@property (nonatomic, assign) BOOL nvRtl;
@property (nonatomic, assign) float nvStepValue;
@property (nonatomic, assign) BOOL nvHasNeutralValue;
@property (nonatomic, assign) float nvNeutralValue;
@property (nonatomic, assign) uint16_t nvFluidTickCount;
@property (nonatomic, assign) BOOL nvFluidSnapToTicks;
@property (nonatomic, strong, nullable) NSColor *nvFluidTintColor;

/// Current signed edge stretch in logical px (exposed for tests and animation inspection).
@property (nonatomic, readonly) float currentStretchPx;
/// Current press expansion progress in `[0, 1]`.
@property (nonatomic, readonly) float currentActiveT;

/// Stops any active animation timer, clears stretch, and detaches callbacks.
- (void)detach;
@end

NS_ASSUME_NONNULL_END
#endif
