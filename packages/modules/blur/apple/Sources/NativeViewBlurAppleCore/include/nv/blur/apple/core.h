#ifndef NV_BLUR_APPLE_CORE_H
#define NV_BLUR_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NvBlurPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NvBlurPlatformView;
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef enum NvAppleBlurMaterial {
  NV_APPLE_BLUR_MATERIAL_ULTRA_THIN = 0,
  NV_APPLE_BLUR_MATERIAL_THIN = 1,
  NV_APPLE_BLUR_MATERIAL_REGULAR = 2,
  NV_APPLE_BLUR_MATERIAL_THICK = 3,
  NV_APPLE_BLUR_MATERIAL_CHROME = 4,
  NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL = 5,
} NvAppleBlurMaterial;

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

#if TARGET_OS_OSX
/// Canonical AppKit backdrop blur surface (`NSVisualEffectView`) shared by `apple-common` and `swiftui-kit`.
@interface NvAppleBlurSurfaceView : NSVisualEffectView
#else
/// Canonical UIKit backdrop blur surface (`UIVisualEffectView`) shared by `apple-common` and `swiftui-kit`.
@interface NvAppleBlurSurfaceView : UIVisualEffectView
#endif
@property (nonatomic, readonly) uint32_t nvBlurMaterialRaw;
@property (nonatomic, readonly) float nvBlurIntensity;
@property (nonatomic, readonly) float nvEffectiveAlpha;
@property (nonatomic, readonly) BOOL nvHasTint;
/// Packed little-endian RGBA (`r | g << 8 | b << 16 | a << 24`).
@property (nonatomic, readonly) uint32_t nvTintRgba;
@property (nonatomic, readonly) CGFloat nvBlurCornerRadius;
@property (nonatomic, readonly) BOOL nvBlurContinuousCorners;
@property (nonatomic, readonly, nullable) NvBlurPlatformView *nvTintOverlayView;

/// Applies blur material (`NvAppleBlurMaterial`), intensity `[0, 1]`, optional LE RGBA tint,
/// base opacity `[0, 1]`, and visibility onto the platform visual effect view.
- (void)applyBlurMaterialRaw:(uint32_t)materialRaw
                   intensity:(float)intensity
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible;

/// Applies blur material, intensity, tint, base opacity, visibility, and corner radius in one pass.
- (void)applyBlurMaterialRaw:(uint32_t)materialRaw
                   intensity:(float)intensity
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible
                cornerRadius:(CGFloat)cornerRadius;

/// Applies blur material, intensity, tint, base opacity, visibility, corner radius, and corner
/// curve (`continuousCorners == YES` selects `kCACornerCurveContinuous` squircle corners) in one pass.
- (void)applyBlurMaterialRaw:(uint32_t)materialRaw
                   intensity:(float)intensity
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible
                cornerRadius:(CGFloat)cornerRadius
           continuousCorners:(BOOL)continuousCorners;

/// Applies a rounded corner clip radius (clamped to `[0, min(w, h) / 2]` for positive bounds, else `0`)
/// onto both the visual effect view and its tint overlay so neither bleeds square corners.
- (void)applyBlurCornerRadius:(CGFloat)cornerRadius;

/// Applies a rounded corner clip radius and corner curve (`continuous` squircle vs circular) onto
/// both the visual effect view and its tint overlay.
- (void)applyBlurCornerRadius:(CGFloat)cornerRadius continuousCorners:(BOOL)continuousCorners;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NV_BLUR_APPLE_CORE_H */
