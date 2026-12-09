#import "nv/svg/apple/core.h"

#include <cmath>
#include <nv/host/platform/apple_cg.h>
#include <nv/svg/svg.hpp>

#if !__has_feature(objc_arc)
#error "core.mm requires ARC (-fobjc-arc)"
#endif

namespace {

struct CoreGraphicsPathBackend {
  CGContextRef ctx;
  CGRect bounds;

  void transform(const nv::svg::Transform& t) noexcept {
    CGContextSaveGState(ctx);
    CGContextSetAllowsAntialiasing(ctx, true);
    CGContextSetShouldAntialias(ctx, true);
    CGContextClipToRect(ctx, bounds);
    CGColorSpaceRef space = nv_cg_srgb_space();
    CGContextSetFillColorSpace(ctx, space);
    CGContextSetStrokeColorSpace(ctx, space);
    CGContextSetLineCap(ctx, kCGLineCapRound);
    CGContextSetLineJoin(ctx, kCGLineJoinRound);
    CGContextTranslateCTM(ctx, bounds.origin.x + t.tx, bounds.origin.y + t.ty);
    CGContextScaleCTM(ctx, t.mirror ? -t.scale : t.scale, t.scale);
    CGContextBeginPath(ctx);
  }

  void move_to(float x, float y) noexcept { CGContextMoveToPoint(ctx, x, y); }
  void line_to(float x, float y) noexcept { CGContextAddLineToPoint(ctx, x, y); }
  void quad_to(float cx, float cy, float x, float y) noexcept {
    CGContextAddQuadCurveToPoint(ctx, cx, cy, x, y);
  }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) noexcept {
    CGContextAddCurveToPoint(ctx, c1x, c1y, c2x, c2y, x, y);
  }
  void close() noexcept { CGContextClosePath(ctx); }

  void paint(const nv::svg::ShapePaint& p) noexcept {
    if (p.fill) nv_cg_set_rgba(ctx, p.fill->to_u32(), true);
    if (p.stroke) {
      nv_cg_set_rgba(ctx, p.stroke->to_u32(), false);
      CGContextSetLineWidth(ctx, p.stroke_width);
      const CGLineCap cap = p.stroke_cap == nv::svg::StrokeCap::Butt
                                ? kCGLineCapButt
                                : (p.stroke_cap == nv::svg::StrokeCap::Square ? kCGLineCapSquare : kCGLineCapRound);
      const CGLineJoin join = p.stroke_join == nv::svg::StrokeJoin::Miter
                                  ? kCGLineJoinMiter
                                  : (p.stroke_join == nv::svg::StrokeJoin::Bevel ? kCGLineJoinBevel : kCGLineJoinRound);
      CGContextSetLineCap(ctx, cap);
      CGContextSetLineJoin(ctx, join);
    }
    const bool has_fill = p.fill.has_value();
    const bool has_stroke = p.stroke.has_value();
    CGContextDrawPath(
        ctx, !has_fill
                 ? kCGPathStroke
                 : (has_stroke ? (p.even_odd ? kCGPathEOFillStroke : kCGPathFillStroke)
                               : (p.even_odd ? kCGPathEOFill : kCGPathFill)));
  }

  void reset() noexcept { CGContextBeginPath(ctx); }
};

}  // namespace

uint32_t nv_apple_cg_svg_resolve_paint(uint32_t untinted, bool current_color, bool has_tint, uint32_t tint) {
  return nv::svg::resolve_paint(nv::svg::SvgColor::from_u32(untinted), current_color,
                                has_tint ? std::optional<uint32_t>(tint) : std::nullopt)
      .to_u32();
}

bool nv_apple_cg_svg_view_box_transform(float vb_x, float vb_y, float vb_w, float vb_h, float dst_w, float dst_h,
                                        float * _Nullable out_scale, float * _Nullable out_tx,
                                        float * _Nullable out_ty) {
  if (!std::isfinite(vb_x) || !std::isfinite(vb_y) || !std::isfinite(vb_w) || !std::isfinite(vb_h)) {
    return false;
  }
  nv::svg::picture::Header h{};
  h.view_box_x = vb_x;
  h.view_box_y = vb_y;
  h.view_box_width = vb_w;
  h.view_box_height = vb_h;
  const std::optional<nv::svg::Transform> t = nv::svg::view_box_transform(h, dst_w, dst_h);
  if (!t) return false;
  if (out_scale != nullptr) *out_scale = t->scale;
  if (out_tx != nullptr) *out_tx = t->tx;
  if (out_ty != nullptr) *out_ty = t->ty;
  return true;
}

bool nv_apple_cg_svg_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, const uint8_t * _Nullable bytes,
                                  size_t byte_len, bool has_tint, uint32_t tint_rgba, bool mirror_horizontal) {
  if (ctx == nullptr || bytes == nullptr || !std::isfinite(bounds.origin.x) || !std::isfinite(bounds.origin.y) ||
      !std::isfinite(bounds.size.width) || !std::isfinite(bounds.size.height)) {
    return false;
  }
  CoreGraphicsPathBackend backend{ctx, bounds};
  const std::optional<uint32_t> tint = has_tint ? std::optional<uint32_t>(tint_rgba) : std::nullopt;
  if (!nv::svg::draw_picture(std::span<const uint8_t>(bytes, byte_len), static_cast<float>(bounds.size.width),
                             static_cast<float>(bounds.size.height), tint, backend, mirror_horizontal)) {
    return false;
  }
  CGContextBeginPath(ctx);
  CGContextRestoreGState(ctx);
  return true;
}

bool nv_apple_cg_svg_render_words(CGContextRef _Nullable ctx, CGRect bounds, const uint32_t * _Nullable words,
                                  size_t word_count, bool has_tint, uint32_t tint_rgba, bool mirror_horizontal) {
  return word_count <= SIZE_MAX / 4u &&
         nv_apple_cg_svg_render_bytes(ctx, bounds, reinterpret_cast<const uint8_t *>(words), word_count * 4u,
                                      has_tint, tint_rgba, mirror_horizontal);
}
