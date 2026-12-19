#import "nv/particles/apple/core.h"

#include <math.h>

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_WATCH

static const uint32_t kNvParticlesFlagReducedMotion = 1u << 0;
static const uint32_t kNvParticlesFlagPaused = 1u << 1;
static const uint32_t kNvParticlesFlagClipToBounds = 1u << 2;
static const uint32_t kNvParticlesMaxPool = 512u;
static const uint32_t kNvParticlesMaxPalette = 6u;
static const uint32_t kNvParticlesReducedMaxCount = 24u;
static const float kNvBurstPulseSeconds = 0.06f;

static float nv_clampf(float v, float lo, float hi, float fallback) {
  if (!isfinite(v)) return fallback;
  if (v < lo) return lo;
  if (v > hi) return hi;
  return v;
}

static BOOL nv_os_prefers_reduced_motion(void) {
#if TARGET_OS_OSX
  return [NSWorkspace sharedWorkspace].accessibilityDisplayShouldReduceMotion;
#else
  return UIAccessibilityIsReduceMotionEnabled();
#endif
}

static CGColorRef nv_cgcolor_from_rgba(uint32_t packed) CF_RETURNS_RETAINED {
  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  if (!cs) cs = CGColorSpaceCreateDeviceRGB();
  const CGFloat comps[4] = {
      (CGFloat)(packed & 0xFFu) / 255.0,
      (CGFloat)((packed >> 8u) & 0xFFu) / 255.0,
      (CGFloat)((packed >> 16u) & 0xFFu) / 255.0,
      (CGFloat)((packed >> 24u) & 0xFFu) / 255.0,
  };
  CGColorRef color = CGColorCreate(cs, comps);
  CGColorSpaceRelease(cs);
  return color;
}

/// Draws and caches one white alpha-masked 32x32 sprite per `ParticleShape` (0..4) once per
/// process so `CAEmitterCell.contents` never allocates per burst or per frame.
static CGImageRef _Nullable nv_cached_shape_image(uint32_t shape) {
  static CGImageRef sImages[5] = {NULL, NULL, NULL, NULL, NULL};
  static dispatch_once_t sOnce;
  dispatch_once(&sOnce, ^{
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) cs = CGColorSpaceCreateDeviceRGB();
    const size_t dim = 32;
    for (uint32_t idx = 0; idx < 5; ++idx) {
      CGContextRef ctx = CGBitmapContextCreate(
          NULL, dim, dim, 8, dim * 4, cs,
          (CGBitmapInfo)kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
      if (!ctx) continue;
      CGContextClearRect(ctx, CGRectMake(0, 0, dim, dim));
      CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
      CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 1.0);
      const CGFloat cx = 16.0;
      const CGFloat cy = 16.0;
      if (idx == 0) {
        // Confetti ribbon rectangle.
        CGPathRef p = CGPathCreateWithRoundedRect(CGRectMake(6.0, 10.0, 20.0, 12.0), 2.0, 2.0, NULL);
        CGContextAddPath(ctx, p);
        CGContextFillPath(ctx);
        CGPathRelease(p);
      } else if (idx == 1) {
        // Circle / coin disc.
        CGContextFillEllipseInRect(ctx, CGRectMake(4.0, 4.0, 24.0, 24.0));
      } else if (idx == 2) {
        // Five-pointed star.
        const CGFloat outer = 13.0;
        const CGFloat inner = outer * 0.42;
        CGContextBeginPath(ctx);
        for (int i = 0; i < 10; ++i) {
          const CGFloat rad = (i % 2 == 0) ? outer : inner;
          const CGFloat th = -(CGFloat)M_PI_2 + (CGFloat)i * ((CGFloat)M_PI / 5.0);
          const CGFloat px = cx + cos(th) * rad;
          const CGFloat py = cy + sin(th) * rad;
          if (i == 0) CGContextMoveToPoint(ctx, px, py);
          else CGContextAddLineToPoint(ctx, px, py);
        }
        CGContextClosePath(ctx);
        CGContextFillPath(ctx);
      } else if (idx == 3) {
        // Four-pointed diamond sparkle.
        const CGFloat outer = 14.0;
        const CGFloat inner = outer * 0.22;
        CGContextBeginPath(ctx);
        for (int i = 0; i < 8; ++i) {
          const CGFloat rad = (i % 2 == 0) ? outer : inner;
          const CGFloat th = (CGFloat)i * (CGFloat)M_PI_4;
          const CGFloat px = cx + cos(th) * rad;
          const CGFloat py = cy + sin(th) * rad;
          if (i == 0) CGContextMoveToPoint(ctx, px, py);
          else CGContextAddLineToPoint(ctx, px, py);
        }
        CGContextClosePath(ctx);
        CGContextFillPath(ctx);
      } else {
        // Hollow ring.
        CGContextSetLineWidth(ctx, 4.5);
        CGContextStrokeEllipseInRect(ctx, CGRectMake(5.0, 5.0, 22.0, 22.0));
      }
      sImages[idx] = CGBitmapContextCreateImage(ctx);
      CGContextRelease(ctx);
    }
    CGColorSpaceRelease(cs);
  });
  return sImages[shape < 5u ? shape : 0u];
}

NS_ASSUME_NONNULL_BEGIN

@interface NvAppleParticlesView ()
@property (nonatomic, readwrite) uint32_t nvLastBurstSeq;
@property (nonatomic, readwrite) NSUInteger nvActiveCellCount;
@property (nonatomic, readwrite) BOOL nvUsingReducedMotion;
@property (nonatomic, readwrite) float nvEffectiveBirthRate;
@end

@implementation NvAppleParticlesView {
  CAEmitterLayer *_emitterLayer;
  NvAppleParticlesParams _params;
  BOOL _hasParams;
  uint64_t _burstGeneration;
}

- (instancetype)initWithFrame:(CGRect)frame {
  self = [super initWithFrame:frame];
  if (self) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    self.layer.backgroundColor = [NSColor clearColor].CGColor;
#else
    self.backgroundColor = [UIColor clearColor];
    self.opaque = NO;
    self.userInteractionEnabled = NO;
#endif
    _emitterLayer = [CAEmitterLayer layer];
    _emitterLayer.frame = self.bounds;
    _emitterLayer.birthRate = 0.0f;
    _emitterLayer.renderMode = kCAEmitterLayerUnordered;
#if TARGET_OS_OSX
    [self.layer addSublayer:_emitterLayer];
#else
    [self.layer addSublayer:_emitterLayer];
#endif
  }
  return self;
}

- (CAEmitterLayer *)nvEmitterLayer {
  return _emitterLayer;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}

- (nullable NSView *)hitTest:(NSPoint)point {
  (void)point;
  return nil;
}

- (void)layout {
  [super layout];
  [self updateEmitterGeometry];
}
#else
- (BOOL)pointInside:(CGPoint)point withEvent:(nullable UIEvent *)event {
  (void)point;
  (void)event;
  return NO;
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [self updateEmitterGeometry];
}
#endif

- (void)updateEmitterGeometry {
  const CGRect b = self.bounds;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  _emitterLayer.frame = b;
  if (_hasParams) {
    const BOOL reduced = _nvUsingReducedMotion;
    const CGFloat ox = (CGFloat)nv_clampf(_params.origin_x, 0.0f, 1.0f, 0.5f);
    const CGFloat oy = (CGFloat)nv_clampf(_params.origin_y, 0.0f, 1.0f, 0.5f);
    const CGFloat w = fmax(1.0, b.size.width);
    const CGFloat h = fmax(1.0, b.size.height);
    if (reduced) {
      _emitterLayer.emitterShape = kCAEmitterLayerRectangle;
      _emitterLayer.emitterMode = kCAEmitterLayerSurface;
      _emitterLayer.emitterPosition = CGPointMake(w * 0.5, h * 0.5);
      _emitterLayer.emitterSize = CGSizeMake(w * 0.76, h * 0.72);
    } else {
      switch (_params.emitter_shape) {
        case 1: // Line
          _emitterLayer.emitterShape = kCAEmitterLayerLine;
          _emitterLayer.emitterMode = kCAEmitterLayerOutline;
          _emitterLayer.emitterPosition = CGPointMake(ox * w, oy * h);
          _emitterLayer.emitterSize = CGSizeMake(w * 0.80, 1.0);
          break;
        case 2: // Rect
          _emitterLayer.emitterShape = kCAEmitterLayerRectangle;
          _emitterLayer.emitterMode = kCAEmitterLayerSurface;
          _emitterLayer.emitterPosition = CGPointMake(w * 0.5, h * 0.5);
          _emitterLayer.emitterSize = CGSizeMake(w, h);
          break;
        case 3: // Circle
          _emitterLayer.emitterShape = kCAEmitterLayerCircle;
          _emitterLayer.emitterMode = kCAEmitterLayerSurface;
          _emitterLayer.emitterPosition = CGPointMake(ox * w, oy * h);
          {
            const CGFloat d = fmin(w, h) * 0.70;
            _emitterLayer.emitterSize = CGSizeMake(d, d);
          }
          break;
        default: // Point
          _emitterLayer.emitterShape = kCAEmitterLayerPoint;
          _emitterLayer.emitterMode = kCAEmitterLayerPoints;
          _emitterLayer.emitterPosition = CGPointMake(ox * w, oy * h);
          _emitterLayer.emitterSize = CGSizeMake(1.0, 1.0);
          break;
      }
    }
  }
  [CATransaction commit];
}

- (void)stopEmission {
  _burstGeneration += 1u;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  _emitterLayer.birthRate = 0.0f;
  _nvEffectiveBirthRate = 0.0f;
  [CATransaction commit];
}

- (void)applyParticlesParams:(NvAppleParticlesParams)params {
  const uint32_t prevBurstSeq = _nvLastBurstSeq;
  const BOOL isNewBurst = (params.burst_seq > prevBurstSeq && params.burst_seq > 0u);
  _params = params;
  _hasParams = YES;
  _nvLastBurstSeq = params.burst_seq;

  const BOOL reduced =
      ((params.flags & kNvParticlesFlagReducedMotion) != 0u) || nv_os_prefers_reduced_motion();
  const BOOL paused = (params.flags & kNvParticlesFlagPaused) != 0u;
  const BOOL clipToBounds = (params.flags & kNvParticlesFlagClipToBounds) != 0u;
  _nvUsingReducedMotion = reduced;

#if TARGET_OS_OSX
  self.hidden = !params.visible;
  self.alphaValue = (CGFloat)nv_clampf(params.base_opacity, 0.0f, 1.0f, 1.0f);
  self.layer.masksToBounds = clipToBounds;
#else
  self.hidden = !params.visible;
  self.alpha = (CGFloat)nv_clampf(params.base_opacity, 0.0f, 1.0f, 1.0f);
  self.clipsToBounds = clipToBounds;
#endif

  [self updateEmitterGeometry];

  const uint32_t plen = (params.palette_len >= 1u && params.palette_len <= kNvParticlesMaxPalette)
                            ? params.palette_len
                            : kNvParticlesMaxPalette;
  const uint32_t effShape = reduced ? 3u : (params.shape < 5u ? params.shape : 0u);
  CGImageRef sprite = nv_cached_shape_image(effShape);

  const float lifetimeS = nv_clampf((float)params.lifetime_ms * 0.001f, 0.1f, 15.0f, 1.6f);
  const float velocity = reduced ? 0.0f : nv_clampf(params.velocity, 0.0f, 2400.0f, 340.0f);
  const float spreadRad =
      nv_clampf(params.spread_deg, 0.0f, 360.0f, 70.0f) * (float)(M_PI / 180.0);
  const float dirRad = (isfinite(params.direction_deg) ? params.direction_deg : -90.0f) *
                       (float)(M_PI / 180.0);
  const float gravity = reduced ? 0.0f : nv_clampf(params.gravity, -2000.0f, 4000.0f, 420.0f);
  const float spinRad =
      nv_clampf(params.spin_speed, 0.0f, 2160.0f, 240.0f) * (float)(M_PI / 180.0);
  const float scaleMul = nv_clampf(params.scale, 0.2f, 6.0f, 1.0f);
  // 32px sprite -> base ~12pt at scale = 1.0
  const CGFloat cellScale = (CGFloat)(0.38f * scaleMul);

  uint32_t rawCount = params.count > 0u ? params.count : 64u;
  if (rawCount > kNvParticlesMaxPool) rawCount = kNvParticlesMaxPool;
  if (reduced && rawCount > kNvParticlesReducedMaxCount) rawCount = kNvParticlesReducedMaxCount;

  const BOOL isStream = (params.mode == 1u);
  const float streamRate =
      reduced ? fminf(nv_clampf(params.birth_rate, 0.0f, 512.0f, 24.0f), 8.0f)
              : nv_clampf(params.birth_rate, 0.0f, 512.0f, 24.0f);

  const float totalRate = isStream ? streamRate : ((float)rawCount / kNvBurstPulseSeconds);
  const float perCellRate = totalRate / (float)plen;

  NSMutableArray<CAEmitterCell *> *cells = [NSMutableArray arrayWithCapacity:plen];
  for (uint32_t i = 0; i < plen; ++i) {
    CAEmitterCell *cell = [CAEmitterCell emitterCell];
    cell.name = [NSString stringWithFormat:@"nv_p_%u", i];
    cell.contents = (__bridge id)sprite;
    CGColorRef cgColor = nv_cgcolor_from_rgba(params.palette[i]);
    cell.color = cgColor;
    CGColorRelease(cgColor);
    cell.birthRate = perCellRate;
    cell.lifetime = lifetimeS;
    cell.lifetimeRange = lifetimeS * 0.28f;
    cell.velocity = velocity;
    cell.velocityRange = velocity * 0.35f;
    cell.emissionLongitude = (CGFloat)dirRad;
    cell.emissionRange = (CGFloat)spreadRad;
    cell.yAcceleration = (CGFloat)gravity;
    cell.spin = reduced ? 0.35 : (CGFloat)(spinRad * 0.65f);
    cell.spinRange = reduced ? 0.25 : (CGFloat)(spinRad * 1.1f);
    cell.scale = cellScale;
    cell.scaleRange = cellScale * 0.30;
    cell.scaleSpeed = reduced ? -0.05 : -0.10;
    cell.alphaSpeed = -1.0f / fmaxf(0.15f, lifetimeS);
    [cells addObject:cell];
  }

  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  _emitterLayer.emitterCells = cells;
  _nvActiveCellCount = cells.count;

  if (paused || !params.visible) {
    _burstGeneration += 1u;
    _emitterLayer.birthRate = 0.0f;
    _nvEffectiveBirthRate = 0.0f;
  } else if (isStream) {
    _burstGeneration += 1u;
    _emitterLayer.beginTime = CACurrentMediaTime();
    _emitterLayer.birthRate = (streamRate > 0.0f) ? 1.0f : 0.0f;
    _nvEffectiveBirthRate = (streamRate > 0.0f) ? streamRate : 0.0f;
  } else if (isNewBurst) {
    _burstGeneration += 1u;
    const uint64_t gen = _burstGeneration;
    _emitterLayer.beginTime = CACurrentMediaTime();
    _emitterLayer.birthRate = 1.0f;
    _nvEffectiveBirthRate = totalRate;
    __weak NvAppleParticlesView *weakSelf = self;
    dispatch_after(
        dispatch_time(DISPATCH_TIME_NOW, (int64_t)(kNvBurstPulseSeconds * (float)NSEC_PER_SEC)),
        dispatch_get_main_queue(), ^{
          NvAppleParticlesView *strongSelf = weakSelf;
          if (!strongSelf) return;
          if (strongSelf->_burstGeneration != gen) return;
          [CATransaction begin];
          [CATransaction setDisableActions:YES];
          strongSelf->_emitterLayer.birthRate = 0.0f;
          strongSelf->_nvEffectiveBirthRate = 0.0f;
          [CATransaction commit];
        });
  } else {
    // Same burst_seq in burst mode: do not re-trigger.
    if (_nvEffectiveBirthRate == 0.0f) {
      _emitterLayer.birthRate = 0.0f;
    }
  }
  [CATransaction commit];
}

@end

NS_ASSUME_NONNULL_END
#endif
