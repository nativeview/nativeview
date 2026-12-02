#import "nve_blur_apple_core.h"

#include <math.h>

#if !__has_feature(objc_arc)
#error "nve_blur_apple_core.m requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_WATCH

static float nve_blur_clamp01(float v) {
  if (!isfinite(v)) return 1.0f;
  if (v < 0.0f) return 0.0f;
  if (v > 1.0f) return 1.0f;
  return v;
}

#if TARGET_OS_OSX
static NSVisualEffectMaterial nve_map_macos_blur_material(uint32_t raw) {
  switch (raw) {
    case NVE_APPLE_BLUR_MATERIAL_ULTRA_THIN:
      return NSVisualEffectMaterialUnderPageBackground;
    case NVE_APPLE_BLUR_MATERIAL_THIN:
      return NSVisualEffectMaterialPopover;
    case NVE_APPLE_BLUR_MATERIAL_REGULAR:
      return NSVisualEffectMaterialSidebar;
    case NVE_APPLE_BLUR_MATERIAL_THICK:
      return NSVisualEffectMaterialHeaderView;
    case NVE_APPLE_BLUR_MATERIAL_CHROME:
      return NSVisualEffectMaterialTitlebar;
    case NVE_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL:
      return NSVisualEffectMaterialContentBackground;
    default:
      return NSVisualEffectMaterialSidebar;
  }
}

static NSColor *nve_blur_nscolor_from_rgba(uint32_t rgba) {
  return [NSColor colorWithSRGBRed:(CGFloat)(rgba & 0xFFu) / 255.0
                             green:(CGFloat)((rgba >> 8u) & 0xFFu) / 255.0
                              blue:(CGFloat)((rgba >> 16u) & 0xFFu) / 255.0
                             alpha:(CGFloat)((rgba >> 24u) & 0xFFu) / 255.0];
}

/// Click-through tint overlay subview for AppKit `NSVisualEffectView`.
@interface NveAppleBlurTintOverlayView : NSView
@end

@implementation NveAppleBlurTintOverlayView
- (BOOL)isFlipped {
  return YES;
}
- (nullable NSView *)hitTest:(NSPoint)point {
  (void)point;
  return nil;
}
@end
#else
static UIBlurEffectStyle nve_map_ios_blur_style(uint32_t raw) {
  switch (raw) {
    case NVE_APPLE_BLUR_MATERIAL_ULTRA_THIN:
      return UIBlurEffectStyleSystemUltraThinMaterial;
    case NVE_APPLE_BLUR_MATERIAL_THIN:
      return UIBlurEffectStyleSystemThinMaterial;
    case NVE_APPLE_BLUR_MATERIAL_REGULAR:
      return UIBlurEffectStyleSystemMaterial;
    case NVE_APPLE_BLUR_MATERIAL_THICK:
      return UIBlurEffectStyleSystemThickMaterial;
    case NVE_APPLE_BLUR_MATERIAL_CHROME:
      return UIBlurEffectStyleSystemChromeMaterial;
    case NVE_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL:
      return UIBlurEffectStyleSystemMaterial;
    default:
      return UIBlurEffectStyleSystemMaterial;
  }
}

static UIColor *nve_blur_uicolor_from_rgba(uint32_t rgba) {
  return [UIColor colorWithRed:(CGFloat)(rgba & 0xFFu) / 255.0
                         green:(CGFloat)((rgba >> 8u) & 0xFFu) / 255.0
                          blue:(CGFloat)((rgba >> 16u) & 0xFFu) / 255.0
                         alpha:(CGFloat)((rgba >> 24u) & 0xFFu) / 255.0];
}
#endif

NS_ASSUME_NONNULL_BEGIN

@interface NveAppleBlurSurfaceView ()
@property (nonatomic, readwrite) uint32_t nveBlurMaterialRaw;
@property (nonatomic, readwrite) float nveBlurIntensity;
@property (nonatomic, readwrite) float nveEffectiveAlpha;
@property (nonatomic, readwrite) BOOL nveHasTint;
@property (nonatomic, readwrite) uint32_t nveTintRgba;
@end

@implementation NveAppleBlurSurfaceView {
#if TARGET_OS_OSX
  NveAppleBlurTintOverlayView *_tintOverlay;
#endif
}

- (instancetype)initWithFrame:(CGRect)frame {
#if TARGET_OS_OSX
  self = [super initWithFrame:frame];
  if (self) {
    self.wantsLayer = YES;
    self.blendingMode = NSVisualEffectBlendingModeWithinWindow;
    self.state = NSVisualEffectStateActive;
    self.material = NSVisualEffectMaterialSidebar;
    _tintOverlay = [[NveAppleBlurTintOverlayView alloc] initWithFrame:self.bounds];
    _tintOverlay.wantsLayer = YES;
    _tintOverlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [self addSubview:_tintOverlay];
  }
#else
  self = [super initWithEffect:[UIBlurEffect effectWithStyle:UIBlurEffectStyleSystemMaterial]];
  if (self) {
    self.frame = frame;
    self.clipsToBounds = YES;
  }
#endif
  if (self) {
    _nveBlurMaterialRaw = NVE_APPLE_BLUR_MATERIAL_REGULAR;
    _nveBlurIntensity = 1.0f;
    _nveEffectiveAlpha = 1.0f;
    _nveHasTint = NO;
    _nveTintRgba = 0u;
  }
  return self;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}
#endif

- (nullable NveBlurPlatformView *)nveTintOverlayView {
#if TARGET_OS_OSX
  return _tintOverlay;
#else
  return self.contentView;
#endif
}

- (void)applyBlurMaterialRaw:(uint32_t)materialRaw
                   intensity:(float)intensity
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible {
  const uint32_t resolvedMat =
      materialRaw <= NVE_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL ? materialRaw : NVE_APPLE_BLUR_MATERIAL_REGULAR;
  const float clampedIntensity = nve_blur_clamp01(intensity);
  const float clampedBase = nve_blur_clamp01(baseOpacity);
  const float effectiveAlpha = visible ? (clampedBase * clampedIntensity) : 0.0f;

  _nveBlurMaterialRaw = resolvedMat;
  _nveBlurIntensity = clampedIntensity;
  _nveEffectiveAlpha = effectiveAlpha;
  _nveHasTint = hasTint ? YES : NO;
  _nveTintRgba = hasTint ? tintRgba : 0u;

#if TARGET_OS_OSX
  self.material = nve_map_macos_blur_material(resolvedMat);
  self.alphaValue = (CGFloat)effectiveAlpha;
  if (_tintOverlay != nil) {
    _tintOverlay.frame = self.bounds;
    _tintOverlay.layer.backgroundColor =
        hasTint ? nve_blur_nscolor_from_rgba(tintRgba).CGColor : [NSColor clearColor].CGColor;
  }
#else
  self.effect = [UIBlurEffect effectWithStyle:nve_map_ios_blur_style(resolvedMat)];
  self.alpha = (CGFloat)effectiveAlpha;
  self.contentView.backgroundColor =
      hasTint ? nve_blur_uicolor_from_rgba(tintRgba) : [UIColor clearColor];
#endif
}

@end

NS_ASSUME_NONNULL_END

#endif
