#import "nv/canvas/apple/core.h"

#include <math.h>
#include <nv/host/platform/apple_cg.h>

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

static const uint8_t kDlWords[9] = {0, 1, 5, 6, 4, 6, 3, 4, 0};

static void nv_dl_setup_ctx(CGContextRef ctx, CGRect bounds, CGFloat corner_radius) {
  CGContextSaveGState(ctx);
  CGContextSetAllowsAntialiasing(ctx, true);
  CGContextSetShouldAntialias(ctx, true);
  if (isfinite(corner_radius) && corner_radius > 0.0) {
    const CGFloat r = fmin(corner_radius, fmin(bounds.size.width * 0.5, bounds.size.height * 0.5));
    CGPathRef p = r > 0.0 ? CGPathCreateWithRoundedRect(bounds, r, r, NULL) : NULL;
    if (p != NULL) { CGContextAddPath(ctx, p); CGContextClip(ctx); CGPathRelease(p); }
    else CGContextClipToRect(ctx, bounds);
  } else {
    CGContextClipToRect(ctx, bounds);
  }
  CGColorSpaceRef space = nv_cg_srgb_space();
  CGContextSetFillColorSpace(ctx, space);
  CGContextSetStrokeColorSpace(ctx, space);
  CGContextSetLineCap(ctx, kCGLineCapRound);
  CGContextSetLineJoin(ctx, kCGLineJoinRound);
}

bool nv_apple_cg_draw_list_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius,
                                         const uint8_t * _Nullable bytes, size_t byte_len) {
  if (ctx == NULL || bytes == NULL || byte_len < 4u || (byte_len & 3u) != 0u ||
      !isfinite(bounds.origin.x) || !isfinite(bounds.origin.y) ||
      !isfinite(bounds.size.width) || !isfinite(bounds.size.height) ||
      !(bounds.size.width > 0.0) || !(bounds.size.height > 0.0)) {
    return false;
  }
  const uint32_t op_count = nv_cg_read_u32(bytes);
  if ((size_t)op_count > NV_APPLE_CG_DRAW_LIST_MAX_OPS) return false;
  nv_dl_setup_ctx(ctx, bounds, corner_radius);
  CGContextTranslateCTM(ctx, bounds.origin.x, bounds.origin.y);
  const CGRect local = CGRectMake(0.0, 0.0, bounds.size.width, bounds.size.height);
  size_t pos = 4u;
  uint32_t clip_depth = 0u, clip_overflow = 0u;
  for (uint32_t i = 0u; i < op_count && byte_len - pos >= 4u; ++i) {
    const uint32_t op = nv_cg_read_u32(bytes + pos);
    pos += 4u;
    if (op == 0u || op > 8u || byte_len - pos < (size_t)kDlWords[op] * 4u) break;
    const uint8_t *p = bytes + pos;
    pos += (size_t)kDlWords[op] * 4u;
    if (op == 1u) {
      CGContextSaveGState(ctx);
      CGContextSetBlendMode(ctx, kCGBlendModeCopy);
      nv_cg_set_rgba(ctx, nv_cg_read_u32(p), true);
      CGContextFillRect(ctx, local);
      CGContextRestoreGState(ctx);
    } else if (op == 2u) {
      const float w = nv_cg_read_f32(p + 8u), h = nv_cg_read_f32(p + 12u);
      const uint32_t c = nv_cg_read_u32(p + 16u);
      if (w > 0.0f && h > 0.0f && (c >> 24u) != 0u) {
        nv_cg_set_rgba(ctx, c, true);
        CGContextFillRect(ctx, CGRectMake(nv_cg_read_f32(p), nv_cg_read_f32(p + 4u), w, h));
      }
    } else if (op == 3u) {
      const float w = nv_cg_read_f32(p + 8u), h = nv_cg_read_f32(p + 12u), rad = nv_cg_read_f32(p + 16u);
      const uint32_t c = nv_cg_read_u32(p + 20u);
      if (w > 0.0f && h > 0.0f && (c >> 24u) != 0u) {
        nv_cg_set_rgba(ctx, c, true);
        const CGRect rect = CGRectMake(nv_cg_read_f32(p), nv_cg_read_f32(p + 4u), w, h);
        const CGFloat r = fmin(fmax(0.0, (CGFloat)rad), fmin(rect.size.width * 0.5, rect.size.height * 0.5));
        if (r <= 0.0) {
          CGContextFillRect(ctx, rect);
        } else {
          CGPathRef path = CGPathCreateWithRoundedRect(rect, r, r, NULL);
          if (path != NULL) { CGContextAddPath(ctx, path); CGContextFillPath(ctx); CGPathRelease(path); }
        }
      }
    } else if (op == 4u) {
      const float cx = nv_cg_read_f32(p), cy = nv_cg_read_f32(p + 4u), r = nv_cg_read_f32(p + 8u);
      const uint32_t c = nv_cg_read_u32(p + 12u);
      if (r > 0.0f && (c >> 24u) != 0u) {
        nv_cg_set_rgba(ctx, c, true);
        CGContextFillEllipseInRect(ctx, CGRectMake(cx - r, cy - r, (CGFloat)r * 2.0, (CGFloat)r * 2.0));
      }
    } else if (op == 5u) {
      const float lw = nv_cg_read_f32(p + 16u);
      const uint32_t c = nv_cg_read_u32(p + 20u);
      if (lw > 0.0f && (c >> 24u) != 0u) {
        nv_cg_set_rgba(ctx, c, false);
        CGContextSetLineWidth(ctx, lw);
        CGContextBeginPath(ctx);
        CGContextMoveToPoint(ctx, nv_cg_read_f32(p), nv_cg_read_f32(p + 4u));
        CGContextAddLineToPoint(ctx, nv_cg_read_f32(p + 8u), nv_cg_read_f32(p + 12u));
        CGContextStrokePath(ctx);
      }
    } else if (op == 6u) {
      const float lw = nv_cg_read_f32(p);
      const uint32_t c = nv_cg_read_u32(p + 4u), n = nv_cg_read_u32(p + 8u);
      if ((size_t)n > NV_APPLE_CG_DRAW_LIST_MAX_POLYLINE_POINTS || byte_len - pos < (size_t)n * 8u) break;
      const uint8_t *pts = bytes + pos;
      pos += (size_t)n * 8u;
      if (n > 0u && lw > 0.0f && (c >> 24u) != 0u) {
        const float x0 = nv_cg_read_f32(pts), y0 = nv_cg_read_f32(pts + 4u);
        if (n == 1u) {
          const CGFloat r = fmax((CGFloat)lw * 0.5, 0.5);
          nv_cg_set_rgba(ctx, c, true);
          CGContextFillEllipseInRect(ctx, CGRectMake(x0 - r, y0 - r, r * 2.0, r * 2.0));
        } else {
          nv_cg_set_rgba(ctx, c, false);
          CGContextSetLineWidth(ctx, lw);
          CGContextBeginPath(ctx);
          CGContextMoveToPoint(ctx, x0, y0);
          for (uint32_t k = 1u; k < n; ++k) {
            CGContextAddLineToPoint(ctx, nv_cg_read_f32(pts + (size_t)k * 8u), nv_cg_read_f32(pts + (size_t)k * 8u + 4u));
          }
          CGContextStrokePath(ctx);
        }
      }
    } else if (op == 7u) {
      if (clip_depth < NV_APPLE_CG_DRAW_LIST_MAX_CLIP_DEPTH) {
        ++clip_depth;
        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, CGRectMake(nv_cg_read_f32(p), nv_cg_read_f32(p + 4u),
                                            fmaxf(0.0f, nv_cg_read_f32(p + 8u)), fmaxf(0.0f, nv_cg_read_f32(p + 12u))));
      } else {
        ++clip_overflow;
      }
    } else if (op == 8u) {
      if (clip_overflow > 0u) --clip_overflow;
      else if (clip_depth > 0u) { --clip_depth; CGContextRestoreGState(ctx); }
    }
  }
  while (clip_depth-- > 0u) CGContextRestoreGState(ctx);
  CGContextRestoreGState(ctx);
  return true;
}

bool nv_apple_cg_draw_list_render_words(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius,
                                         const uint32_t * _Nullable words, size_t word_count) {
  return word_count <= SIZE_MAX / 4u &&
         nv_apple_cg_draw_list_render_bytes(ctx, bounds, corner_radius, (const uint8_t *)words, word_count * 4u);
}
