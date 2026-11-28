#pragma once

#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NveBlurPlatformView;
typedef NSColor NveBlurPlatformColor;
#elif !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
typedef UIView NveBlurPlatformView;
typedef UIColor NveBlurPlatformColor;
#endif

#if !TARGET_OS_WATCH
#import "NveAppleTablePlugin.h"
#endif

#include <cstdint>
#include <memory>
#include <optional>

namespace nve::blur::apple {

enum class BlurMaterial : uint32_t {
  UltraThin = 0,
  Thin = 1,
  Regular = 2,
  Thick = 3,
  Chrome = 4,
  SystemMaterial = 5,
};

struct BlurSurfaceProps {
  BlurMaterial material{BlurMaterial::Regular};
  float intensity{1.0f};
  std::optional<uint32_t> tint_rgba;
};

#if !TARGET_OS_WATCH
/// Converts a canonical NVE little-endian packed RGBA8888 (`r | (g<<8) | (b<<16) | (a<<24)`)
/// color to `NSColor` / `UIColor`.
NveBlurPlatformColor *_Nonnull color_from_rgba(uint32_t rgba);

/// Returns a `TablePlugin` binding `nve.blur_surface` (`NVE_TABLE_BLUR_SURFACE_DESC`) to
/// `NveAppleBlurSurfaceView` via `nve::host::BoundTable`.
std::shared_ptr<nve::apple::TablePlugin> make_blur_table_plugin();
#endif

}  // namespace nve::blur::apple

#if !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

#if TARGET_OS_OSX
/// AppKit native backdrop blur surface backed by `NSVisualEffectView` for `nve.blur_surface`.
@interface NveAppleBlurSurfaceView : NSVisualEffectView
#else
/// UIKit native backdrop blur surface backed by `UIVisualEffectView` for `nve.blur_surface`.
@interface NveAppleBlurSurfaceView : UIVisualEffectView
#endif
@property (nonatomic, readonly) nve::blur::apple::BlurMaterial nveBlurMaterial;
@property (nonatomic, readonly) float nveBlurIntensity;
@property (nonatomic, readonly) float nveEffectiveAlpha;
@property (nonatomic, readonly) BOOL nveHasTint;
@property (nonatomic, readonly) uint32_t nveTintRgba;
@property (nonatomic, readonly, nullable) NveBlurPlatformView *nveTintOverlayView;

- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props;
- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props
           baseOpacity:(float)baseOpacity
               visible:(BOOL)visible;
@end

NS_ASSUME_NONNULL_END
#endif
