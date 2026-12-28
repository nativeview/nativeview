#ifndef NV_GLASS_APPLE_CORE_H
#define NV_GLASS_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NvGlassPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NvGlassPlatformView;
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef enum NvAppleGlassVariant {
  NV_APPLE_GLASS_VARIANT_REGULAR = 0,
  NV_APPLE_GLASS_VARIANT_CLEAR = 1,
  NV_APPLE_GLASS_VARIANT_TINTED = NV_APPLE_GLASS_VARIANT_CLEAR + 1,
  NV_APPLE_GLASS_VARIANT_CONTAINER = 3,
} NvAppleGlassVariant;

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

/// Native Apple Liquid Glass surface / container view shared by AppKit, UIKit, and SwiftUI:
/// - iOS 26+: real `UIVisualEffectView` configured with `UIGlassEffect` or `UIGlassContainerEffect`.
/// - macOS 26+: real `NSGlassEffectView` or `NSGlassEffectContainerView` hosted inside a flipped
///   container with child views mounted into `.contentView` so AppKit merges sibling glass views.
/// - Older OS / tvOS / visionOS: `UIVisualEffectView` (`UIBlurEffect`) / `NSVisualEffectView` +
///   tint overlay + specular rim highlight layer fallback.
#if TARGET_OS_OSX
@interface NvAppleGlassSurfaceView : NSView
#else
@interface NvAppleGlassSurfaceView : UIVisualEffectView
#endif
@property (nonatomic, readonly) uint32_t nvGlassVariantRaw;
@property (nonatomic, readonly) uint32_t nvGlassFlags;
@property (nonatomic, readonly) BOOL nvGlassHasTint;
@property (nonatomic, readonly) uint32_t nvGlassTintRgba;
@property (nonatomic, readonly) float nvGlassRefraction;
@property (nonatomic, readonly) float nvGlassSpecular;
@property (nonatomic, readonly) CGFloat nvGlassCornerRadius;
@property (nonatomic, readonly) BOOL nvGlassContinuousCorners;
@property (nonatomic, readonly) CGFloat nvGlassMergeSpacing;
@property (nonatomic, readonly) BOOL nvUsingNativeLiquidGlass;
@property (nonatomic, readonly) NvGlassPlatformView *nvChildContainer;

- (instancetype)initWithFrame:(CGRect)frame isContainer:(BOOL)isContainer;

- (void)applyGlassVariantRaw:(uint32_t)variantRaw
                       flags:(uint32_t)flags
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                  refraction:(float)refraction
                    specular:(float)specular
                mergeSpacing:(CGFloat)mergeSpacing
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible
                cornerRadius:(CGFloat)cornerRadius
           continuousCorners:(BOOL)continuousCorners;

- (void)applyGlassVariantRaw:(uint32_t)variantRaw
                       flags:(uint32_t)flags
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                  refraction:(float)refraction
                    specular:(float)specular
                mergeSpacing:(CGFloat)mergeSpacing
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible
               topLeftRadius:(CGFloat)topLeftRadius
              topRightRadius:(CGFloat)topRightRadius
           bottomRightRadius:(CGFloat)bottomRightRadius
            bottomLeftRadius:(CGFloat)bottomLeftRadius
           continuousCorners:(BOOL)continuousCorners;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NV_GLASS_APPLE_CORE_H */
