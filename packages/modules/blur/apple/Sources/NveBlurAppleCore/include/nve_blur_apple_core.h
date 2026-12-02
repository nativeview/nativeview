#ifndef NVE_BLUR_APPLE_CORE_H
#define NVE_BLUR_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NveBlurPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NveBlurPlatformView;
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef enum NveAppleBlurMaterial {
  NVE_APPLE_BLUR_MATERIAL_ULTRA_THIN = 0,
  NVE_APPLE_BLUR_MATERIAL_THIN = 1,
  NVE_APPLE_BLUR_MATERIAL_REGULAR = 2,
  NVE_APPLE_BLUR_MATERIAL_THICK = 3,
  NVE_APPLE_BLUR_MATERIAL_CHROME = 4,
  NVE_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL = 5,
} NveAppleBlurMaterial;

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

#if TARGET_OS_OSX
/// Canonical AppKit backdrop blur surface (`NSVisualEffectView`) shared by `apple-common` and `swiftui-kit`.
@interface NveAppleBlurSurfaceView : NSVisualEffectView
#else
/// Canonical UIKit backdrop blur surface (`UIVisualEffectView`) shared by `apple-common` and `swiftui-kit`.
@interface NveAppleBlurSurfaceView : UIVisualEffectView
#endif
@property (nonatomic, readonly) uint32_t nveBlurMaterialRaw;
@property (nonatomic, readonly) float nveBlurIntensity;
@property (nonatomic, readonly) float nveEffectiveAlpha;
@property (nonatomic, readonly) BOOL nveHasTint;
/// Packed little-endian RGBA (`r | g << 8 | b << 16 | a << 24`).
@property (nonatomic, readonly) uint32_t nveTintRgba;
@property (nonatomic, readonly, nullable) NveBlurPlatformView *nveTintOverlayView;

/// Applies blur material (`NveAppleBlurMaterial`), intensity `[0, 1]`, optional LE RGBA tint,
/// base opacity `[0, 1]`, and visibility onto the platform visual effect view.
- (void)applyBlurMaterialRaw:(uint32_t)materialRaw
                   intensity:(float)intensity
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NVE_BLUR_APPLE_CORE_H */
