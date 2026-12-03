#import "nve_svg_apple_core.h"

#import <dispatch/dispatch.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nve_svg_apple_core.m requires ARC (-fobjc-arc)"
#endif

static const uint8_t kSvgWords[7] = {0, 2, 2, 4, 6, 0, 4};

static inline uint32_t rd_u32(const uint8_t *p) { uint32_t v = 0u; memcpy(&v, p, 4u); return v; }
static inline float rd_f32(const uint8_t *p) { float v = 0.0f; memcpy(&v, p, 4u); return v; }

static CGColorSpaceRef nve_svg_srgb_space(void) {
  static CGColorSpaceRef space = NULL;
  static dispatch_once_t once;
  dispatch_once(&once, ^{ space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB) ?: CGColorSpaceCreateDeviceRGB(); });
  return space;
}

static inline void nve_svg_set_rgba(CGContextRef ctx, uint32_t c, bool fill) {
  const CGFloat comps[4] = {
      (CGFloat)(c & 0xFFu) / 255.0,
      (CGFloat)((c >> 8u) & 0xFFu) / 255.0,
      (CGFloat)((c >> 16u) & 0xFFu) / 255.0,
      (CGFloat)((c >> 24u) & 0xFFu) / 255.0,
  };
  if (fill) CGContextSetFillColor(ctx, comps); else CGContextSetStrokeColor(ctx, comps);
}

uint32_t nve_apple_cg_svg_resolve_paint(uint32_t untinted, bool current_color, bool has_tint, uint32_t tint) {
  return (!current_color || !has_tint)
             ? untinted
             : ((tint & 0x00FFFFFFu) | ((((tint >> 24u) * (untinted >> 24u) + 127u) / 255u) << 24u));
}

bool nve_apple_cg_svg_view_box_transform(float vb_x, float vb_y, float vb_w, float vb_h, float dst_w, float dst_h,
                                         float * _Nullable out_scale, float * _Nullable out_tx, float * _Nullable out_ty) {
  if (!isfinite(dst_w) || !isfinite(dst_h) || dst_w <= 0.0f || dst_h <= 0.0f ||
      !isfinite(vb_x) || !isfinite(vb_y) || !isfinite(vb_w) || !isfinite(vb_h) || vb_w <= 1e-6f || vb_h <= 1e-6f) {
    return false;
  }
  const float scale = fminf(dst_w / vb_w, dst_h / vb_h);
  if (!isfinite(scale) || scale <= 0.0f) return false;
  if (out_scale != NULL) *out_scale = scale;
  if (out_tx != NULL) *out_tx = (dst_w - vb_w * scale) * 0.5f - vb_x * scale;
  if (out_ty != NULL) *out_ty = (dst_h - vb_h * scale) * 0.5f - vb_y * scale;
  return true;
}

bool nve_apple_cg_svg_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, const uint8_t * _Nullable bytes,
                                   size_t byte_len, bool has_tint, uint32_t tint_rgba) {
  if (ctx == NULL || bytes == NULL || byte_len < 28u || (byte_len & 3u) != 0u ||
      !isfinite(bounds.origin.x) || !isfinite(bounds.origin.y) ||
      !isfinite(bounds.size.width) || !isfinite(bounds.size.height)) {
    return false;
  }
  const uint32_t op_count = rd_u32(bytes);
  float scale = 1.0f, tx = 0.0f, ty = 0.0f;
  if ((size_t)op_count > NVE_APPLE_CG_SVG_MAX_OPS ||
      !nve_apple_cg_svg_view_box_transform(rd_f32(bytes + 12u), rd_f32(bytes + 16u),
                                           rd_f32(bytes + 20u), rd_f32(bytes + 24u),
                                           (float)bounds.size.width, (float)bounds.size.height,
                                           &scale, &tx, &ty)) {
    return false;
  }
  CGContextSaveGState(ctx);
  CGContextSetAllowsAntialiasing(ctx, true);
  CGContextSetShouldAntialias(ctx, true);
  CGContextClipToRect(ctx, bounds);
  CGColorSpaceRef space = nve_svg_srgb_space();
  CGContextSetFillColorSpace(ctx, space);
  CGContextSetStrokeColorSpace(ctx, space);
  CGContextSetLineCap(ctx, kCGLineCapRound);
  CGContextSetLineJoin(ctx, kCGLineJoinRound);
  CGContextTranslateCTM(ctx, bounds.origin.x + tx, bounds.origin.y + ty);
  CGContextScaleCTM(ctx, scale, scale);
  CGContextBeginPath(ctx);
  bool has_path = false, open = false;
  float sx = 0.0f, sy = 0.0f, cx = 0.0f, cy = 0.0f;
  size_t pos = 28u;
  for (uint32_t i = 0u; i < op_count && byte_len - pos >= 4u; ++i) {
    const uint32_t op = rd_u32(bytes + pos);
    pos += 4u;
    if (op == 0u || op > 6u || byte_len - pos < (size_t)kSvgWords[op] * 4u) break;
    const uint8_t *p = bytes + pos;
    pos += (size_t)kSvgWords[op] * 4u;
    if (op == 1u) {
      has_path = open = true;
      sx = cx = rd_f32(p);
      sy = cy = rd_f32(p + 4u);
      CGContextMoveToPoint(ctx, cx, cy);
    } else if (op >= 2u && op <= 4u) {
      has_path = true;
      if (!open) { open = true; sx = cx; sy = cy; CGContextMoveToPoint(ctx, cx, cy); }
      if (op == 2u) {
        cx = rd_f32(p); cy = rd_f32(p + 4u);
        CGContextAddLineToPoint(ctx, cx, cy);
      } else if (op == 3u) {
        cx = rd_f32(p + 8u); cy = rd_f32(p + 12u);
        CGContextAddQuadCurveToPoint(ctx, rd_f32(p), rd_f32(p + 4u), cx, cy);
      } else {
        cx = rd_f32(p + 16u); cy = rd_f32(p + 20u);
        CGContextAddCurveToPoint(ctx, rd_f32(p), rd_f32(p + 4u), rd_f32(p + 8u), rd_f32(p + 12u), cx, cy);
      }
    } else if (op == 5u) {
      if (open) { CGContextClosePath(ctx); open = false; cx = sx; cy = sy; }
    } else if (op == 6u && has_path) {
      has_path = open = false;
      cx = cy = 0.0f;
      const uint32_t flags = rd_u32(p);
      const float sw = rd_f32(p + 12u);
      const bool fill = (flags & NVE_APPLE_CG_SVG_PAINT_FILL) != 0u;
      const bool stroke = (flags & NVE_APPLE_CG_SVG_PAINT_STROKE) != 0u && sw > 0.0f;
      if (fill || stroke) {
        if (fill) {
          nve_svg_set_rgba(ctx, nve_apple_cg_svg_resolve_paint(
              rd_u32(p + 4u), (flags & NVE_APPLE_CG_SVG_PAINT_FILL_CURRENT_COLOR) != 0u, has_tint, tint_rgba), true);
        }
        if (stroke) {
          nve_svg_set_rgba(ctx, nve_apple_cg_svg_resolve_paint(
              rd_u32(p + 8u), (flags & NVE_APPLE_CG_SVG_PAINT_STROKE_CURRENT_COLOR) != 0u, has_tint, tint_rgba), false);
          CGContextSetLineWidth(ctx, sw);
        }
        const bool eo = (flags & NVE_APPLE_CG_SVG_PAINT_EVEN_ODD) != 0u;
        CGContextDrawPath(ctx, !fill ? kCGPathStroke
                                     : (stroke ? (eo ? kCGPathEOFillStroke : kCGPathFillStroke)
                                               : (eo ? kCGPathEOFill : kCGPathFill)));
      } else {
        CGContextBeginPath(ctx);
      }
    }
  }
  CGContextBeginPath(ctx);
  CGContextRestoreGState(ctx);
  return true;
}

bool nve_apple_cg_svg_render_words(CGContextRef _Nullable ctx, CGRect bounds, const uint32_t * _Nullable words,
                                   size_t word_count, bool has_tint, uint32_t tint_rgba) {
  return word_count <= SIZE_MAX / 4u &&
         nve_apple_cg_svg_render_bytes(ctx, bounds, (const uint8_t *)words, word_count * 4u, has_tint, tint_rgba);
}
