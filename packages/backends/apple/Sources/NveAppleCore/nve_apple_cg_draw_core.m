#import "nve_apple_cg_draw_core.h"

#import <dispatch/dispatch.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nve_apple_cg_draw_core.m requires ARC (-fobjc-arc)"
#endif

static const uint8_t kDlWords[9] = {0, 1, 5, 6, 4, 6, 3, 4, 0};
static const uint8_t kSvgWords[7] = {0, 2, 2, 4, 6, 0, 4};

static inline uint32_t rd_u32(const uint8_t *p) { uint32_t v = 0u; memcpy(&v, p, 4u); return v; }
static inline float rd_f32(const uint8_t *p) { float v = 0.0f; memcpy(&v, p, 4u); return v; }

static CGColorSpaceRef nve_cg_srgb_space(void) {
  static CGColorSpaceRef space = NULL;
  static dispatch_once_t once;
  dispatch_once(&once, ^{ space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB) ?: CGColorSpaceCreateDeviceRGB(); });
  return space;
}

static inline void nve_cg_set_rgba(CGContextRef ctx, uint32_t c, bool fill) {
  const CGFloat comps[4] = {(CGFloat)(c & 0xFFu) / 255.0, (CGFloat)((c >> 8u) & 0xFFu) / 255.0, (CGFloat)((c >> 16u) & 0xFFu) / 255.0, (CGFloat)((c >> 24u) & 0xFFu) / 255.0};
  if (fill) CGContextSetFillColor(ctx, comps); else CGContextSetStrokeColor(ctx, comps);
}

static void nve_cg_setup_ctx(CGContextRef ctx, CGRect bounds, CGFloat corner_radius) {
  CGContextSaveGState(ctx);
  CGContextSetAllowsAntialiasing(ctx, true);
  CGContextSetShouldAntialias(ctx, true);
  if (isfinite(corner_radius) && corner_radius > 0.0) {
    const CGFloat r = fmin(corner_radius, fmin(bounds.size.width * 0.5, bounds.size.height * 0.5));
    CGPathRef p = r > 0.0 ? CGPathCreateWithRoundedRect(bounds, r, r, NULL) : NULL;
    if (p != NULL) { CGContextAddPath(ctx, p); CGContextClip(ctx); CGPathRelease(p); } else CGContextClipToRect(ctx, bounds);
  } else CGContextClipToRect(ctx, bounds);
  CGColorSpaceRef space = nve_cg_srgb_space();
  CGContextSetFillColorSpace(ctx, space);
  CGContextSetStrokeColorSpace(ctx, space);
  CGContextSetLineCap(ctx, kCGLineCapRound);
  CGContextSetLineJoin(ctx, kCGLineJoinRound);
}

bool nve_apple_cg_draw_list_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius, const uint8_t * _Nullable bytes, size_t byte_len) {
  if (ctx == NULL || bytes == NULL || byte_len < 4u || (byte_len & 3u) != 0u || !isfinite(bounds.origin.x) || !isfinite(bounds.origin.y) ||
      !isfinite(bounds.size.width) || !isfinite(bounds.size.height) || !(bounds.size.width > 0.0) || !(bounds.size.height > 0.0)) return false;
  const uint32_t op_count = rd_u32(bytes);
  if ((size_t)op_count > NVE_APPLE_CG_DRAW_LIST_MAX_OPS) return false;
  nve_cg_setup_ctx(ctx, bounds, corner_radius);
  CGContextTranslateCTM(ctx, bounds.origin.x, bounds.origin.y);
  const CGRect local = CGRectMake(0.0, 0.0, bounds.size.width, bounds.size.height);
  size_t pos = 4u;
  uint32_t clip_depth = 0u, clip_overflow = 0u;
  for (uint32_t i = 0u; i < op_count && byte_len - pos >= 4u; ++i) {
    const uint32_t op = rd_u32(bytes + pos);
    pos += 4u;
    if (op == 0u || op > 8u || byte_len - pos < (size_t)kDlWords[op] * 4u) break;
    const uint8_t *p = bytes + pos;
    pos += (size_t)kDlWords[op] * 4u;
    if (op == 1u) {
      CGContextSaveGState(ctx); CGContextSetBlendMode(ctx, kCGBlendModeCopy);
      nve_cg_set_rgba(ctx, rd_u32(p), true); CGContextFillRect(ctx, local); CGContextRestoreGState(ctx);
    } else if (op == 2u) {
      const float w = rd_f32(p + 8u), h = rd_f32(p + 12u); const uint32_t c = rd_u32(p + 16u);
      if (w > 0.0f && h > 0.0f && (c >> 24u) != 0u) { nve_cg_set_rgba(ctx, c, true); CGContextFillRect(ctx, CGRectMake(rd_f32(p), rd_f32(p + 4u), w, h)); }
    } else if (op == 3u) {
      const float w = rd_f32(p + 8u), h = rd_f32(p + 12u), rad = rd_f32(p + 16u); const uint32_t c = rd_u32(p + 20u);
      if (w > 0.0f && h > 0.0f && (c >> 24u) != 0u) {
        nve_cg_set_rgba(ctx, c, true);
        const CGRect rect = CGRectMake(rd_f32(p), rd_f32(p + 4u), w, h);
        const CGFloat r = fmin(fmax(0.0, (CGFloat)rad), fmin(rect.size.width * 0.5, rect.size.height * 0.5));
        if (r <= 0.0) CGContextFillRect(ctx, rect);
        else { CGPathRef path = CGPathCreateWithRoundedRect(rect, r, r, NULL); if (path != NULL) { CGContextAddPath(ctx, path); CGContextFillPath(ctx); CGPathRelease(path); } }
      }
    } else if (op == 4u) {
      const float cx = rd_f32(p), cy = rd_f32(p + 4u), r = rd_f32(p + 8u); const uint32_t c = rd_u32(p + 12u);
      if (r > 0.0f && (c >> 24u) != 0u) { nve_cg_set_rgba(ctx, c, true); CGContextFillEllipseInRect(ctx, CGRectMake(cx - r, cy - r, (CGFloat)r * 2.0, (CGFloat)r * 2.0)); }
    } else if (op == 5u) {
      const float lw = rd_f32(p + 16u); const uint32_t c = rd_u32(p + 20u);
      if (lw > 0.0f && (c >> 24u) != 0u) {
        nve_cg_set_rgba(ctx, c, false); CGContextSetLineWidth(ctx, lw); CGContextBeginPath(ctx);
        CGContextMoveToPoint(ctx, rd_f32(p), rd_f32(p + 4u)); CGContextAddLineToPoint(ctx, rd_f32(p + 8u), rd_f32(p + 12u)); CGContextStrokePath(ctx);
      }
    } else if (op == 6u) {
      const float lw = rd_f32(p); const uint32_t c = rd_u32(p + 4u), n = rd_u32(p + 8u);
      if ((size_t)n > NVE_APPLE_CG_DRAW_LIST_MAX_POLYLINE_POINTS || byte_len - pos < (size_t)n * 8u) break;
      const uint8_t *pts = bytes + pos; pos += (size_t)n * 8u;
      if (n > 0u && lw > 0.0f && (c >> 24u) != 0u) {
        const float x0 = rd_f32(pts), y0 = rd_f32(pts + 4u);
        if (n == 1u) { nve_cg_set_rgba(ctx, c, true); CGContextFillEllipseInRect(ctx, CGRectMake(x0 - lw * 0.5, y0 - lw * 0.5, lw, lw)); }
        else {
          nve_cg_set_rgba(ctx, c, false); CGContextSetLineWidth(ctx, lw); CGContextBeginPath(ctx); CGContextMoveToPoint(ctx, x0, y0);
          for (uint32_t k = 1u; k < n; ++k) CGContextAddLineToPoint(ctx, rd_f32(pts + (size_t)k * 8u), rd_f32(pts + (size_t)k * 8u + 4u));
          CGContextStrokePath(ctx);
        }
      }
    } else if (op == 7u) {
      if (clip_depth < NVE_APPLE_CG_DRAW_LIST_MAX_CLIP_DEPTH) {
        ++clip_depth; CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, CGRectMake(rd_f32(p), rd_f32(p + 4u), fmaxf(0.0f, rd_f32(p + 8u)), fmaxf(0.0f, rd_f32(p + 12u))));
      } else ++clip_overflow;
    } else if (op == 8u) {
      if (clip_overflow > 0u) --clip_overflow; else if (clip_depth > 0u) { --clip_depth; CGContextRestoreGState(ctx); }
    }
  }
  while (clip_depth-- > 0u) CGContextRestoreGState(ctx);
  CGContextRestoreGState(ctx);
  return true;
}

bool nve_apple_cg_draw_list_render_words(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius, const uint32_t * _Nullable words, size_t word_count) {
  return word_count <= SIZE_MAX / 4u && nve_apple_cg_draw_list_render_bytes(ctx, bounds, corner_radius, (const uint8_t *)words, word_count * 4u);
}

uint32_t nve_apple_cg_svg_resolve_paint(uint32_t untinted, bool current_color, bool has_tint, uint32_t tint) {
  return (!current_color || !has_tint) ? untinted : ((tint & 0x00FFFFFFu) | ((((tint >> 24u) * (untinted >> 24u) + 127u) / 255u) << 24u));
}

bool nve_apple_cg_svg_view_box_transform(float vb_x, float vb_y, float vb_w, float vb_h, float dst_w, float dst_h, float * _Nullable out_scale, float * _Nullable out_tx, float * _Nullable out_ty) {
  if (!isfinite(dst_w) || !isfinite(dst_h) || dst_w <= 0.0f || dst_h <= 0.0f ||
      !isfinite(vb_x) || !isfinite(vb_y) || !isfinite(vb_w) || !isfinite(vb_h) || vb_w <= 1e-6f || vb_h <= 1e-6f) return false;
  const float scale = fminf(dst_w / vb_w, dst_h / vb_h);
  if (!isfinite(scale) || scale <= 0.0f) return false;
  if (out_scale != NULL) *out_scale = scale;
  if (out_tx != NULL) *out_tx = (dst_w - vb_w * scale) * 0.5f - vb_x * scale;
  if (out_ty != NULL) *out_ty = (dst_h - vb_h * scale) * 0.5f - vb_y * scale;
  return true;
}

bool nve_apple_cg_svg_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, const uint8_t * _Nullable bytes, size_t byte_len, bool has_tint, uint32_t tint_rgba) {
  if (ctx == NULL || bytes == NULL || byte_len < 28u || (byte_len & 3u) != 0u ||
      !isfinite(bounds.origin.x) || !isfinite(bounds.origin.y) || !isfinite(bounds.size.width) || !isfinite(bounds.size.height)) return false;
  const uint32_t op_count = rd_u32(bytes);
  float scale = 1.0f, tx = 0.0f, ty = 0.0f;
  if ((size_t)op_count > NVE_APPLE_CG_SVG_MAX_OPS ||
      !nve_apple_cg_svg_view_box_transform(rd_f32(bytes + 12u), rd_f32(bytes + 16u), rd_f32(bytes + 20u), rd_f32(bytes + 24u), (float)bounds.size.width, (float)bounds.size.height, &scale, &tx, &ty)) return false;
  nve_cg_setup_ctx(ctx, bounds, 0.0);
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
    if (op == 1u) { has_path = open = true; sx = cx = rd_f32(p); sy = cy = rd_f32(p + 4u); CGContextMoveToPoint(ctx, cx, cy); }
    else if (op >= 2u && op <= 4u) {
      has_path = true;
      if (!open) { open = true; sx = cx; sy = cy; CGContextMoveToPoint(ctx, cx, cy); }
      if (op == 2u) { cx = rd_f32(p); cy = rd_f32(p + 4u); CGContextAddLineToPoint(ctx, cx, cy); }
      else if (op == 3u) { cx = rd_f32(p + 8u); cy = rd_f32(p + 12u); CGContextAddQuadCurveToPoint(ctx, rd_f32(p), rd_f32(p + 4u), cx, cy); }
      else { cx = rd_f32(p + 16u); cy = rd_f32(p + 20u); CGContextAddCurveToPoint(ctx, rd_f32(p), rd_f32(p + 4u), rd_f32(p + 8u), rd_f32(p + 12u), cx, cy); }
    } else if (op == 5u) { if (open) { CGContextClosePath(ctx); open = false; cx = sx; cy = sy; } }
    else if (op == 6u && has_path) {
      has_path = open = false; cx = cy = 0.0f;
      const uint32_t flags = rd_u32(p); const float sw = rd_f32(p + 12u);
      const bool fill = (flags & NVE_APPLE_CG_SVG_PAINT_FILL) != 0u, stroke = (flags & NVE_APPLE_CG_SVG_PAINT_STROKE) != 0u && sw > 0.0f;
      if (fill || stroke) {
        if (fill) nve_cg_set_rgba(ctx, nve_apple_cg_svg_resolve_paint(rd_u32(p + 4u), (flags & NVE_APPLE_CG_SVG_PAINT_FILL_CURRENT_COLOR) != 0u, has_tint, tint_rgba), true);
        if (stroke) { nve_cg_set_rgba(ctx, nve_apple_cg_svg_resolve_paint(rd_u32(p + 8u), (flags & NVE_APPLE_CG_SVG_PAINT_STROKE_CURRENT_COLOR) != 0u, has_tint, tint_rgba), false); CGContextSetLineWidth(ctx, sw); }
        const bool eo = (flags & NVE_APPLE_CG_SVG_PAINT_EVEN_ODD) != 0u;
        CGContextDrawPath(ctx, !fill ? kCGPathStroke : (stroke ? (eo ? kCGPathEOFillStroke : kCGPathFillStroke) : (eo ? kCGPathEOFill : kCGPathFill)));
      } else CGContextBeginPath(ctx);
    }
  }
  CGContextBeginPath(ctx);
  CGContextRestoreGState(ctx);
  return true;
}

bool nve_apple_cg_svg_render_words(CGContextRef _Nullable ctx, CGRect bounds, const uint32_t * _Nullable words, size_t word_count, bool has_tint, uint32_t tint_rgba) {
  return word_count <= SIZE_MAX / 4u && nve_apple_cg_svg_render_bytes(ctx, bounds, (const uint8_t *)words, word_count * 4u, has_tint, tint_rgba);
}
