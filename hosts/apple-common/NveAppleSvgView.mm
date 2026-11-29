#import "NveAppleSvgView.h"

#include <cmath>

#include <nve/svg/svg.hpp>

namespace nve::apple {

namespace {

void set_rgba(CGContextRef ctx, svg::SvgColor c, bool fill) noexcept {
  const CGFloat comps[4] = {c.r / 255.0, c.g / 255.0, c.b / 255.0, c.a / 255.0};
  fill ? CGContextSetFillColor(ctx, comps) : CGContextSetStrokeColor(ctx, comps);
}

/// The process-wide sRGB color space every fill / stroke color is specified in (never released).
CGColorSpaceRef srgb() noexcept {
  static CGColorSpaceRef const space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  return space;
}

/// `kCGPath*` mode painting `p` in one `CGContextDrawPath`: fill (rule `even_odd`), then stroke.
CGPathDrawingMode draw_mode(const svg::Paint& p) noexcept {
  if (!p.fill) return kCGPathStroke;
  if (p.stroke) return p.even_odd ? kCGPathEOFillStroke : kCGPathFillStroke;
  return p.even_odd ? kCGPathEOFill : kCGPathFill;
}

/// `nve::svg::draw_picture` backend: each shape is built directly on the context's current path
/// in `viewBox` space under the CTM (so stroke widths scale with the picture like SVG's) and
/// painted by one `CGContextDrawPath`, which also consumes the path. Zero allocations per shape.
struct CGContextPathBackend {
  CGContextRef ctx;

  void transform(const svg::Transform& t) noexcept {
    CGContextTranslateCTM(ctx, t.tx, t.ty);
    CGContextScaleCTM(ctx, t.scale, t.scale);
    CGContextBeginPath(ctx);
  }
  void move_to(float x, float y) noexcept { CGContextMoveToPoint(ctx, x, y); }
  void line_to(float x, float y) noexcept { CGContextAddLineToPoint(ctx, x, y); }
  void quad_to(float cx, float cy, float x, float y) noexcept { CGContextAddQuadCurveToPoint(ctx, cx, cy, x, y); }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) noexcept {
    CGContextAddCurveToPoint(ctx, c1x, c1y, c2x, c2y, x, y);
  }
  void close() noexcept { CGContextClosePath(ctx); }
  void paint(const svg::Paint& p) noexcept {
    if (p.fill) set_rgba(ctx, *p.fill, true);
    if (p.stroke) {
      set_rgba(ctx, *p.stroke, false);
      CGContextSetLineWidth(ctx, p.stroke_width);
    }
    CGContextDrawPath(ctx, draw_mode(p));
  }
  void reset() noexcept { CGContextBeginPath(ctx); }
};

}  // namespace

bool render_svg_to_cgcontext(CGContextRef ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint) noexcept {
  if (ctx == nullptr || !std::isfinite(bounds.origin.x) || !std::isfinite(bounds.origin.y)) return false;
  CGContextSaveGState(ctx);
  CGContextSetShouldAntialias(ctx, true);
  CGContextClipToRect(ctx, bounds);
  CGContextTranslateCTM(ctx, bounds.origin.x, bounds.origin.y);
  CGContextSetFillColorSpace(ctx, srgb());
  CGContextSetStrokeColorSpace(ctx, srgb());
  CGContextSetLineCap(ctx, kCGLineCapRound);
  CGContextSetLineJoin(ctx, kCGLineJoinRound);
  CGContextPathBackend backend{ctx};
  const bool drawn = svg::draw_picture(bytes, static_cast<float>(bounds.size.width),
                                       static_cast<float>(bounds.size.height), tint, backend);
  CGContextBeginPath(ctx);  // the current path is not graphics state: drop an unpainted tail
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
