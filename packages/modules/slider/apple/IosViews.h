#pragma once

#import <TargetConditionals.h>

#if !TARGET_OS_OSX && (TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION))
#import <UIKit/UIKit.h>
#import <nv/apple/component_view_base.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// Callback delegate implemented by `NvAppleSliderTarget` for `NvIosSlider` accessibility and
/// fluid overscroll events.
@protocol NvIosSliderDelegate <NSObject>
- (void)handleSliderAccessibilityStep:(float)direction fromSlider:(UISlider *)sender;
- (void)handleSliderStretch:(float)stretchPx;
@end

/// `UISlider` subclass forwarding VoiceOver `accessibilityIncrement`/`accessibilityDecrement`
/// commits explicitly, configuring iOS 26+ `sliderStyle`/`trackConfiguration`, and observing
/// fluid edge overscroll simultaneously with UIKit's gesture recognizer.
@interface NvIosSlider : UISlider <NvContinuousDragView, UIGestureRecognizerDelegate>
@property (nonatomic, weak, nullable) id<NvIosSliderDelegate> nvTarget;
@property (nonatomic, assign) BOOL nvFluid;
- (void)applyFluid:(BOOL)fluid
         tickCount:(uint16_t)ticks
       snapToTicks:(BOOL)snap
        hasNeutral:(BOOL)hasNeutral
      neutralValue:(float)neutral
            minVal:(float)lo
            maxVal:(float)hi;
- (void)detach;
@end

/// Non-transformed host `UIView` wrapping a real `UISlider` so `SceneReconciler::place()` and
/// `CALayer` chrome/masks operate on an identity transform while vertical rotation and LTR
/// orientation stay isolated on the inner `UISlider`.
@interface NvIosSliderContainer : UIView <NvContinuousDragView>
@property (nonatomic, strong, readonly) NvIosSlider *slider;
@property (nonatomic, assign) BOOL nvVertical;
@end

NS_ASSUME_NONNULL_END
#endif
