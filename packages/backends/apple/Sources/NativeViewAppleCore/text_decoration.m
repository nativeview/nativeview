#import "nv/apple/text_core.h"

#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 0
#if defined(__clang__)
#if defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nv/generated/nv_tables.generated.h>)
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE
#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 1
#endif
#endif
#endif
#if !NV_DETAIL_USE_CLANG_CNVABI_MODULE
#include <nv/generated/nv_tables.generated.h>
#endif
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE

#include <math.h>
#include <stdlib.h>

#if !__has_feature(objc_arc)
#error "text_decoration.m requires ARC (-fobjc-arc)"
#endif

NvAppleTextDecoration nv_apple_text_run_decoration(const NvTextRun *r) {
  const uint8_t set = r->text_decoration_set;
  const float thickness = (set & NV_TEXT_DECORATION_SET_THICKNESS) != 0u
                              ? (r->text_decoration_thickness == 0.0f ? 0.0f : r->text_decoration_thickness)
                              : 0.0f;
  const float offset = (set & NV_TEXT_DECORATION_SET_OFFSET) != 0u
                           ? (r->text_underline_offset == 0.0f ? 0.0f : r->text_underline_offset)
                           : 0.0f;
  return (NvAppleTextDecoration){r->text_decoration, r->text_decoration_style, set, 0u,
                                 (set & NV_TEXT_DECORATION_SET_COLOR) != 0u ? r->text_decoration_color : 0u,
                                 thickness, offset};
}

uint8_t nv_apple_text_decoration_custom_lines(NvAppleTextDecoration d, bool systemLines) {
  if (!systemLines) return d.lines;
  uint8_t system = 0u;
  if (d.style != NV_TEXT_DECORATION_STYLE_WAVY &&
      (d.set & (NV_TEXT_DECORATION_SET_THICKNESS | NV_TEXT_DECORATION_SET_OFFSET)) == 0u) {
    system |= NV_TEXT_DECORATION_UNDERLINE;
  }
  if (d.style != NV_TEXT_DECORATION_STYLE_WAVY &&
      (d.set & NV_TEXT_DECORATION_SET_THICKNESS) == 0u) {
    system |= NV_TEXT_DECORATION_LINE_THROUGH;
  }
  return (uint8_t)(d.lines & ~system);
}

/// Distances under the baseline, in points.
typedef struct NvLineGeometry {
  CGFloat center, thickness;
  /// Distance between the two lines of a double one.
  CGFloat pitch;
  /// Distance from `center` to the outer edges.
  CGFloat half;
} NvLineGeometry;

static CGFloat nv_wave_amplitude(CGFloat thickness) { return fmax(1.5, thickness * 1.25); }

static NvLineGeometry nv_line_geometry(CTFontRef font, NvAppleTextDecoration d, uint8_t line, CGFloat hairline) {
  const CGFloat automatic = font ? fmax(1.0, CTFontGetUnderlineThickness(font)) : 1.0;
  const bool thick = (d.set & NV_TEXT_DECORATION_SET_THICKNESS) != 0u;
  NvLineGeometry g;
  g.thickness = thick ? fmax((CGFloat)d.thickness, hairline) : automatic;
  g.pitch = thick ? g.thickness + 1.0 : fmax(1.5, automatic * 1.4);
  g.half = g.thickness * 0.5;
  if (d.style == NV_TEXT_DECORATION_STYLE_DOUBLE) g.half += g.pitch * 0.5;
  // A curve with its control point at the amplitude reaches half of it.
  if (d.style == NV_TEXT_DECORATION_STYLE_WAVY) g.half += nv_wave_amplitude(g.thickness) * 0.5;
  if (line == NV_TEXT_DECORATION_UNDERLINE) {
    const CGFloat automaticCenter = font ? fmax(1.0, -CTFontGetUnderlinePosition(font) - automatic) : 2.0;
    if ((d.set & NV_TEXT_DECORATION_SET_OFFSET) != 0u) g.center = d.offset + g.half;
    else if (thick) g.center = automaticCenter - automatic * 0.5 + g.half;
    else g.center = automaticCenter;
  } else if (line == NV_TEXT_DECORATION_OVERLINE) {
    // A thicker overline grows away from the text.
    const CGFloat ascent = font ? CTFontGetAscent(font) : 12.0;
    g.center = thick ? automatic - ascent - g.half : automatic * 0.5 - ascent;
  } else {
    g.center = -(font ? CTFontGetXHeight(font) : 6.0) * 0.52;
  }
  return g;
}

static const uint8_t kNvLines[3] = {
    NV_TEXT_DECORATION_UNDERLINE, NV_TEXT_DECORATION_OVERLINE, NV_TEXT_DECORATION_LINE_THROUGH};

void nv_apple_text_decoration_reach(CTFontRef font, NvAppleTextDecoration d, uint8_t lines, CGFloat *above, CGFloat *below) {
  *above = 0.0; *below = 0.0;
  for (size_t i = 0u; i < 3u; ++i) {
    if ((lines & kNvLines[i]) == 0u) continue;
    const NvLineGeometry g = nv_line_geometry(font, d, kNvLines[i], 1.0);
    *above = fmax(*above, g.half - g.center);
    *below = fmax(*below, g.half + g.center);
  }
}

static void nv_add_rule(CGContextRef ctx, CGFloat x0, CGFloat x1, CGFloat y) {
  CGContextMoveToPoint(ctx, x0, y);
  CGContextAddLineToPoint(ctx, x1, y);
}

/// A rule on whole rows of the device, so that it stays crisp at every backing scale.
static void nv_add_crisp_rule(CGContextRef ctx, CGFloat x0, CGFloat x1, CGFloat y, CGFloat thickness) {
  const CGAffineTransform ctm = CGContextGetUserSpaceToDeviceSpaceTransform(ctx);
  if (ctm.b == 0.0 && ctm.c == 0.0 && ctm.d != 0.0) {
    CGRect dev = CGContextConvertRectToDeviceSpace(ctx, CGRectMake(x0, y - thickness * 0.5, x1 - x0, thickness));
    dev.origin.y = round(dev.origin.y);
    dev.size.height = fmax(1.0, round(dev.size.height));
    const CGRect user = CGContextConvertRectToUserSpace(ctx, dev);
    y = CGRectGetMidY(user);
    CGContextSetLineWidth(ctx, CGRectGetHeight(user));
  }
  nv_add_rule(ctx, x0, x1, y);
}

static void nv_stroke_line(CGContextRef ctx, uint8_t style, NvLineGeometry g, CGFloat x0, CGFloat x1, CGFloat y) {
  const CGFloat t = g.thickness;
  CGContextSetLineWidth(ctx, t);
  CGContextSetLineDash(ctx, 0.0, NULL, 0u);
  switch (style) {
    case NV_TEXT_DECORATION_STYLE_DOUBLE:
      nv_add_crisp_rule(ctx, x0, x1, y - g.pitch * 0.5, t);
      nv_add_crisp_rule(ctx, x0, x1, y + g.pitch * 0.5, t);
      break;
    case NV_TEXT_DECORATION_STYLE_DOTTED:
      CGContextSetLineDash(ctx, 0.0, (const CGFloat[2]){t, t * 1.6}, 2u);
      nv_add_crisp_rule(ctx, x0, x1, y, t);
      break;
    case NV_TEXT_DECORATION_STYLE_DASHED:
      CGContextSetLineDash(ctx, 0.0, (const CGFloat[2]){t * 4.0, t * 2.0}, 2u);
      nv_add_crisp_rule(ctx, x0, x1, y, t);
      break;
    case NV_TEXT_DECORATION_STYLE_WAVY: {
      const CGFloat amplitude = nv_wave_amplitude(t), half = fmax(3.0, t * 2.5);
      CGContextMoveToPoint(ctx, x0, y);
      for (CGFloat x = x0, sign = 1.0; x < x1; sign = -sign) {
        const CGFloat next = fmin(x + half, x1);
        CGContextAddQuadCurveToPoint(ctx, (x + next) * 0.5, y + sign * amplitude, next, y);
        x = next;
      }
      break;
    }
    default:
      nv_add_crisp_rule(ctx, x0, x1, y, t);
      break;
  }
  CGContextStrokePath(ctx);
}

void nv_apple_text_draw_decoration(CGContextRef ctx, CTFontRef font, NvAppleTextDecoration d, uint8_t lines,
                                   CGColorRef textColor, CGFloat x0, CGFloat x1, CGFloat baseline, CGFloat down) {
  if (lines == 0u || x1 <= x0) return;
  if ((d.set & NV_TEXT_DECORATION_SET_COLOR) != 0u && ((d.rgba >> 24u) & 0xFFu) == 0u) return;
  const CGAffineTransform ctm = CGContextGetUserSpaceToDeviceSpaceTransform(ctx);
  const CGFloat scale = hypot(ctm.c, ctm.d);
  CGContextSaveGState(ctx);
  if ((d.set & NV_TEXT_DECORATION_SET_COLOR) != 0u) {
    const CGColorRef color = nv_apple_cgcolor_from_rgba(d.rgba);
    if (color) { CGContextSetStrokeColorWithColor(ctx, color); CGColorRelease(color); }
  } else if (textColor) {
    CGContextSetStrokeColorWithColor(ctx, textColor);
  }
  for (size_t i = 0u; i < 3u; ++i) {
    if ((lines & kNvLines[i]) == 0u) continue;
    const NvLineGeometry g = nv_line_geometry(font, d, kNvLines[i], scale > 0.0 ? 1.0 / scale : 1.0);
    nv_stroke_line(ctx, d.style, g, x0, x1, baseline + down * g.center);
  }
  CGContextRestoreGState(ctx);
}

bool nv_apple_ctrun_visual_x(CTRunRef run, CGFloat *out_min_x, CGFloat *out_max_x) {
  const CFIndex count = run != NULL ? CTRunGetGlyphCount(run) : 0;
  if (count <= 0) return false;
  const CGPoint *pos = CTRunGetPositionsPtr(run);
  const CGSize *adv = CTRunGetAdvancesPtr(run);
  CGPoint posStack[64];
  CGSize advStack[64];
  CGPoint *posHeap = NULL;
  CGSize *advHeap = NULL;
  if (pos == NULL) {
    posHeap = count > 64 ? (CGPoint *)malloc((size_t)count * sizeof(CGPoint)) : NULL;
    CGPoint *dst = posHeap != NULL ? posHeap : posStack;
    CTRunGetPositions(run, CFRangeMake(0, count), dst);
    pos = dst;
  }
  if (adv == NULL) {
    advHeap = count > 64 ? (CGSize *)malloc((size_t)count * sizeof(CGSize)) : NULL;
    CGSize *dst = advHeap != NULL ? advHeap : advStack;
    CTRunGetAdvances(run, CFRangeMake(0, count), dst);
    adv = dst;
  }
  CGFloat lo = pos[0].x;
  CGFloat hi = pos[0].x + adv[0].width;
  for (CFIndex i = 1; i < count; ++i) {
    const CGFloat g0 = pos[i].x;
    const CGFloat g1 = g0 + adv[i].width;
    if (g0 < lo) lo = g0;
    if (g1 > hi) hi = g1;
  }
  free(posHeap);
  free(advHeap);
  if (!(hi > lo)) return false;
  *out_min_x = lo;
  *out_max_x = hi;
  return true;
}

#if TARGET_OS_OSX || ((TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH)
bool nv_apple_text_decoration_from_value(id value, NvAppleTextDecoration *out) {
  if (![value isKindOfClass:[NSValue class]]) return false;
  [(NSValue *)value getValue:out size:sizeof *out];
  return true;
}

NSValue *nv_apple_text_decoration_value(NvAppleTextDecoration d) {
  return [NSValue valueWithBytes:&d objCType:@encode(NvAppleTextDecoration)];
}

static NSUnderlineStyle nv_underline_style(uint8_t style) {
  switch (style) {
    case NV_TEXT_DECORATION_STYLE_DOUBLE: return NSUnderlineStyleDouble;
    case NV_TEXT_DECORATION_STYLE_DOTTED: return NSUnderlineStyleSingle | NSUnderlineStylePatternDot;
    case NV_TEXT_DECORATION_STYLE_DASHED: return NSUnderlineStyleSingle | NSUnderlineStylePatternDash;
    case NV_TEXT_DECORATION_STYLE_WAVY: return NSUnderlineStyleSingle | NSUnderlineStylePatternDashDot;
    default: return NSUnderlineStyleSingle;
  }
}

void nv_apple_text_add_decoration(NSMutableDictionary<NSAttributedStringKey, id> *a, NvAppleTextDecoration d) {
  if (d.lines == 0u) return;
  a[@"nv.text.deco"] = nv_apple_text_decoration_value(d);
  const uint8_t system = (uint8_t)(d.lines & ~nv_apple_text_decoration_custom_lines(d, true));
  const bool colored = (d.set & NV_TEXT_DECORATION_SET_COLOR) != 0u;
  if ((system & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
    a[NSUnderlineStyleAttributeName] = @(nv_underline_style(d.style));
    if (colored) a[NSUnderlineColorAttributeName] = nv_apple_text_ui_color(d.rgba);
  }
  if ((system & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) {
    a[NSStrikethroughStyleAttributeName] = @(nv_underline_style(d.style));
    if (colored) a[NSStrikethroughColorAttributeName] = nv_apple_text_ui_color(d.rgba);
  }
}
#endif
