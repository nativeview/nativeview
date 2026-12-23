#pragma once

#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// Native `NSSlider` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacSlider : NSSlider <NvContinuousDragView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

/// Callback delegate implemented by `NvAppleSliderTarget` for `NvMacFluidSliderView` events.
@protocol NvMacFluidSliderDelegate <NSObject>
- (void)fluidSliderDidChangeValue:(float)value commit:(BOOL)commit;
- (void)fluidSliderDidStretch:(float)stretchPx;
@end

/// Custom AppKit fluid capsule slider (`SliderStyle::Fluid`) with thumbless track, smooth press
/// expansion, volume-conserving rubber-band edge stretch, bidirectional `neutral_value` fill,
/// tick marks (`tick_count >= 2`, `snap_to_ticks`), vertical + RTL + disabled + tint support, and
/// `NSAccessibilitySlider` semantics.
@interface NvMacFluidSliderView : NSView <NvContinuousDragView, NSAccessibilitySlider>

@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@property (nonatomic, weak, nullable) id<NvMacFluidSliderDelegate> nvDelegate;

@property (nonatomic, assign) float value;
@property (nonatomic, assign) float minValue;
@property (nonatomic, assign) float maxValue;
@property (nonatomic, assign) float stepValue;
@property (nonatomic, assign) BOOL hasNeutralValue;
@property (nonatomic, assign) float neutralValue;
@property (nonatomic, assign) uint16_t tickCount;
@property (nonatomic, assign) BOOL snapToTicks;
@property (nonatomic, assign) BOOL vertical;
@property (nonatomic, assign) BOOL rtl;
@property (nonatomic, assign) BOOL enabled;
@property (nonatomic, assign) BOOL refusesFirstResponder;
@property (nonatomic, strong, nullable) NSColor *tintColor;

/// Current signed edge stretch in logical px (exposed for tests and animation inspection).
@property (nonatomic, readonly) float currentStretchPx;
/// Current press expansion progress in `[0, 1]`.
@property (nonatomic, readonly) float currentActiveT;

/// Stops any active animation timer and detaches callbacks.
- (void)detach;

@end

NS_ASSUME_NONNULL_END
#endif
