// Core Animation layer path, clip-path (`CAShapeLayer`, EvenOdd/NonZero `nv.res.box_shape`), scroll
// fading-edge (`CAGradientLayer`) mask composition, and hit-test containment, split out of `Support.mm`.
#import <nv/apple/component_view_base.h>
#import "LayerStyle.h"
#import <nv/apple/support.h>

#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>

#include <nv/host/box_shape.hpp>
#include <nv/generated/nv_mask_image.generated.hpp>
#include <nv/host/ascii.hpp>
#include <nv/host/sticky.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <mutex>
#include <string>
#include <utility>
#include <vector>

@interface NvLayerMaskState : NSObject {
 @public
  std::vector<uint8_t> clipPathBytes;
  CGSize clipBox;
  std::vector<uint8_t> borderShapeBytes;
  bool borderShapeClips;
  std::array<float, 4> borderShapeSideInsets;
  CGSize borderShapeBox;
  CGPoint fadeOffset;
  CGSize fadeViewport;
  bool hasFade;
  CAShapeLayer *clipLayer;
  CAShapeLayer *borderShapeMaskLayer;
  CAShapeLayer *borderPaddingLayer;
  CAGradientLayer *fadePrimary;
  CAGradientLayer *fadeSecondary;
  std::vector<uint8_t> maskImageBytes;
  CGSize maskImageBox;
  CALayer *maskImageLayer;
}
@end

@implementation NvLayerMaskState
@end

namespace nv::apple {

namespace {

char kNvLayerMaskStateKey;
NSString *const kNvClipPathMaskName = @"nv.clip_path";
NSString *const kNvBorderShapeMaskName = @"nv.box_shape.mask";
NSString *const kNvFadingEdgeMaskName = @"nv.fading_edge";
NSString *const kNvMaskImageMaskName = @"nv.mask_image";

NSDictionary<NSString *, id<CAAction>> *nv_mask_no_actions() {
  static NSDictionary<NSString *, id<CAAction>> *actions = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    id<CAAction> none = static_cast<id<CAAction>>(NSNull.null);
    actions = @{
      @"path": none, @"fillRule": none, @"position": none, @"bounds": none, @"frame": none,
      @"hidden": none, @"opacity": none, @"mask": none, @"colors": none, @"locations": none,
      @"startPoint": none, @"endPoint": none,
    };
  });
  return actions;
}

NvLayerMaskState *nv_mask_state(CALayer *layer, bool create) {
  NvLayerMaskState *state = static_cast<NvLayerMaskState *>(objc_getAssociatedObject(layer, &kNvLayerMaskStateKey));
  if (state == nil && create) {
    state = [[NvLayerMaskState alloc] init];
    objc_setAssociatedObject(layer, &kNvLayerMaskStateKey, state, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  return state;
}

CGColorRef nv_mask_stop_cgcolor(uint32_t rgba, bool luminance) {
  const double a = static_cast<double>((rgba >> 24u) & 0xFFu) / 255.0;
  double outA = a;
  if (luminance) {
    const double r = static_cast<double>(rgba & 0xFFu) / 255.0;
    const double g = static_cast<double>((rgba >> 8u) & 0xFFu) / 255.0;
    const double b = static_cast<double>((rgba >> 16u) & 0xFFu) / 255.0;
    outA = std::clamp((0.2126 * r + 0.7152 * g + 0.0722 * b) * a, 0.0, 1.0);
  }
  const uint32_t packed = static_cast<uint32_t>(std::lround(outA * 255.0)) << 24u;
  return color_from_rgba(packed).CGColor;
}

struct MaskCGImageCacheEntry {
  std::string uri;
  bool luminance = false;
  CGImageRef image = nullptr;  // retained (nullptr caches negative lookups)

  MaskCGImageCacheEntry() = default;
  MaskCGImageCacheEntry(std::string u, bool lum, CGImageRef img) noexcept
      : uri(std::move(u)), luminance(lum), image(img) {}
  ~MaskCGImageCacheEntry() noexcept {
    if (image != nullptr) CGImageRelease(image);
  }
  MaskCGImageCacheEntry(const MaskCGImageCacheEntry &) = delete;
  MaskCGImageCacheEntry &operator=(const MaskCGImageCacheEntry &) = delete;
  MaskCGImageCacheEntry(MaskCGImageCacheEntry &&o) noexcept : uri(std::move(o.uri)), luminance(o.luminance), image(std::exchange(o.image, nullptr)) {}
  MaskCGImageCacheEntry &operator=(MaskCGImageCacheEntry &&o) noexcept {
    if (this != &o) { if (image != nullptr) CGImageRelease(image); uri = std::move(o.uri); luminance = o.luminance; image = std::exchange(o.image, nullptr); }
    return *this;
  }
};

constexpr size_t kMaxMaskCGImageCache = 32u;

CGImageRef nv_decode_mask_cgimage_uncached(std::string_view uri, bool luminance) {
  CGImageSourceRef src = nullptr;
  if (uri.size() > 5u && nv::host::ascii_starts_with_ci(uri, "data:")) {
    const size_t comma = uri.find(',');
    if (comma != std::string_view::npos && nv::host::ascii_contains_ci(uri.substr(0u, comma), ";base64")) {
      NSString *b64 = [[NSString alloc] initWithBytes:uri.data() + comma + 1u
                                               length:uri.size() - comma - 1u
                                             encoding:NSUTF8StringEncoding];
      NSData *data = b64 != nil
          ? [[NSData alloc] initWithBase64EncodedString:b64 options:NSDataBase64DecodingIgnoreUnknownCharacters]
          : nil;
      if (data != nil && data.length > 0u) {
        src = CGImageSourceCreateWithData((__bridge CFDataRef)data, nullptr);
      }
    }
  } else if (uri.size() > 7u && nv::host::ascii_starts_with_ci(uri, "file://")) {
    NSString *s = [[NSString alloc] initWithBytes:uri.data() length:uri.size() encoding:NSUTF8StringEncoding];
    NSURL *url = s != nil ? [NSURL URLWithString:s] : nil;
    if (url != nil && url.isFileURL) {
      src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, nullptr);
    }
  }
  if (src == nullptr) return nullptr;
  CGImageRef img = CGImageSourceCreateImageAtIndex(src, 0u, nullptr);
  CFRelease(src);
  if (img == nullptr || !luminance) return img;
  const size_t w = CGImageGetWidth(img), h = CGImageGetHeight(img);
  if (w == 0u || h == 0u) { CGImageRelease(img); return nullptr; }
  std::vector<uint8_t> px(w * h * 4u, 0u);
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  const CGBitmapInfo info = static_cast<CGBitmapInfo>(kCGImageAlphaPremultipliedLast) | kCGBitmapByteOrder32Big;
  CGContextRef ctx = CGBitmapContextCreate(px.data(), w, h, 8u, w * 4u, cs, info);
  CGColorSpaceRelease(cs);
  if (ctx == nullptr) { CGImageRelease(img); return nullptr; }
  CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, static_cast<CGFloat>(w), static_cast<CGFloat>(h)), img);
  CGImageRelease(img);
  for (size_t i = 0u; i < px.size(); i += 4u) {
    const double luma = 0.2126 * px[i] + 0.7152 * px[i + 1u] + 0.0722 * px[i + 2u];
    px[i] = 0u; px[i + 1u] = 0u; px[i + 2u] = 0u;
    px[i + 3u] = static_cast<uint8_t>(std::clamp<long>(std::lround(luma), 0l, 255l));
  }
  CGImageRef out = CGBitmapContextCreateImage(ctx);
  CGContextRelease(ctx);
  return out;
}

CGImageRef nv_create_mask_cgimage(std::string_view uri, bool luminance) {
  static std::mutex mu;
  static std::vector<MaskCGImageCacheEntry> lru;
  {
    std::lock_guard<std::mutex> lock(mu);
    for (size_t i = 0u; i < lru.size(); ++i) {
      if (lru[i].luminance == luminance && lru[i].uri == uri) {
        if (i != 0u) std::rotate(lru.begin(), lru.begin() + static_cast<ptrdiff_t>(i), lru.begin() + static_cast<ptrdiff_t>(i + 1u));
        return lru[0].image != nullptr ? CGImageRetain(lru[0].image) : nullptr;
      }
    }
  }
  CGImageRef decoded = nv_decode_mask_cgimage_uncached(uri, luminance);
  std::lock_guard<std::mutex> lock(mu);
  for (size_t i = 0u; i < lru.size(); ++i) {
    if (lru[i].luminance == luminance && lru[i].uri == uri) {
      if (decoded != nullptr) CGImageRelease(decoded);
      return lru[i].image != nullptr ? CGImageRetain(lru[i].image) : nullptr;
    }
  }
  if (lru.size() >= kMaxMaskCGImageCache) {
    lru.pop_back();
  }
  lru.emplace(lru.begin(), std::string(uri), luminance, decoded != nullptr ? CGImageRetain(decoded) : nullptr);
  return decoded;
}

CALayer *nv_build_cutout_mask_layer(const nv::host::MaskImageView &m, CGSize box, CALayer *parentLayer) {
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  const bool clipToBox = (m.cutout_flags & NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX) != 0u;
  CGRect enclosing = bounds;
  std::vector<CGPathRef> holes;
  holes.reserve(m.cutout_count);
  for (uint32_t i = 0u; i < m.cutout_count; ++i) {
    const auto shape = m.cutout_shape_bytes(i);
    if (!nv::host::box_shape_active(shape)) continue;
    if (CGPathRef hp = create_box_shape_path(shape, bounds, 0.0f)) {
      const CGRect hb = CGPathGetPathBoundingBox(hp);
      if (!CGRectIsNull(hb) && !CGRectIsEmpty(hb) && !CGRectIsInfinite(hb)) {
        enclosing = CGRectUnion(enclosing, hb);
      }
      holes.push_back(hp);
    }
  }
  const CGFloat pad = clipToBox ? 2.0 : std::max<CGFloat>(512.0, std::max(box.width, box.height) * 2.0);
  enclosing = CGRectInset(enclosing, -pad, -pad);
  CGColorRef opaque = color_from_rgba(0xFF000000u).CGColor;
  CAShapeLayer *head = nil;
  CAShapeLayer *tail = nil;
  auto append_mask = [&](CAShapeLayer *s) {
    if (head == nil) {
      sync_y_down_geometry(s, parentLayer);
      head = s;
      tail = s;
    } else {
      s.geometryFlipped = NO;
      tail.mask = s;
      tail = s;
    }
  };
  if (clipToBox) {
    // Apply the border-box clip independently so a hole protruding past `bounds` never flips
    // `hole \ bounds` opaque under EvenOdd parity.
    CAShapeLayer *clip = [CAShapeLayer layer];
    clip.name = kNvMaskImageMaskName;
    clip.actions = nv_mask_no_actions();
    clip.frame = bounds;
    clip.masksToBounds = NO;
    clip.fillColor = opaque;
    CGPathRef rp = CGPathCreateWithRect(bounds, nullptr);
    clip.path = rp;
    CGPathRelease(rp);
    append_mask(clip);
  }
  // De Morgan intersection: chaining EvenOdd(enclosing, hole_i) CAShapeLayers punches out the union
  // of all 1..=64 cutout shapes on GPU without allocating an offscreen bitmap.
  for (CGPathRef hp : holes) {
    CGMutablePathRef inv = CGPathCreateMutable();
    CGPathAddRect(inv, nullptr, enclosing);
    CGPathAddPath(inv, nullptr, hp);
    CGPathRelease(hp);
    CAShapeLayer *s = [CAShapeLayer layer];
    s.name = kNvMaskImageMaskName;
    s.actions = nv_mask_no_actions();
    s.frame = bounds;
    s.masksToBounds = NO;
    s.fillRule = kCAFillRuleEvenOdd;
    s.fillColor = opaque;
    s.path = inv;
    CGPathRelease(inv);
    append_mask(s);
  }
  return head;
}

CALayer *nv_build_mask_image_layer(const nv::host::MaskImageView &m, CGSize box, CALayer *parentLayer) {
  if (m.tag == NV_MASK_IMAGE_TAG_CUTOUT) return nv_build_cutout_mask_layer(m, box, parentLayer);
  const BOOL parentFlipped = parentLayer != nil ? parentLayer.contentsAreFlipped : YES;
  const CGFloat w = std::max<CGFloat>(box.width, 1e-3), h = std::max<CGFloat>(box.height, 1e-3);
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  if (m.tag == NV_MASK_IMAGE_TAG_IMAGE) {
    CGImageRef cg = nv_create_mask_cgimage(m.uri, m.mode == NV_MASK_MODE_LUMINANCE);
    if (cg == nullptr) return nil;
    CALayer *imgLayer = [CALayer layer];
    imgLayer.name = kNvMaskImageMaskName;
    imgLayer.actions = nv_mask_no_actions();
    imgLayer.frame = bounds;
    imgLayer.contents = (__bridge id)cg;
    imgLayer.contentsGravity = kCAGravityResize;
    CGImageRelease(cg);
    return imgLayer;
  }
  NSMutableArray *colors = [NSMutableArray arrayWithCapacity:m.stop_count];
  NSMutableArray<NSNumber *> *locs = [NSMutableArray arrayWithCapacity:m.stop_count];
  for (uint32_t i = 0u; i < m.stop_count; ++i) {
    const auto st = m.stop(i);
    [colors addObject:(__bridge id)nv_mask_stop_cgcolor(st.color, m.mode == NV_MASK_MODE_LUMINANCE)];
    [locs addObject:@(st.offset)];
  }
  if (m.tag == NV_MASK_IMAGE_TAG_CONIC) {
    CALayer *container = [CALayer layer];
    container.name = kNvMaskImageMaskName;
    container.actions = nv_mask_no_actions();
    container.frame = bounds;
    container.masksToBounds = YES;
    CAGradientLayer *g = [CAGradientLayer layer];
    g.actions = nv_mask_no_actions();
    g.type = kCAGradientLayerConic;
    g.colors = colors;
    g.locations = locs;
    g.startPoint = CGPointMake(0.5, 0.5);
    const double rad = static_cast<double>(m.start_angle_rad);
    g.endPoint = CGPointMake(0.5 + 0.5 * std::sin(rad), 0.5 - 0.5 * std::cos(rad));
    const CGFloat cx = static_cast<CGFloat>(m.cx) * w, cy = static_cast<CGFloat>(m.cy) * h;
    const CGFloat rx = std::max(std::fabs(cx), std::fabs(w - cx));
    const CGFloat ry = std::max(std::fabs(cy), std::fabs(h - cy));
    const CGFloat side = std::max<CGFloat>(2.0, 2.0 * std::hypot(rx, ry));
    g.geometryFlipped = !parentFlipped;
    const CGFloat cyParent = parentFlipped ? cy : (h - cy);
    g.frame = CGRectMake(cx - side * 0.5, cyParent - side * 0.5, side, side);
    [container addSublayer:g];
    return container;
  }
  CAGradientLayer *g = [CAGradientLayer layer];
  g.name = kNvMaskImageMaskName;
  g.actions = nv_mask_no_actions();
  g.frame = bounds;
  g.colors = colors;
  g.locations = locs;
  if (m.tag == NV_MASK_IMAGE_TAG_RADIAL) {
    g.type = kCAGradientLayerRadial;
    g.geometryFlipped = !parentFlipped;
    g.startPoint = CGPointMake(m.cx, m.cy);
    g.endPoint = CGPointMake(m.cx + 0.5 * m.rx, m.cy + 0.5 * m.ry);
  } else {
    g.type = kCAGradientLayerAxial;
    g.geometryFlipped = !parentFlipped;
    const double rad = static_cast<double>(m.angle_deg) * M_PI / 180.0;
    const double a = w * std::sin(rad), b = -h * std::cos(rad);
    const double k = 0.5 * (std::fabs(a) + std::fabs(b)) / (a * a + b * b);
    g.startPoint = CGPointMake(0.5 - a * k, 0.5 - b * k);
    g.endPoint = CGPointMake(0.5 + a * k, 0.5 + b * k);
  }
  return g;
}

void nv_reconcile_layer_mask(CALayer *layer, NvLayerMaskState *state) {
  if (layer == nil || state == nil) return;
  const bool hasClip = nv::host::box_shape_active(state->clipPathBytes);
  const bool hasBorderMask = state->borderShapeClips && !state->borderShapeBytes.empty();
  const bool hasFade = state->hasFade && state->fadePrimary != nil;
  const auto decodedMask = state->maskImageBytes.empty()
      ? std::nullopt
      : nv::host::decode_mask_image(state->maskImageBytes);
  const bool hasMaskImage = decodedMask.has_value() && state->maskImageBox.width > 0.0 && state->maskImageBox.height > 0.0;
  // Detach cached mask links before rebuilding so reused layers can never form a cycle.
  if (state->fadePrimary != nil) state->fadePrimary.mask = nil;
  if (state->fadeSecondary != nil) state->fadeSecondary.mask = nil;
  if (state->clipLayer != nil) state->clipLayer.mask = nil;
  if (state->borderShapeMaskLayer != nil) state->borderShapeMaskLayer.mask = nil;
  if (state->borderPaddingLayer != nil) state->borderPaddingLayer.mask = nil;
  if (state->maskImageLayer != nil) state->maskImageLayer.mask = nil;
  if (!hasClip && !hasBorderMask && !hasFade && !hasMaskImage) {
    state->maskImageLayer = nil;
    if ([layer.mask.name isEqualToString:kNvClipPathMaskName] ||
        [layer.mask.name isEqualToString:kNvBorderShapeMaskName] ||
        [layer.mask.name isEqualToString:kNvFadingEdgeMaskName] ||
        [layer.mask.name isEqualToString:kNvMaskImageMaskName]) layer.mask = nil;
    return;
  }
  CALayer *chain = nil;
  auto push_mask = [&](CALayer *m) {
    if (m == nil || m == chain) return;
    CALayer *tail = m;
    for (int depth = 0; tail.mask != nil && depth < 16; ++depth) {
      if (tail.mask == chain || tail.mask == m) { tail.mask = nil; break; }
      tail = tail.mask;
    }
    if (tail != chain) tail.mask = chain;
    chain = m;
  };
  if (hasFade) {
    const BOOL isInner = hasClip || hasBorderMask || hasMaskImage;
    state->fadePrimary.frame =
        isInner ? CGRectMake(0.0, 0.0, state->fadeViewport.width, state->fadeViewport.height)
                : CGRectMake(state->fadeOffset.x, state->fadeOffset.y, state->fadeViewport.width, state->fadeViewport.height);
    state->fadePrimary.mask = state->fadeSecondary;
    chain = state->fadePrimary;
  }
  if (hasMaskImage) {
    CALayer *ml = nv_build_mask_image_layer(*decodedMask, state->maskImageBox, layer);
    state->maskImageLayer = ml;
    if (ml != nil) {
      const BOOL isInner = hasClip || hasBorderMask;
      ml.frame = isInner ? CGRectMake(0.0, 0.0, state->maskImageBox.width, state->maskImageBox.height)
                         : CGRectMake(state->fadeOffset.x, state->fadeOffset.y, state->maskImageBox.width, state->maskImageBox.height);
      push_mask(ml);
    }
  } else {
    state->maskImageLayer = nil;
  }
  if (hasClip) {
    if (state->clipLayer == nil) {
      state->clipLayer = [CAShapeLayer layer];
      state->clipLayer.name = kNvClipPathMaskName;
      state->clipLayer.actions = nv_mask_no_actions();
    }
    state->clipLayer.fillRule =
        nv::host::box_shape_is_nonzero(state->clipPathBytes) ? kCAFillRuleNonZero : kCAFillRuleEvenOdd;
    state->clipLayer.frame =
        hasBorderMask ? CGRectMake(0.0, 0.0, state->clipBox.width, state->clipBox.height)
                      : CGRectMake(state->fadeOffset.x, state->fadeOffset.y, state->clipBox.width, state->clipBox.height);
    CGPathRef p = create_box_shape_path(state->clipPathBytes,
                                        CGRectMake(0.0, 0.0, state->clipBox.width, state->clipBox.height), 0.0f);
    state->clipLayer.path = p;
    if (p != nullptr) CGPathRelease(p);
    push_mask(state->clipLayer);
  }
  if (hasBorderMask) {
    const auto &ins = state->borderShapeSideInsets;
    const float minIns = std::min({ins[0], ins[1], ins[2], ins[3]}), maxIns = std::max({ins[0], ins[1], ins[2], ins[3]});
    const CGRect boxRect = CGRectMake(0.0, 0.0, state->borderShapeBox.width, state->borderShapeBox.height);
    if (maxIns > minIns) {
      if (state->borderPaddingLayer == nil) {
        state->borderPaddingLayer = [CAShapeLayer layer];
        state->borderPaddingLayer.name = kNvBorderShapeMaskName;
        state->borderPaddingLayer.actions = nv_mask_no_actions();
      }
      state->borderPaddingLayer.frame = boxRect;
      const CGRect padRect = CGRectMake(ins[3], ins[0], std::max<CGFloat>(0.0, boxRect.size.width - ins[3] - ins[1]),
                                        std::max<CGFloat>(0.0, boxRect.size.height - ins[0] - ins[2]));
      CGPathRef pr = CGPathCreateWithRect(padRect, nullptr);
      state->borderPaddingLayer.path = pr; CGPathRelease(pr);
      push_mask(state->borderPaddingLayer);
    }
    if (state->borderShapeMaskLayer == nil) {
      state->borderShapeMaskLayer = [CAShapeLayer layer];
      state->borderShapeMaskLayer.name = kNvBorderShapeMaskName;
      state->borderShapeMaskLayer.actions = nv_mask_no_actions();
    }
    state->borderShapeMaskLayer.fillRule = nv::host::box_shape_is_nonzero(state->borderShapeBytes) ? kCAFillRuleNonZero : kCAFillRuleEvenOdd;
    state->borderShapeMaskLayer.frame = CGRectMake(state->fadeOffset.x, state->fadeOffset.y, boxRect.size.width, boxRect.size.height);
    CGPathRef p = create_box_shape_path(state->borderShapeBytes, boxRect, minIns);
    state->borderShapeMaskLayer.path = p;
    if (p != nullptr) CGPathRelease(p);
    push_mask(state->borderShapeMaskLayer);
  }
  if (layer.mask != chain) layer.mask = chain;
}

}  // namespace

CGPathRef create_rrect_path(CGRect r, CGFloat radius, uint8_t curve) {
  if (!(r.size.width > 0.0) || !(r.size.height > 0.0) || !(radius > 0.0) || !std::isfinite(radius)) {
    return CGPathCreateWithRect(r, nullptr);
  }
  const CGFloat maxR = std::fmin(r.size.width, r.size.height) * 0.5;
  const CGFloat cr = std::clamp(radius, 0.0, maxR);
  if (std::fabs(r.size.width - r.size.height) <= 1e-3 && cr >= maxR - 1e-3) {
    return CGPathCreateWithEllipseInRect(r, nullptr);
  }
  if (curve != NV_CORNER_CURVE_CONTINUOUS) {
    const CGFloat safeR = std::fmin(cr, std::nextafter(maxR, 0.0));
    return CGPathCreateWithRoundedRect(r, safeR, safeR, nullptr);
  }
  CGMutablePathRef path = CGPathCreateMutable();
  nv::host::emit_continuous_rrect(
      static_cast<float>(r.origin.x), static_cast<float>(r.origin.y),
      static_cast<float>(r.size.width), static_cast<float>(r.size.height), static_cast<float>(cr),
      [&](float x, float y) { CGPathMoveToPoint(path, nullptr, x, y); },
      [&](float x, float y) { CGPathAddLineToPoint(path, nullptr, x, y); },
      [&](float c1x, float c1y, float c2x, float c2y, float x, float y) {
        CGPathAddCurveToPoint(path, nullptr, c1x, c1y, c2x, c2y, x, y);
      },
      [&]() { CGPathCloseSubpath(path); });
  return path;
}

void clear_layer_masks(CALayer *layer) {
  if (layer == nil) return;
  if (objc_getAssociatedObject(layer, &kNvLayerMaskStateKey) != nil) {
    objc_setAssociatedObject(layer, &kNvLayerMaskStateKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  if (layer.mask != nil) layer.mask = nil;
}

static bool nv_has_cutout_mask(const NvLayerMaskState *_Nullable state) noexcept {
  if (state == nil || state->maskImageBytes.empty()) return false;
  const auto m = nv::host::decode_mask_image(state->maskImageBytes);
  return m.has_value() && m->tag == NV_MASK_IMAGE_TAG_CUTOUT;
}

void apply_clip_path_mask(CALayer *layer, std::span<const uint8_t> clip, CGSize box) {
  if (layer == nil) return;
  const bool active = nv::host::box_shape_active(clip);
  NvLayerMaskState *state = nv_mask_state(layer, active);
  if ([layer.delegate isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)layer.delegate).nvHasClipPath = (active || nv_has_cutout_mask(state)) ? YES : NO;
  }
  if (state == nil) return;
  if (!std::ranges::equal(state->clipPathBytes, clip)) {
    state->clipPathBytes.assign(clip.begin(), clip.end());
  }
  state->clipBox = box;
  nv_reconcile_layer_mask(layer, state);
}

void apply_box_shape_mask_insets(CALayer *layer, std::span<const uint8_t> bytes, bool clips_children,
                                 std::array<float, 4> side_insets, CGSize box) {
  if (layer == nil) return;
  const bool active = !bytes.empty();
  if ([layer.delegate isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)layer.delegate).nvHasBoxShape = active ? YES : NO;
  }
  NvLayerMaskState *state = nv_mask_state(layer, active);
  if (state == nil) return;
  if (!std::ranges::equal(state->borderShapeBytes, bytes)) {
    state->borderShapeBytes.assign(bytes.begin(), bytes.end());
  }
  state->borderShapeClips = active && clips_children;
  for (size_t i = 0u; i < 4u; ++i) {
    state->borderShapeSideInsets[i] = std::isfinite(side_insets[i]) ? std::max(0.0f, side_insets[i]) : 0.0f;
  }
  state->borderShapeBox = box;
  nv_reconcile_layer_mask(layer, state);
}

void apply_box_shape_mask(CALayer *layer, std::span<const uint8_t> bytes, bool clips_children, float border_width,
                          CGSize box) {
  apply_box_shape_mask_insets(layer, bytes, clips_children, {border_width, border_width, border_width, border_width}, box);
}

void apply_mask_image_mask(CALayer *layer, std::span<const uint8_t> bytes, CGSize box) {
  if (layer == nil) return;
  const auto decoded = bytes.empty() ? std::nullopt : nv::host::decode_mask_image(bytes);
  const bool active = decoded.has_value();
  NvLayerMaskState *state = nv_mask_state(layer, active);
  if ([layer.delegate isKindOfClass:[NvAppleContainerView class]]) {
    const bool hasCutout = active && decoded->tag == NV_MASK_IMAGE_TAG_CUTOUT;
    const bool hasClip = state != nil && nv::host::box_shape_active(state->clipPathBytes);
    ((NvAppleContainerView *)layer.delegate).nvHasClipPath = (hasClip || hasCutout) ? YES : NO;
  }
  if (state == nil) return;
  if (!std::ranges::equal(state->maskImageBytes, bytes)) {
    state->maskImageBytes.assign(bytes.begin(), bytes.end());
  }
  state->maskImageBox = box;
  nv_reconcile_layer_mask(layer, state);
}

void sync_scroll_layer_masks(CALayer *layer, CGSize box, CGPoint offset) {
  NvLayerMaskState *state = layer != nil ? nv_mask_state(layer, false) : nil;
  if (state == nil) return;
  bool dirty = !CGPointEqualToPoint(state->fadeOffset, offset);
  state->fadeOffset = offset;
  if (nv::host::box_shape_active(state->clipPathBytes) && !CGSizeEqualToSize(state->clipBox, box)) {
    state->clipBox = box; dirty = true;
  }
  if (state->borderShapeClips && !state->borderShapeBytes.empty() && !CGSizeEqualToSize(state->borderShapeBox, box)) {
    state->borderShapeBox = box; dirty = true;
  }
  if (!state->maskImageBytes.empty() && !CGSizeEqualToSize(state->maskImageBox, box)) {
    state->maskImageBox = box; dirty = true;
  }
  if (dirty) nv_reconcile_layer_mask(layer, state);
}

void sync_clip_path_mask(CALayer *layer, CGSize box) {
  if (NvLayerMaskState *state = layer != nil ? nv_mask_state(layer, false) : nil) {
    sync_scroll_layer_masks(layer, box, state->fadeOffset);
  }
}

void apply_scroll_fading_edge_mask(CALayer *layer, uint8_t axes, float length, CGSize viewport, CGPoint offset,
                                   CGSize content, bool is_rtl) {
  if (layer == nil) return;
  const bool allowX = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool allowY = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
  const float maxX = std::max(0.0f, static_cast<float>(content.width - viewport.width));
  const float coreX = nv::host::native_scroll_x_to_core(static_cast<float>(offset.x), maxX, is_rtl);
  const nv::host::ScrollFadingStops stops = nv::host::resolve_scroll_fading_stops_rtl(
      coreX, static_cast<float>(offset.y),
      static_cast<float>(content.width), static_cast<float>(content.height),
      static_cast<float>(viewport.width), static_cast<float>(viewport.height), length, allowX, allowY, is_rtl);
  const bool anyFade = stops.x.has_value() || stops.y.has_value();
  NvLayerMaskState *state = nv_mask_state(layer, anyFade);
  if (state == nil) return;
  state->fadeOffset = offset;
  state->fadeViewport = viewport;
  state->hasFade = anyFade;
  if (!anyFade) {
    state->fadeSecondary = nil;
    nv_reconcile_layer_mask(layer, state);
    return;
  }
  CGColorRef clear = color_from_rgba(0u).CGColor, opaque = color_from_rgba(0xFF000000u).CGColor;
  auto cfg = [&](CAGradientLayer *g, const nv::host::FadingEdgeStops &st, bool horiz) {
    g.name = kNvFadingEdgeMaskName;
    g.actions = nv_mask_no_actions();
    g.startPoint = CGPointZero;
    g.endPoint = horiz ? CGPointMake(1.0, 0.0) : CGPointMake(0.0, 1.0);
    g.locations = @[ @(st.positions[0]), @(st.positions[1]), @(st.positions[2]), @(st.positions[3]) ];
    g.colors = @[
      (__bridge id)(st.alphas[0] > 0.5f ? opaque : clear),
      (__bridge id)opaque,
      (__bridge id)opaque,
      (__bridge id)(st.alphas[3] > 0.5f ? opaque : clear),
    ];
  };
  if (state->fadePrimary == nil) state->fadePrimary = [CAGradientLayer layer];
  if (stops.y) {
    cfg(state->fadePrimary, *stops.y, false);
    if (stops.x) {
      if (state->fadeSecondary == nil) state->fadeSecondary = [CAGradientLayer layer];
      cfg(state->fadeSecondary, *stops.x, true);
      state->fadeSecondary.frame = CGRectMake(0.0, 0.0, viewport.width, viewport.height);
    } else {
      state->fadeSecondary = nil;
    }
  } else {
    cfg(state->fadePrimary, *stops.x, true);
    state->fadeSecondary = nil;
  }
  nv_reconcile_layer_mask(layer, state);
}

bool clip_path_contains_point(CALayer *layer, CGPoint localPoint, CGSize box) noexcept {
  if (layer == nil) return true;
  NvLayerMaskState *state = nv_mask_state(layer, false);
  if (state == nil) return true;
  const float px = static_cast<float>(localPoint.x), py = static_cast<float>(localPoint.y);
  const float w = static_cast<float>(box.width), h = static_cast<float>(box.height);
  if (nv::host::box_shape_active(state->clipPathBytes) && !nv::host::box_shape_contains_point(state->clipPathBytes, px, py, w, h)) return false;
  if (!state->maskImageBytes.empty()) {
    if (const auto m = nv::host::decode_mask_image(state->maskImageBytes); m.has_value() && m->tag == NV_MASK_IMAGE_TAG_CUTOUT) {
      if ((m->cutout_flags & NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX) != 0u && (px < 0.0f || py < 0.0f || px > w || py > h)) return false;
      for (uint32_t i = 0u; i < m->cutout_count; ++i) {
        const auto shape = m->cutout_shape_bytes(i);
        if (nv::host::box_shape_active(shape) && nv::host::box_shape_contains_point(shape, px, py, w, h)) return false;
      }
    }
  }
  return true;
}

bool box_shape_contains_point(CALayer *layer, CGPoint localPoint, CGSize box) noexcept {
  if (layer == nil) return true;
  NvLayerMaskState *state = nv_mask_state(layer, false);
  if (state == nil || state->borderShapeBytes.empty()) return true;
  return nv::host::box_shape_contains_point(
      state->borderShapeBytes.data(), static_cast<uint32_t>(state->borderShapeBytes.size()),
      static_cast<float>(localPoint.x), static_cast<float>(localPoint.y),
      static_cast<float>(box.width), static_cast<float>(box.height));
}

}  // namespace nv::apple
