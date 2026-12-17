// `NvAppleImageView`: draws its image framed by `nv::media_fit::compute_placement` — the whole
// image at `image_*`, clipped to `dst_*` — via CoreGraphics on macOS and two `CALayer`s on UIKit.
#import "View.h"

#include <algorithm>
#include <cmath>
#include <optional>

namespace {

/// Placement of `image` in `bounds` (natural size in points, falling back to pixels).
std::optional<nv::media_fit::ImagePlacement> place(NvPlatformImage *_Nullable image, CGImageRef _Nullable cg,
                                                   CGRect bounds, const nv::media_fit::Framing &framing) {
  if (image == nil || cg == nullptr) return std::nullopt;
  const CGSize nat = image.size;
  const float nw = nat.width > 0.0 ? static_cast<float>(nat.width) : static_cast<float>(CGImageGetWidth(cg));
  const float nh = nat.height > 0.0 ? static_cast<float>(nat.height) : static_cast<float>(CGImageGetHeight(cg));
  return nv::media_fit::compute_placement(static_cast<float>(bounds.origin.x), static_cast<float>(bounds.origin.y),
                                          static_cast<float>(bounds.size.width),
                                          static_cast<float>(bounds.size.height), nw, nh, framing);
}

/// Resolved sampling for drawing `cg` into `image_w x image_h` points at `scale`.
nv::media_fit::ResolvedSampling resolve_sampling(uint32_t sampling, CGImageRef cg,
                                                 const nv::media_fit::ImagePlacement &p, float scale) {
  const auto [is_exact, is_minifying] = nv::media_fit::compute_matrix_sampling_flags(
      scale, 0.0f, 0.0f, scale, 0.0f, 0.0f, 1.0f, p.image_w, p.image_h,
      static_cast<float>(CGImageGetWidth(cg)), static_cast<float>(CGImageGetHeight(cg)), true);
  return nv::media_fit::resolve_sampling_mode(sampling, is_exact, is_minifying);
}

CGRect rect_of(float x, float y, float w, float h) { return CGRectMake(x, y, w, h); }

}  // namespace

@implementation NvAppleImageView {
  CGSize _nvLastSize;
  CGFloat _nvLastScale;
#if !TARGET_OS_OSX
  CALayer *_nvClip;
  CALayer *_nvContent;
  CALayer *_nvTintMask;
#endif
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _nvFraming = nv::media_fit::Framing{};
    _nvSampling = NV_IMAGE_SAMPLING_AUTO;
#if TARGET_OS_OSX
    self.wantsLayer = YES;
#else
    _nvClip = [CALayer layer];
    _nvClip.masksToBounds = YES;
    _nvContent = [CALayer layer];
    _nvContent.contentsGravity = kCAGravityResize;
    _nvTintMask = [CALayer layer];
    _nvTintMask.contentsGravity = kCAGravityResize;
    // Layout drives these layers; implicit 0.25 s animations would trail every frame change.
    NSDictionary<NSString *, id<CAAction>> *still = @{
      @"bounds" : [NSNull null], @"position" : [NSNull null], @"contents" : [NSNull null],
      @"backgroundColor" : [NSNull null], @"hidden" : [NSNull null],
    };
    _nvClip.actions = still;
    _nvContent.actions = still;
    _nvTintMask.actions = still;
    [_nvClip addSublayer:_nvContent];
    [self.layer addSublayer:_nvClip];
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ] withAction:@selector(_nvNotifyGeometryChanged)];
    }
#endif
  }
  return self;
}

- (void)_nvNotifyGeometryChanged {
  const CGSize sz = self.bounds.size;
  const CGFloat scale = nv::apple::backing_scale(self);
  if (std::abs(sz.width - _nvLastSize.width) <= 0.25 && std::abs(sz.height - _nvLastSize.height) <= 0.25 &&
      std::abs(scale - _nvLastScale) <= 1e-3) return;
  _nvLastSize = sz;
  _nvLastScale = scale;
  if (self.nvOnGeometryChange != nil) self.nvOnGeometryChange(self);
}

- (void)_nvContentChanged {
#if TARGET_OS_OSX
  [self setNeedsDisplay:YES];
#else
  [self setNeedsLayout];
#endif
}

- (void)setImage:(NvPlatformImage *)image { if (_image != image) { _image = image; [self _nvContentChanged]; } }
- (void)setContentTintColor:(NvPlatformColor *)c {
  if (_contentTintColor == c || (_contentTintColor != nil && [_contentTintColor isEqual:c])) return;
  _contentTintColor = c;
  [self _nvContentChanged];
}
- (void)setNvFraming:(nv::media_fit::Framing)v { if (_nvFraming != v) { _nvFraming = v; [self _nvContentChanged]; } }
- (void)setNvSampling:(uint32_t)v { if (_nvSampling != v) { _nvSampling = v; [self _nvContentChanged]; } }
- (void)setNvBorderRadius:(float)v { if (_nvBorderRadius != v) { _nvBorderRadius = v; [self _nvContentChanged]; } }

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (BOOL)wantsUpdateLayer { return NO; }
- (void)setFrameSize:(NSSize)s { [super setFrameSize:s]; [self _nvNotifyGeometryChanged]; [self setNeedsDisplay:YES]; }
- (void)layout { [super layout]; [self _nvNotifyGeometryChanged]; }
- (void)viewDidChangeBackingProperties { [super viewDidChangeBackingProperties]; [self _nvNotifyGeometryChanged]; [self setNeedsDisplay:YES]; }
- (void)viewDidMoveToWindow { [super viewDidMoveToWindow]; if (self.window != nil) [self _nvNotifyGeometryChanged]; }
- (NSView *)hitTest:(NSPoint)point { return nv::apple::takes_node_presses(self) ? [super hitTest:point] : nil; }

- (void)drawRect:(NSRect)dirtyRect {
  (void)dirtyRect;
  const CGRect bounds = self.bounds;
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
  CGImageRef cg = (_image != nil && ctx != nullptr) ? [_image CGImageForProposedRect:nullptr context:nil hints:nil] : nullptr;
  const auto p = place(_image, cg, bounds, _nvFraming);
  if (!p) return;
  const CGRect image_rect = rect_of(p->image_x, p->image_y, p->image_w, p->image_h);

  CGContextSaveGState(ctx);
  const CGFloat radius = std::clamp(static_cast<CGFloat>(_nvBorderRadius), CGFloat{0.0},
                                    std::min(bounds.size.width, bounds.size.height) * 0.5);
  if (radius > 0.0) {
    CGPathRef clipPath = CGPathCreateWithRoundedRect(bounds, radius, radius, nullptr);
    CGContextAddPath(ctx, clipPath);
    CGContextClip(ctx);
    CGPathRelease(clipPath);
  }
  CGContextClipToRect(ctx, rect_of(p->dst_x, p->dst_y, p->dst_w, p->dst_h));

  CGInterpolationQuality iq = kCGInterpolationDefault;
  switch (resolve_sampling(_nvSampling, cg, *p, static_cast<float>(nv::apple::backing_scale(self)))) {
    case nv::media_fit::ResolvedSampling::Nearest: iq = kCGInterpolationNone; break;
    case nv::media_fit::ResolvedSampling::Linear: iq = kCGInterpolationLow; break;
    case nv::media_fit::ResolvedSampling::Trilinear: iq = kCGInterpolationMedium; break;
    case nv::media_fit::ResolvedSampling::Cubic: iq = kCGInterpolationHigh; break;
  }
  CGContextSetInterpolationQuality(ctx, iq);

  // `isFlipped == YES` uses top-down Y; flip locally around the image rect so `CGImage` draws upright.
  CGContextTranslateCTM(ctx, image_rect.origin.x, image_rect.origin.y + image_rect.size.height);
  CGContextScaleCTM(ctx, 1.0, -1.0);
  const CGRect localRect = CGRectMake(0.0, 0.0, image_rect.size.width, image_rect.size.height);
  if (_contentTintColor != nil) {
    const CGImageAlphaInfo ai = CGImageGetAlphaInfo(cg);
    if (ai != kCGImageAlphaNone && ai != kCGImageAlphaNoneSkipLast && ai != kCGImageAlphaNoneSkipFirst) {
      CGContextClipToMask(ctx, localRect, cg);
    }
    CGContextSetFillColorWithColor(ctx, _contentTintColor.CGColor);
    CGContextFillRect(ctx, localRect);
  } else {
    CGContextDrawImage(ctx, localRect, cg);
  }
  CGContextRestoreGState(ctx);
}
#else
- (void)didMoveToWindow { [super didMoveToWindow]; if (self.window != nil) [self _nvNotifyGeometryChanged]; }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
- (void)traitCollectionDidChange:(nullable UITraitCollection *)prev {
  [super traitCollectionDidChange:prev];
  if (@available(iOS 17.0, *)) return;
  if (prev != nil && prev.displayScale != self.traitCollection.displayScale) [self _nvNotifyGeometryChanged];
}
#pragma clang diagnostic pop

- (void)layoutSubviews {
  [super layoutSubviews];
  [self _nvNotifyGeometryChanged];
  [self _nvLayoutContent];
}

/// Positions the clip layer at `dst_*` and the content layer at `image_*` (relative to the clip),
/// with the image as contents — or the tint color masked by the image.
- (void)_nvLayoutContent {
  CGImageRef cg = _image != nil ? _image.CGImage : nullptr;
  const auto p = place(_image, cg, self.bounds, _nvFraming);
  _nvClip.hidden = !p.has_value();
  const CGFloat radius = std::clamp(static_cast<CGFloat>(_nvBorderRadius), CGFloat{0.0},
                                    std::min(self.bounds.size.width, self.bounds.size.height) * 0.5);
  self.clipsToBounds = radius > 0.0;
  if (!p) {
    _nvContent.contents = nil;
    _nvTintMask.contents = nil;
    return;
  }
  const CGRect dst = rect_of(p->dst_x, p->dst_y, p->dst_w, p->dst_h);
  _nvClip.frame = dst;
  const CGRect content = CGRectMake(p->image_x - dst.origin.x, p->image_y - dst.origin.y, p->image_w, p->image_h);
  _nvContent.frame = content;
  id contents = (__bridge id)cg;
  if (_contentTintColor != nil) {
    _nvContent.contents = nil;
    _nvContent.backgroundColor = _contentTintColor.CGColor;
    _nvTintMask.frame = CGRectMake(0.0, 0.0, content.size.width, content.size.height);
    _nvTintMask.contents = contents;
    _nvContent.mask = _nvTintMask;
  } else {
    _nvContent.mask = nil;
    _nvContent.backgroundColor = nil;
    _nvContent.contents = contents;
  }
  NSString *mag = kCAFilterLinear;
  NSString *min = kCAFilterTrilinear;
  switch (resolve_sampling(_nvSampling, cg, *p, static_cast<float>(nv::apple::backing_scale(self)))) {
    case nv::media_fit::ResolvedSampling::Nearest: mag = kCAFilterNearest; min = kCAFilterNearest; break;
    case nv::media_fit::ResolvedSampling::Linear: min = kCAFilterLinear; break;
    case nv::media_fit::ResolvedSampling::Trilinear:
    case nv::media_fit::ResolvedSampling::Cubic: break;
  }
  CALayer *sampled = _contentTintColor != nil ? _nvTintMask : _nvContent;
  sampled.magnificationFilter = mag;
  sampled.minificationFilter = min;
}
#endif

- (void)_nvHandleImagePress:(NvAppleNodePressRecognizer *)recognizer {
  if (self.nvHost == nil || self.nvNodeId == 0u) return;
  CGPoint pt = [recognizer locationInView:self];
#if TARGET_OS_OSX
  if (!self.isFlipped) pt.y = self.bounds.size.height - pt.y;
#endif
  [self.nvHost dispatchPressOnNodeId:self.nvNodeId x:static_cast<float>(pt.x) y:static_cast<float>(pt.y)];
}

@end
