#import "nv/glass/apple/core.h"
#include "nv/glass/nv_glass_policy.generated.h"

#include <math.h>

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_WATCH

static const uint32_t kNvGlassFlagInteractive = 1u << 0;

static CGFloat nv_glass_clamp_radius(CGFloat radius, CGRect bounds) {
  if (!isfinite(radius) || radius <= 0.0) return 0.0;
  const CGFloat minSide = fmin(bounds.size.width, bounds.size.height);
  if (!isfinite(minSide) || minSide <= 0.0) return 0.0;
  return fmin(radius, minSide * 0.5);
}

static CGFloat nv_glass_sanitize_spacing(CGFloat spacing) {
  if (!isfinite(spacing) || spacing < 0.0) return 24.0;
  return fmin(spacing, 128.0);
}

static float nv_glass_clamp01(float v, float def) {
  if (!isfinite(v) || v < 0.0f) return def;
  if (v > 1.0f) return 1.0f;
  return v;
}

#if TARGET_OS_OSX
static NSColor *nv_glass_nscolor(uint32_t rgba) {
  return [NSColor colorWithSRGBRed:(CGFloat)(rgba & 0xFFu) / 255.0
                             green:(CGFloat)((rgba >> 8u) & 0xFFu) / 255.0
                              blue:(CGFloat)((rgba >> 16u) & 0xFFu) / 255.0
                             alpha:(CGFloat)((rgba >> 24u) & 0xFFu) / 255.0];
}

@interface NvGlassFlippedContentView : NSView
@end
@implementation NvGlassFlippedContentView
- (BOOL)isFlipped { return YES; }
@end

@interface NvGlassRimOverlayView : NSView
@end
@implementation NvGlassRimOverlayView
- (BOOL)isFlipped { return YES; }
- (nullable NSView *)hitTest:(NSPoint)point { (void)point; return nil; }
@end
#else
static UIColor *nv_glass_uicolor(uint32_t rgba) {
  return [UIColor colorWithRed:(CGFloat)(rgba & 0xFFu) / 255.0
                         green:(CGFloat)((rgba >> 8u) & 0xFFu) / 255.0
                          blue:(CGFloat)((rgba >> 16u) & 0xFFu) / 255.0
                         alpha:(CGFloat)((rgba >> 24u) & 0xFFu) / 255.0];
}
#endif

NS_ASSUME_NONNULL_BEGIN

@interface NvAppleGlassSurfaceView ()
@property (nonatomic, readwrite) uint32_t nvGlassVariantRaw;
@property (nonatomic, readwrite) uint32_t nvGlassFlags;
@property (nonatomic, readwrite) BOOL nvGlassHasTint;
@property (nonatomic, readwrite) uint32_t nvGlassTintRgba;
@property (nonatomic, readwrite) float nvGlassRefraction;
@property (nonatomic, readwrite) float nvGlassSpecular;
@property (nonatomic, readwrite) CGFloat nvGlassCornerRadius;
@property (nonatomic, readwrite) BOOL nvGlassContinuousCorners;
@property (nonatomic, readwrite) CGFloat nvGlassMergeSpacing;
@property (nonatomic, readwrite) BOOL nvUsingNativeLiquidGlass;
@end

@implementation NvAppleGlassSurfaceView {
  BOOL _isContainer;
  CGFloat _requestedRadius;
  BOOL _continuousCorners;
#if TARGET_OS_OSX
  NSView *_hostView; // NSGlassEffectView / NSGlassEffectContainerView (macOS 26+) or NSVisualEffectView fallback
  NvGlassFlippedContentView *_childContainer;
  NvGlassRimOverlayView *_fallbackTintAndRim;
#else
  UIView *_fallbackRimView;
#endif
}

- (instancetype)initWithFrame:(CGRect)frame {
  return [self initWithFrame:frame isContainer:NO];
}

- (instancetype)initWithFrame:(CGRect)frame isContainer:(BOOL)isContainer {
#if TARGET_OS_OSX
  self = [super initWithFrame:frame];
  if (self) {
    _isContainer = isContainer;
    self.wantsLayer = YES;
    _childContainer = [[NvGlassFlippedContentView alloc] initWithFrame:self.bounds];
    _childContainer.wantsLayer = YES;
    _childContainer.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;

    if (@available(macOS 26.0, *)) {
      _nvUsingNativeLiquidGlass = YES;
      if (isContainer) {
        NSGlassEffectContainerView *cv = [[NSGlassEffectContainerView alloc] initWithFrame:self.bounds];
        cv.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        cv.spacing = 24.0;
        cv.contentView = _childContainer;
        _hostView = cv;
      } else {
        NSGlassEffectView *gv = [[NSGlassEffectView alloc] initWithFrame:self.bounds];
        gv.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        gv.style = NSGlassEffectViewStyleRegular;
        gv.contentView = _childContainer;
        _hostView = gv;
      }
      [self addSubview:_hostView];
    } else {
      _nvUsingNativeLiquidGlass = NO;
      if (isContainer) {
        _hostView = _childContainer;
        [self addSubview:_childContainer];
      } else {
        NSVisualEffectView *ve = [[NSVisualEffectView alloc] initWithFrame:self.bounds];
        ve.wantsLayer = YES;
        ve.blendingMode = NSVisualEffectBlendingModeWithinWindow;
        ve.state = NSVisualEffectStateActive;
        ve.material = NSVisualEffectMaterialPopover;
        ve.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        _fallbackTintAndRim = [[NvGlassRimOverlayView alloc] initWithFrame:self.bounds];
        _fallbackTintAndRim.wantsLayer = YES;
        _fallbackTintAndRim.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [ve addSubview:_fallbackTintAndRim];
        [ve addSubview:_childContainer];
        _hostView = ve;
        [self addSubview:ve];
      }
    }
  }
#else
  UIVisualEffect *initialEffect = nil;
  BOOL nativeGlass = NO;
#if !TARGET_OS_VISION && !TARGET_OS_TV
  if (@available(iOS 26.0, *)) {
    nativeGlass = YES;
    if (isContainer) {
      UIGlassContainerEffect *ce = [[UIGlassContainerEffect alloc] init];
      ce.spacing = 24.0;
      initialEffect = ce;
    } else {
      initialEffect = [UIGlassEffect effectWithStyle:UIGlassEffectStyleRegular];
    }
  }
#endif
  if (initialEffect == nil && !isContainer) {
#if TARGET_OS_TV
    initialEffect = [UIBlurEffect effectWithStyle:UIBlurEffectStyleRegular];
#else
    initialEffect = [UIBlurEffect effectWithStyle:UIBlurEffectStyleSystemThinMaterial];
#endif
  }
  self = [super initWithEffect:initialEffect];
  if (self) {
    self.frame = frame;
    _isContainer = isContainer;
    _nvUsingNativeLiquidGlass = nativeGlass;
    if (!nativeGlass && !isContainer) {
      _fallbackRimView = [[UIView alloc] initWithFrame:self.bounds];
      _fallbackRimView.userInteractionEnabled = NO;
      _fallbackRimView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
      [self.contentView addSubview:_fallbackRimView];
    }
  }
#endif
  if (self) {
    _nvGlassVariantRaw = isContainer ? NV_APPLE_GLASS_VARIANT_CONTAINER : NV_APPLE_GLASS_VARIANT_REGULAR;
    _nvGlassFlags = 0u;
    _nvGlassHasTint = NO;
    _nvGlassTintRgba = 0u;
    _nvGlassRefraction = -1.0f;
    _nvGlassSpecular = -1.0f;
    _requestedRadius = 0.0;
    _nvGlassCornerRadius = 0.0;
    _continuousCorners = NO;
    _nvGlassContinuousCorners = NO;
    _nvGlassMergeSpacing = (CGFloat)NV_GLASS_DEFAULT_MERGE_SPACING_PX;
  }
  return self;
}

- (NvGlassPlatformView *)nvChildContainer {
#if TARGET_OS_OSX
  return _childContainer;
#else
  return self.contentView;
#endif
}

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }

- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  [self _syncGeometry];
}

- (void)layout {
  [super layout];
  [self _syncGeometry];
}
#else
- (void)layoutSubviews {
  [super layoutSubviews];
  [self _syncGeometry];
}
#endif

- (void)_syncGeometry {
  const CGFloat r = nv_glass_clamp_radius(_requestedRadius, self.bounds);
  _nvGlassCornerRadius = r;
  _nvGlassContinuousCorners = _continuousCorners;
#if TARGET_OS_OSX
  if (_hostView != nil) _hostView.frame = self.bounds;
  if (_childContainer != nil) _childContainer.frame = self.bounds;
  if (@available(macOS 26.0, *)) {
    if ([_hostView isKindOfClass:[NSGlassEffectView class]]) {
      NSGlassEffectView *gv = (NSGlassEffectView *)_hostView;
      gv.cornerRadius = r;
    }
  } else {
    if (_hostView != nil && _hostView.layer != nil) {
      _hostView.layer.cornerRadius = r;
      if (@available(macOS 10.15, *)) {
        _hostView.layer.cornerCurve = _continuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
      }
      _hostView.layer.masksToBounds = (r > 0.0);
    }
    if (_fallbackTintAndRim != nil) {
      _fallbackTintAndRim.frame = self.bounds;
      _fallbackTintAndRim.layer.cornerRadius = r;
      _fallbackTintAndRim.layer.masksToBounds = (r > 0.0);
    }
  }
#else
  if (!_isContainer) {
    self.layer.cornerRadius = r;
    if (@available(iOS 13.0, tvOS 13.0, *)) {
      self.layer.cornerCurve = _continuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
    }
    self.clipsToBounds = (r > 0.0);
    self.contentView.layer.cornerRadius = r;
    if (@available(iOS 13.0, tvOS 13.0, *)) {
      self.contentView.layer.cornerCurve = _continuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
    }
    if (_fallbackRimView != nil) {
      _fallbackRimView.frame = self.bounds;
      _fallbackRimView.layer.cornerRadius = r;
      _fallbackRimView.clipsToBounds = (r > 0.0);
    }
  }
#endif
}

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
           continuousCorners:(BOOL)continuousCorners {
  const BOOL interactive = (flags & kNvGlassFlagInteractive) != 0u;
  const CGFloat spacing = nv_glass_sanitize_spacing(mergeSpacing);
  const float op = nv_glass_clamp01(baseOpacity, 1.0f);
  const float spec = nv_glass_clamp01(specular, variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR ? 0.90f : 0.85f);

  _nvGlassVariantRaw = variantRaw;
  _nvGlassFlags = flags;
  _nvGlassHasTint = hasTint;
  _nvGlassTintRgba = tintRgba;
  _nvGlassRefraction = refraction;
  _nvGlassSpecular = spec;
  _nvGlassMergeSpacing = spacing;
  _requestedRadius = isfinite(cornerRadius) && cornerRadius > 0.0 ? cornerRadius : 0.0;
  _continuousCorners = continuousCorners;

#if TARGET_OS_OSX
  self.hidden = !visible;
  self.alphaValue = visible ? (CGFloat)op : 0.0;
  if (@available(macOS 26.0, *)) {
    if ([_hostView isKindOfClass:[NSGlassEffectContainerView class]]) {
      NSGlassEffectContainerView *cv = (NSGlassEffectContainerView *)_hostView;
      cv.spacing = spacing;
    } else if ([_hostView isKindOfClass:[NSGlassEffectView class]]) {
      NSGlassEffectView *gv = (NSGlassEffectView *)_hostView;
      gv.style = (variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR)
          ? NSGlassEffectViewStyleClear
          : NSGlassEffectViewStyleRegular;
      if (hasTint && ((tintRgba >> 24u) & 0xFFu) > 0u) {
        gv.tintColor = nv_glass_nscolor(tintRgba);
      } else if (variantRaw == NV_APPLE_GLASS_VARIANT_TINTED) {
        gv.tintColor = [NSColor colorWithSRGBRed:0.945 green:0.961 blue:0.976 alpha:0.25];
      } else {
        gv.tintColor = nil;
      }
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 270000
      if (@available(macOS 27.0, *)) {
        gv.effectIsInteractive = interactive;
      }
#endif
    }
  } else if (_fallbackTintAndRim != nil) {
    NSColor *bg = nil;
    if (hasTint && ((tintRgba >> 24u) & 0xFFu) > 0u) {
      bg = nv_glass_nscolor(tintRgba);
    } else if (variantRaw == NV_APPLE_GLASS_VARIANT_TINTED) {
      bg = [NSColor colorWithSRGBRed:0.945 green:0.961 blue:0.976 alpha:0.26];
    } else {
      bg = [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR ? 0.08 : 0.14];
    }
    _fallbackTintAndRim.layer.backgroundColor = bg.CGColor;
    _fallbackTintAndRim.layer.borderWidth = 1.0;
    _fallbackTintAndRim.layer.borderColor = [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.45 * spec].CGColor;
  }
#else
  self.hidden = !visible;
  self.alpha = visible ? (CGFloat)op : 0.0;
#if !TARGET_OS_VISION && !TARGET_OS_TV
  if (@available(iOS 26.0, *)) {
    _nvUsingNativeLiquidGlass = YES;
    if (variantRaw == NV_APPLE_GLASS_VARIANT_CONTAINER) {
      _isContainer = YES;
      UIGlassContainerEffect *ce = [[UIGlassContainerEffect alloc] init];
      ce.spacing = spacing;
      self.effect = ce;
    } else {
      _isContainer = NO;
      UIGlassEffectStyle style = (variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR)
          ? UIGlassEffectStyleClear
          : UIGlassEffectStyleRegular;
      UIGlassEffect *ge = [UIGlassEffect effectWithStyle:style];
      ge.interactive = interactive;
      if (hasTint && ((tintRgba >> 24u) & 0xFFu) > 0u) {
        ge.tintColor = nv_glass_uicolor(tintRgba);
      } else if (variantRaw == NV_APPLE_GLASS_VARIANT_TINTED) {
        ge.tintColor = [UIColor colorWithRed:0.945 green:0.961 blue:0.976 alpha:0.25];
      } else {
        ge.tintColor = nil;
      }
      self.effect = ge;
    }
  } else
#endif
  {
    _nvUsingNativeLiquidGlass = NO;
    if (variantRaw == NV_APPLE_GLASS_VARIANT_CONTAINER) {
      self.effect = nil;
      _fallbackRimView.hidden = YES;
    } else {
      _fallbackRimView.hidden = NO;
      UIColor *bg = (hasTint && ((tintRgba >> 24u) & 0xFFu) > 0u)
          ? nv_glass_uicolor(tintRgba)
          : [UIColor colorWithRed:1.0 green:1.0 blue:1.0 alpha:variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR ? 0.08 : 0.16];
      _fallbackRimView.backgroundColor = bg;
      _fallbackRimView.layer.borderWidth = 1.0;
      _fallbackRimView.layer.borderColor = [UIColor colorWithRed:1.0 green:1.0 blue:1.0 alpha:0.45 * spec].CGColor;
    }
  }
#endif
  [self _syncGeometry];
}

@end

NS_ASSUME_NONNULL_END
#endif
