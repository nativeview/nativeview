#import "nv/blur/apple/core.h"

#include <math.h>

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_WATCH

static float nv_blur_clamp01(float v) {
  if (!isfinite(v)) return 1.0f;
  if (v < 0.0f) return 0.0f;
  if (v > 1.0f) return 1.0f;
  return v;
}

static CGFloat nv_blur_clamp_radius(CGFloat radius, CGRect bounds) {
  if (!isfinite(radius) || radius <= 0.0) return 0.0;
  const CGFloat minSide = fmin(bounds.size.width, bounds.size.height);
  if (!isfinite(minSide) || minSide <= 0.0) return 0.0;
  return fmin(radius, minSide * 0.5);
}

#if TARGET_OS_OSX
static NSVisualEffectMaterial nv_map_macos_blur_material(uint32_t raw) {
  switch (raw) {
    case NV_APPLE_BLUR_MATERIAL_ULTRA_THIN:
      return NSVisualEffectMaterialUnderPageBackground;
    case NV_APPLE_BLUR_MATERIAL_THIN:
      return NSVisualEffectMaterialPopover;
    case NV_APPLE_BLUR_MATERIAL_REGULAR:
      return NSVisualEffectMaterialSidebar;
    case NV_APPLE_BLUR_MATERIAL_THICK:
      return NSVisualEffectMaterialHeaderView;
    case NV_APPLE_BLUR_MATERIAL_CHROME:
      return NSVisualEffectMaterialTitlebar;
    case NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL:
      return NSVisualEffectMaterialContentBackground;
    default:
      return NSVisualEffectMaterialSidebar;
  }
}

static NSColor *nv_blur_nscolor_from_rgba(uint32_t rgba) {
  return [NSColor colorWithSRGBRed:(CGFloat)(rgba & 0xFFu) / 255.0
                             green:(CGFloat)((rgba >> 8u) & 0xFFu) / 255.0
                              blue:(CGFloat)((rgba >> 16u) & 0xFFu) / 255.0
                             alpha:(CGFloat)((rgba >> 24u) & 0xFFu) / 255.0];
}

static NSImage *nv_blur_rounded_mask_image(CGFloat radius) {
  const CGFloat edge = ceil(radius) * 2.0 + 1.0;
  NSImage *image = [NSImage imageWithSize:NSMakeSize(edge, edge)
                                  flipped:NO
                           drawingHandler:^BOOL(NSRect dstRect) {
                             [[NSColor blackColor] setFill];
                             [[NSBezierPath bezierPathWithRoundedRect:dstRect xRadius:radius yRadius:radius] fill];
                             return YES;
                           }];
  image.capInsets = NSEdgeInsetsMake(radius, radius, radius, radius);
  image.resizingMode = NSImageResizingModeStretch;
  return image;
}

static NSImage *nv_blur_continuous_mask_image(CGFloat radius, CGSize size) {
  const CGFloat w = fmax(ceil(size.width), 1.0);
  const CGFloat h = fmax(ceil(size.height), 1.0);
  CALayer *maskLayer = [CALayer layer];
  maskLayer.frame = CGRectMake(0.0, 0.0, w, h);
  maskLayer.backgroundColor = [NSColor blackColor].CGColor;
  maskLayer.cornerRadius = radius;
  if (@available(macOS 10.15, *)) {
    maskLayer.cornerCurve = kCACornerCurveContinuous;
  }
  maskLayer.masksToBounds = YES;
  return [NSImage imageWithSize:NSMakeSize(w, h)
                        flipped:NO
                 drawingHandler:^BOOL(NSRect dstRect) {
                   (void)dstRect;
                   CGContextRef ctx = [NSGraphicsContext currentContext].CGContext;
                   if (ctx == NULL) return NO;
                   [maskLayer renderInContext:ctx];
                   return YES;
                 }];
}

/// Click-through tint overlay subview for AppKit `NSVisualEffectView`.
@interface NvAppleBlurTintOverlayView : NSView
@end

@implementation NvAppleBlurTintOverlayView
- (BOOL)isFlipped {
  return YES;
}
- (nullable NSView *)hitTest:(NSPoint)point {
  (void)point;
  return nil;
}
@end
#else
static UIBlurEffectStyle nv_map_ios_blur_style(uint32_t raw) {
#if TARGET_OS_TV
  switch (raw) {
    case NV_APPLE_BLUR_MATERIAL_ULTRA_THIN:
      return UIBlurEffectStyleLight;
    case NV_APPLE_BLUR_MATERIAL_THIN:
      return UIBlurEffectStyleRegular;
    case NV_APPLE_BLUR_MATERIAL_REGULAR:
      return UIBlurEffectStyleRegular;
    case NV_APPLE_BLUR_MATERIAL_THICK:
      return UIBlurEffectStyleProminent;
    case NV_APPLE_BLUR_MATERIAL_CHROME:
      return UIBlurEffectStyleDark;
    case NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL:
      return UIBlurEffectStyleRegular;
    default:
      return UIBlurEffectStyleRegular;
  }
#else
  switch (raw) {
    case NV_APPLE_BLUR_MATERIAL_ULTRA_THIN:
      return UIBlurEffectStyleSystemUltraThinMaterial;
    case NV_APPLE_BLUR_MATERIAL_THIN:
      return UIBlurEffectStyleSystemThinMaterial;
    case NV_APPLE_BLUR_MATERIAL_REGULAR:
      return UIBlurEffectStyleSystemMaterial;
    case NV_APPLE_BLUR_MATERIAL_THICK:
      return UIBlurEffectStyleSystemThickMaterial;
    case NV_APPLE_BLUR_MATERIAL_CHROME:
      return UIBlurEffectStyleSystemChromeMaterial;
    case NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL:
      return UIBlurEffectStyleSystemMaterial;
    default:
      return UIBlurEffectStyleSystemMaterial;
  }
#endif
}

static UIColor *nv_blur_uicolor_from_rgba(uint32_t rgba) {
  return [UIColor colorWithRed:(CGFloat)(rgba & 0xFFu) / 255.0
                         green:(CGFloat)((rgba >> 8u) & 0xFFu) / 255.0
                          blue:(CGFloat)((rgba >> 16u) & 0xFFu) / 255.0
                         alpha:(CGFloat)((rgba >> 24u) & 0xFFu) / 255.0];
}
#endif

NS_ASSUME_NONNULL_BEGIN

@interface NvAppleBlurSurfaceView ()
@property (nonatomic, readwrite) uint32_t nvBlurMaterialRaw;
@property (nonatomic, readwrite) float nvBlurIntensity;
@property (nonatomic, readwrite) float nvEffectiveAlpha;
@property (nonatomic, readwrite) BOOL nvHasTint;
@property (nonatomic, readwrite) uint32_t nvTintRgba;
@property (nonatomic, readwrite) CGFloat nvBlurCornerRadius;
@property (nonatomic, readwrite) BOOL nvBlurContinuousCorners;
@end

@implementation NvAppleBlurSurfaceView {
#if TARGET_OS_OSX
  NvAppleBlurTintOverlayView *_tintOverlay;
  CGFloat _nvAppliedMaskRadius;
  BOOL _nvAppliedMaskContinuous;
  CGSize _nvAppliedMaskSize;
#else
  UIBlurEffectStyle _nvAppliedBlurStyle;
  BOOL _nvBlurImposedClip;
#endif
  CGFloat _nvRequestedCornerRadius;
  BOOL _nvContinuousCorners;
}

- (instancetype)initWithFrame:(CGRect)frame {
#if TARGET_OS_OSX
  self = [super initWithFrame:frame];
  if (self) {
    self.wantsLayer = YES;
    self.blendingMode = NSVisualEffectBlendingModeWithinWindow;
    self.state = NSVisualEffectStateActive;
    self.material = NSVisualEffectMaterialSidebar;
    _tintOverlay = [[NvAppleBlurTintOverlayView alloc] initWithFrame:self.bounds];
    _tintOverlay.wantsLayer = YES;
    _tintOverlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [self addSubview:_tintOverlay];
  }
#else
  const UIBlurEffectStyle initialStyle = nv_map_ios_blur_style(NV_APPLE_BLUR_MATERIAL_REGULAR);
  self = [super initWithEffect:[UIBlurEffect effectWithStyle:initialStyle]];
  if (self) {
    self.frame = frame;
    _nvAppliedBlurStyle = initialStyle;
    _nvBlurImposedClip = NO;
  }
#endif
  if (self) {
    _nvBlurMaterialRaw = NV_APPLE_BLUR_MATERIAL_REGULAR;
    _nvBlurIntensity = 1.0f;
    _nvEffectiveAlpha = 1.0f;
    _nvHasTint = NO;
    _nvTintRgba = 0u;
    _nvRequestedCornerRadius = 0.0;
    _nvBlurCornerRadius = 0.0;
    _nvContinuousCorners = NO;
    _nvBlurContinuousCorners = NO;
#if TARGET_OS_OSX
    _nvAppliedMaskRadius = -1.0;
    _nvAppliedMaskContinuous = NO;
    _nvAppliedMaskSize = CGSizeZero;
#endif
  }
  return self;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}

- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  [self _syncBlurCornerRadiusAndTintBounds];
}

- (void)layout {
  [super layout];
  [self _syncBlurCornerRadiusAndTintBounds];
}
#else
- (void)setClipsToBounds:(BOOL)clipsToBounds {
  _nvBlurImposedClip = NO;
  [super setClipsToBounds:clipsToBounds];
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [self _syncBlurCornerRadiusAndTintBounds];
}
#endif

- (void)_syncBlurCornerRadiusAndTintBounds {
  const CGFloat r = nv_blur_clamp_radius(_nvRequestedCornerRadius, self.bounds);
  _nvBlurCornerRadius = r;
  _nvBlurContinuousCorners = _nvContinuousCorners;
#if TARGET_OS_OSX
  self.wantsLayer = YES;
  const BOOL prevMasksToBounds = self.layer.masksToBounds;
  self.layer.cornerRadius = r;
  if (@available(macOS 10.15, *)) {
    self.layer.cornerCurve = _nvContinuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
  }
  const CGSize maskSize = self.bounds.size;
  const BOOL needsMaskUpdate =
      (_nvAppliedMaskRadius != r)
      || (_nvAppliedMaskContinuous != _nvContinuousCorners)
      || (_nvContinuousCorners && r > 0.0 && !CGSizeEqualToSize(_nvAppliedMaskSize, maskSize));
  if (needsMaskUpdate) {
    _nvAppliedMaskRadius = r;
    _nvAppliedMaskContinuous = _nvContinuousCorners;
    _nvAppliedMaskSize = maskSize;
    if (r > 0.0) {
      self.maskImage = _nvContinuousCorners
          ? nv_blur_continuous_mask_image(r, maskSize)
          : nv_blur_rounded_mask_image(r);
    } else {
      self.maskImage = nil;
    }
  }
  // AppKit's `setMaskImage:` can toggle `layer.masksToBounds`; keep caller ownership intact.
  self.layer.masksToBounds = prevMasksToBounds;
  if (_tintOverlay != nil) {
    _tintOverlay.frame = self.bounds;
    _tintOverlay.layer.cornerRadius = r;
    if (@available(macOS 10.15, *)) {
      _tintOverlay.layer.cornerCurve = _nvContinuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
    }
    _tintOverlay.layer.masksToBounds = (r > 0.0);
  }
#else
  self.layer.cornerRadius = r;
  if (@available(iOS 13.0, tvOS 13.0, *)) {
    self.layer.cornerCurve = _nvContinuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
  }
  if (r > 0.0) {
    if (!self.clipsToBounds) {
      [super setClipsToBounds:YES];
      _nvBlurImposedClip = YES;
    }
  } else if (_nvBlurImposedClip) {
    [super setClipsToBounds:NO];
    _nvBlurImposedClip = NO;
  }
  self.contentView.layer.cornerRadius = r;
  if (@available(iOS 13.0, tvOS 13.0, *)) {
    self.contentView.layer.cornerCurve = _nvContinuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
  }
  self.contentView.clipsToBounds = (r > 0.0);
#endif
}

- (void)applyBlurCornerRadius:(CGFloat)cornerRadius {
  [self applyBlurCornerRadius:cornerRadius continuousCorners:_nvContinuousCorners];
}

- (void)applyBlurCornerRadius:(CGFloat)cornerRadius continuousCorners:(BOOL)continuousCorners {
  _nvRequestedCornerRadius = (isfinite(cornerRadius) && cornerRadius > 0.0) ? cornerRadius : 0.0;
  _nvContinuousCorners = continuousCorners ? YES : NO;
  [self _syncBlurCornerRadiusAndTintBounds];
}

- (nullable NvBlurPlatformView *)nvTintOverlayView {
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
  [self applyBlurMaterialRaw:materialRaw
                   intensity:intensity
                     hasTint:hasTint
                    tintRgba:tintRgba
                 baseOpacity:baseOpacity
                     visible:visible
                cornerRadius:_nvRequestedCornerRadius];
}

- (void)applyBlurMaterialRaw:(uint32_t)materialRaw
                   intensity:(float)intensity
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible
                cornerRadius:(CGFloat)cornerRadius {
  [self applyBlurMaterialRaw:materialRaw
                   intensity:intensity
                     hasTint:hasTint
                    tintRgba:tintRgba
                 baseOpacity:baseOpacity
                     visible:visible
                cornerRadius:cornerRadius
           continuousCorners:_nvContinuousCorners];
}

- (void)applyBlurMaterialRaw:(uint32_t)materialRaw
                   intensity:(float)intensity
                     hasTint:(BOOL)hasTint
                    tintRgba:(uint32_t)tintRgba
                 baseOpacity:(float)baseOpacity
                     visible:(BOOL)visible
                cornerRadius:(CGFloat)cornerRadius
           continuousCorners:(BOOL)continuousCorners {
  const uint32_t resolvedMat =
      materialRaw <= NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL ? materialRaw : NV_APPLE_BLUR_MATERIAL_REGULAR;
  const float clampedIntensity = nv_blur_clamp01(intensity);
  const float clampedBase = nv_blur_clamp01(baseOpacity);
  const float effectiveAlpha = visible ? (clampedBase * clampedIntensity) : 0.0f;

  _nvBlurMaterialRaw = resolvedMat;
  _nvBlurIntensity = clampedIntensity;
  _nvEffectiveAlpha = effectiveAlpha;
  _nvHasTint = hasTint ? YES : NO;
  _nvTintRgba = hasTint ? tintRgba : 0u;
  _nvRequestedCornerRadius = (isfinite(cornerRadius) && cornerRadius > 0.0) ? cornerRadius : 0.0;
  _nvContinuousCorners = continuousCorners ? YES : NO;

#if TARGET_OS_OSX
  self.wantsLayer = YES;
  const BOOL prevMasksToBounds = self.layer.masksToBounds;
  self.material = nv_map_macos_blur_material(resolvedMat);
  self.layer.masksToBounds = prevMasksToBounds;
  self.alphaValue = (CGFloat)effectiveAlpha;
  if (_tintOverlay != nil) {
    _tintOverlay.layer.backgroundColor =
        hasTint ? nv_blur_nscolor_from_rgba(tintRgba).CGColor : [NSColor clearColor].CGColor;
  }
#else
  const UIBlurEffectStyle targetStyle = nv_map_ios_blur_style(resolvedMat);
  if (self.effect == nil || _nvAppliedBlurStyle != targetStyle) {
    _nvAppliedBlurStyle = targetStyle;
    self.effect = [UIBlurEffect effectWithStyle:targetStyle];
  }
  self.alpha = (CGFloat)effectiveAlpha;
  self.contentView.backgroundColor =
      hasTint ? nv_blur_uicolor_from_rgba(tintRgba) : [UIColor clearColor];
#endif
  [self _syncBlurCornerRadiusAndTintBounds];
}

@end

NS_ASSUME_NONNULL_END

#endif
