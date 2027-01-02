#import "nv/glass/apple/core.h"
#include "nv/glass/nv_glass_policy.generated.h"

#include <math.h>

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_WATCH

#ifndef NV_APPLE_HAS_LIQUID_GLASS_SDK
#if (TARGET_OS_OSX && defined(__MAC_OS_X_VERSION_MAX_ALLOWED) && __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000) || \
    (!TARGET_OS_OSX && !TARGET_OS_VISION && !TARGET_OS_TV && defined(__IPHONE_OS_VERSION_MAX_ALLOWED) && __IPHONE_OS_VERSION_MAX_ALLOWED >= 260000)
#define NV_APPLE_HAS_LIQUID_GLASS_SDK 1
#else
#define NV_APPLE_HAS_LIQUID_GLASS_SDK 0
#endif
#endif

#if NV_APPLE_HAS_LIQUID_GLASS_SDK
static const uint32_t kNvGlassFlagInteractive = 1u << 0;
#endif

static CGFloat nv_glass_sanitize_radius(CGFloat radius) {
  return (isfinite(radius) && radius > 0.0) ? radius : 0.0;
}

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
typedef NSColor NvGlassColor;
#else
typedef UIColor NvGlassColor;
#endif

static NvGlassColor *nv_glass_color(uint32_t rgba) {
  const CGFloat r = (CGFloat)(rgba & 0xFFu) / 255.0;
  const CGFloat g = (CGFloat)((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = (CGFloat)((rgba >> 16u) & 0xFFu) / 255.0;
  const CGFloat a = (CGFloat)((rgba >> 24u) & 0xFFu) / 255.0;
#if TARGET_OS_OSX
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
#else
  return [UIColor colorWithRed:r green:g blue:b alpha:a];
#endif
}

#if TARGET_OS_OSX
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
  CGFloat _requestedTL;
  CGFloat _requestedTR;
  CGFloat _requestedBR;
  CGFloat _requestedBL;
  BOOL _continuousCorners;
#if NV_APPLE_HAS_LIQUID_GLASS_SDK
  BOOL _appliedEffectInitialized;
  uint32_t _appliedEffectVariantRaw;
  BOOL _appliedEffectInteractive;
  BOOL _appliedEffectHasTint;
  uint32_t _appliedEffectTintRgba;
  CGFloat _appliedEffectSpacing;
  BOOL _appliedCornersInitialized;
  CGFloat _appliedTL;
#if !TARGET_OS_OSX
  CGFloat _appliedTR;
  CGFloat _appliedBR;
  CGFloat _appliedBL;
#endif
#endif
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

#if NV_APPLE_HAS_LIQUID_GLASS_SDK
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
    } else
#endif
    {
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
#if NV_APPLE_HAS_LIQUID_GLASS_SDK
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
    _requestedTL = 0.0;
    _requestedTR = 0.0;
    _requestedBR = 0.0;
    _requestedBL = 0.0;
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
  const CGFloat tl = nv_glass_clamp_radius(_requestedTL, self.bounds);
  const CGFloat tr = nv_glass_clamp_radius(_requestedTR, self.bounds);
  const CGFloat br = nv_glass_clamp_radius(_requestedBR, self.bounds);
  const CGFloat bl = nv_glass_clamp_radius(_requestedBL, self.bounds);
  const CGFloat maxR = fmax(fmax(tl, tr), fmax(br, bl));
  _nvGlassCornerRadius = maxR;
  _nvGlassContinuousCorners = _continuousCorners;
#if TARGET_OS_OSX
  if (_hostView != nil) _hostView.frame = self.bounds;
  if (_childContainer != nil) _childContainer.frame = self.bounds;
#if NV_APPLE_HAS_LIQUID_GLASS_SDK
  if (@available(macOS 26.0, *)) {
    if ([_hostView isKindOfClass:[NSGlassEffectView class]]) {
      if (!_appliedCornersInitialized || fabs(_appliedTL - maxR) > 1e-3) {
        NSGlassEffectView *gv = (NSGlassEffectView *)_hostView;
        gv.cornerRadius = maxR;
        _appliedCornersInitialized = YES;
        _appliedTL = maxR;
      }
    }
  } else
#endif
  {
    if (_hostView != nil && _hostView.layer != nil) {
      _hostView.layer.cornerRadius = maxR;
      if (@available(macOS 10.15, *)) {
        _hostView.layer.cornerCurve = _continuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
      }
      _hostView.layer.masksToBounds = (maxR > 0.0);
    }
    if (_fallbackTintAndRim != nil) {
      _fallbackTintAndRim.frame = self.bounds;
      _fallbackTintAndRim.layer.cornerRadius = maxR;
      _fallbackTintAndRim.layer.masksToBounds = (maxR > 0.0);
    }
  }
#else
  if (!_isContainer) {
#if NV_APPLE_HAS_LIQUID_GLASS_SDK
    if (@available(iOS 26.0, *)) {
      const BOOL cornersChanged = !_appliedCornersInitialized
          || fabs(_appliedTL - tl) > 1e-3
          || fabs(_appliedTR - tr) > 1e-3
          || fabs(_appliedBR - br) > 1e-3
          || fabs(_appliedBL - bl) > 1e-3;
      if (cornersChanged) {
        const BOOL uniform = fabs(tl - tr) <= 1e-3 && fabs(tr - br) <= 1e-3 && fabs(br - bl) <= 1e-3;
        if (uniform) {
          self.cornerConfiguration = [UICornerConfiguration
              configurationWithUniformRadius:[UICornerRadius fixedRadius:tl]];
        } else {
          self.cornerConfiguration = [UICornerConfiguration
              configurationWithTopLeftRadius:[UICornerRadius fixedRadius:tl]
                              topRightRadius:[UICornerRadius fixedRadius:tr]
                            bottomLeftRadius:[UICornerRadius fixedRadius:bl]
                           bottomRightRadius:[UICornerRadius fixedRadius:br]];
        }
        _appliedCornersInitialized = YES;
        _appliedTL = tl;
        _appliedTR = tr;
        _appliedBR = br;
        _appliedBL = bl;
      }
    } else
#endif
    {
      self.layer.cornerRadius = maxR;
      if (@available(iOS 13.0, tvOS 13.0, *)) {
        self.layer.cornerCurve = _continuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
      }
      self.clipsToBounds = (maxR > 0.0);
      self.contentView.layer.cornerRadius = maxR;
      if (@available(iOS 13.0, tvOS 13.0, *)) {
        self.contentView.layer.cornerCurve = _continuousCorners ? kCACornerCurveContinuous : kCACornerCurveCircular;
      }
      if (_fallbackRimView != nil) {
        _fallbackRimView.frame = self.bounds;
        _fallbackRimView.layer.cornerRadius = maxR;
        _fallbackRimView.clipsToBounds = (maxR > 0.0);
      }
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
  [self applyGlassVariantRaw:variantRaw
                       flags:flags
                     hasTint:hasTint
                    tintRgba:tintRgba
                  refraction:refraction
                    specular:specular
                mergeSpacing:mergeSpacing
                 baseOpacity:baseOpacity
                     visible:visible
               topLeftRadius:cornerRadius
              topRightRadius:cornerRadius
           bottomRightRadius:cornerRadius
            bottomLeftRadius:cornerRadius
           continuousCorners:continuousCorners];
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
               topLeftRadius:(CGFloat)topLeftRadius
              topRightRadius:(CGFloat)topRightRadius
           bottomRightRadius:(CGFloat)bottomRightRadius
            bottomLeftRadius:(CGFloat)bottomLeftRadius
           continuousCorners:(BOOL)continuousCorners {
#if NV_APPLE_HAS_LIQUID_GLASS_SDK
  const BOOL interactive = (flags & kNvGlassFlagInteractive) != 0u;
#endif
  const CGFloat spacing = nv_glass_sanitize_spacing(mergeSpacing);
  const float op = nv_glass_clamp01(baseOpacity, 1.0f);
  const float spec = nv_glass_clamp01(specular, variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR ? 0.90f : 0.85f);
  const BOOL effHasTint = (hasTint && ((tintRgba >> 24u) & 0xFFu) > 0u) ? YES : NO;
  const uint32_t effTintRgba = effHasTint ? tintRgba : 0u;

  _nvGlassVariantRaw = variantRaw;
  _nvGlassFlags = flags;
  _nvGlassHasTint = hasTint;
  _nvGlassTintRgba = tintRgba;
  _nvGlassRefraction = refraction;
  _nvGlassSpecular = spec;
  _nvGlassMergeSpacing = spacing;
  _requestedTL = nv_glass_sanitize_radius(topLeftRadius);
  _requestedTR = nv_glass_sanitize_radius(topRightRadius);
  _requestedBR = nv_glass_sanitize_radius(bottomRightRadius);
  _requestedBL = nv_glass_sanitize_radius(bottomLeftRadius);
  _continuousCorners = continuousCorners;

#if TARGET_OS_OSX
  const BOOL nextHidden = !visible;
  if (self.hidden != nextHidden) self.hidden = nextHidden;
  const CGFloat nextAlpha = visible ? (CGFloat)op : 0.0;
  if (fabs(self.alphaValue - nextAlpha) > 1e-5) self.alphaValue = nextAlpha;
#if NV_APPLE_HAS_LIQUID_GLASS_SDK
  if (@available(macOS 26.0, *)) {
    const BOOL isContainer = [_hostView isKindOfClass:[NSGlassEffectContainerView class]];
    const BOOL effectChanged = !_appliedEffectInitialized
        || _appliedEffectVariantRaw != variantRaw
        || (isContainer
            ? (fabs(_appliedEffectSpacing - spacing) > 1e-3)
            : (_appliedEffectInteractive != interactive
               || _appliedEffectHasTint != effHasTint
               || _appliedEffectTintRgba != effTintRgba));
    if (effectChanged) {
      if (isContainer) {
        NSGlassEffectContainerView *cv = (NSGlassEffectContainerView *)_hostView;
        cv.spacing = spacing;
      } else if ([_hostView isKindOfClass:[NSGlassEffectView class]]) {
        NSGlassEffectView *gv = (NSGlassEffectView *)_hostView;
        gv.style = (variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR)
            ? NSGlassEffectViewStyleClear
            : NSGlassEffectViewStyleRegular;
        if (effHasTint) {
          gv.tintColor = nv_glass_color(effTintRgba);
        } else if (variantRaw == NV_APPLE_GLASS_VARIANT_TINTED) {
          gv.tintColor = [NSColor colorWithSRGBRed:0.945 green:0.961 blue:0.976 alpha:0.25];
        } else {
          gv.tintColor = nil;
        }
#if defined(__MAC_OS_X_VERSION_MAX_ALLOWED) && __MAC_OS_X_VERSION_MAX_ALLOWED >= 270000
        if (@available(macOS 27.0, *)) {
          gv.effectIsInteractive = interactive;
        }
#endif
      }
      _appliedEffectInitialized = YES;
      _appliedEffectVariantRaw = variantRaw;
      _appliedEffectInteractive = interactive;
      _appliedEffectHasTint = effHasTint;
      _appliedEffectTintRgba = effTintRgba;
      _appliedEffectSpacing = spacing;
    }
  } else
#endif
  if (_fallbackTintAndRim != nil) {
    NSColor *bg = nil;
    if (effHasTint) {
      bg = nv_glass_color(effTintRgba);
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
  const BOOL nextHidden = !visible;
  if (self.hidden != nextHidden) self.hidden = nextHidden;
  const CGFloat nextAlpha = visible ? (CGFloat)op : 0.0;
  if (fabs(self.alpha - nextAlpha) > 1e-5) self.alpha = nextAlpha;
#if NV_APPLE_HAS_LIQUID_GLASS_SDK
  if (@available(iOS 26.0, *)) {
    _nvUsingNativeLiquidGlass = YES;
    const BOOL isContainer = (variantRaw == NV_APPLE_GLASS_VARIANT_CONTAINER);
    const BOOL effectChanged = !_appliedEffectInitialized
        || _appliedEffectVariantRaw != variantRaw
        || (isContainer
            ? (fabs(_appliedEffectSpacing - spacing) > 1e-3)
            : (_appliedEffectInteractive != interactive
               || _appliedEffectHasTint != effHasTint
               || _appliedEffectTintRgba != effTintRgba));
    if (effectChanged) {
      if (_isContainer != isContainer) _appliedCornersInitialized = NO;
      _isContainer = isContainer;
      if (isContainer) {
        UIGlassContainerEffect *ce = [[UIGlassContainerEffect alloc] init];
        ce.spacing = spacing;
        self.effect = ce;
      } else {
        UIGlassEffectStyle style = (variantRaw == NV_APPLE_GLASS_VARIANT_CLEAR)
            ? UIGlassEffectStyleClear
            : UIGlassEffectStyleRegular;
        UIGlassEffect *ge = [UIGlassEffect effectWithStyle:style];
        ge.interactive = interactive;
        if (effHasTint) {
          ge.tintColor = nv_glass_color(effTintRgba);
        } else if (variantRaw == NV_APPLE_GLASS_VARIANT_TINTED) {
          ge.tintColor = [UIColor colorWithRed:0.945 green:0.961 blue:0.976 alpha:0.25];
        } else {
          ge.tintColor = nil;
        }
        self.effect = ge;
      }
      _appliedEffectInitialized = YES;
      _appliedEffectVariantRaw = variantRaw;
      _appliedEffectInteractive = interactive;
      _appliedEffectHasTint = effHasTint;
      _appliedEffectTintRgba = effTintRgba;
      _appliedEffectSpacing = spacing;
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
      UIColor *bg = effHasTint
          ? nv_glass_color(effTintRgba)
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
