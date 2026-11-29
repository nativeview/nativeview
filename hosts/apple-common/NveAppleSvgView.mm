#import "NveAppleSvgView.h"

#include <cmath>

#include <nve/svg/svg.hpp>

namespace nve::apple {

namespace {

void set_rgba(CGContextRef ctx, svg::SvgColor c, bool fill) noexcept {
  const CGFloat comps[4] = {c.r / 255.0, c.g / 255.0, c.b / 255.0, c.a / 255.0};
  fill ? CGContextSetFillColor(ctx, comps) : CGContextSetStrokeColor(ctx, comps);
}

/// `nve::svg::draw_picture` backend: one `CGMutablePath` per shape, painted in `viewBox` space
/// under the context's CTM (so stroke widths scale with the picture like SVG's).
struct CGPathBackend {
  CGContextRef ctx;
  CGMutablePathRef path = CGPathCreateMutable();

  explicit CGPathBackend(CGContextRef c) noexcept : ctx(c) {}
  ~CGPathBackend() { CGPathRelease(path); }
  CGPathBackend(const CGPathBackend&) = delete;
  CGPathBackend& operator=(const CGPathBackend&) = delete;

  void transform(const svg::Transform& t) noexcept {
    CGContextTranslateCTM(ctx, t.tx, t.ty);
    CGContextScaleCTM(ctx, t.scale, t.scale);
  }
  void move_to(float x, float y) noexcept { CGPathMoveToPoint(path, nullptr, x, y); }
  void line_to(float x, float y) noexcept { CGPathAddLineToPoint(path, nullptr, x, y); }
  void quad_to(float cx, float cy, float x, float y) noexcept { CGPathAddQuadCurveToPoint(path, nullptr, cx, cy, x, y); }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) noexcept {
    CGPathAddCurveToPoint(path, nullptr, c1x, c1y, c2x, c2y, x, y);
  }
  void close() noexcept { CGPathCloseSubpath(path); }
  void paint(const svg::Paint& p) noexcept {
    if (p.fill) {
      set_rgba(ctx, *p.fill, true);
      CGContextAddPath(ctx, path);
      p.even_odd ? CGContextEOFillPath(ctx) : CGContextFillPath(ctx);
    }
    if (p.stroke) {
      set_rgba(ctx, *p.stroke, false);
      CGContextSetLineWidth(ctx, p.stroke_width);
      CGContextSetLineCap(ctx, kCGLineCapRound);
      CGContextSetLineJoin(ctx, kCGLineJoinRound);
      CGContextAddPath(ctx, path);
      CGContextStrokePath(ctx);
    }
    reset();
  }
  void reset() noexcept {
    CGPathRelease(path);
    path = CGPathCreateMutable();
  }
};

}  // namespace

bool render_svg_to_cgcontext(CGContextRef ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint) noexcept {
  if (ctx == nullptr || !std::isfinite(bounds.origin.x) || !std::isfinite(bounds.origin.y)) return false;
  CGContextSaveGState(ctx);
  CGContextSetShouldAntialias(ctx, true);
  CGContextClipToRect(ctx, bounds);
  CGContextTranslateCTM(ctx, bounds.origin.x, bounds.origin.y);
  CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  CGContextSetFillColorSpace(ctx, space);
  CGContextSetStrokeColorSpace(ctx, space);
  CGColorSpaceRelease(space);
  CGPathBackend backend{ctx};
  const bool drawn = svg::draw_picture(bytes, static_cast<float>(bounds.size.width),
                                       static_cast<float>(bounds.size.height), tint, backend);
  CGContextRestoreGState(ctx);
  return drawn;
}

}  // namespace nve::apple

@implementation NveAppleSvgView {
  std::optional<uint32_t> _tint;
}

- (void)setTintRgba:(uint32_t)rgba hasTint:(BOOL)hasTint {
  const std::optional<uint32_t> tint = hasTint ? std::optional<uint32_t>(rgba) : std::nullopt;
  if (tint == _tint) return;
  _tint = tint;
  if (self.hasDrawList) [self nveScheduleRedraw];
}

- (void)nvePaintBytes:(const uint8_t *)bytes
               length:(size_t)length
              context:(nullable CGContextRef)ctx
               bounds:(CGRect)bounds {
  (void)nve::apple::render_svg_to_cgcontext(ctx, bounds, std::span<const uint8_t>(bytes, length), _tint);
}

@end
