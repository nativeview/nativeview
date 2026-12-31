#import <nv/apple/support.h>
#import "LayerStyle.h"

#include <nv/host/box_shape.hpp>

#include <objc/runtime.h>
#include <algorithm>
#include <array>
#include <cmath>

namespace nv::apple {
namespace {

char kNvCustomBordersLayerKey = 0;

CGRect path_tight_bounds(CGPathRef _Nullable path, CGRect fallback) noexcept {
  if (path == nullptr) return fallback;
  const CGRect b = CGPathGetPathBoundingBox(path);
  if (CGRectIsNull(b) || CGRectIsEmpty(b) || CGRectIsInfinite(b) ||
      !std::isfinite(b.origin.x) || !std::isfinite(b.origin.y) ||
      !std::isfinite(b.size.width) || !std::isfinite(b.size.height) ||
      !(b.size.width > 0.0) || !(b.size.height > 0.0)) {
    return fallback;
  }
  return b;
}

bool path_is_convex_rounded_rect(CGPathRef _Nullable path, CGRect bounds) noexcept {
  if (path == nullptr) return false;
  const CGPoint center = CGPointMake(CGRectGetMidX(bounds), CGRectGetMidY(bounds));
  __block bool hasCubic = false;
  __block bool anyConcave = false;
  __block CGPoint cur = CGPointZero;
  CGPathApplyWithBlock(path, ^(const CGPathElement *el) {
    if (el == nullptr) return;
    const CGPoint *pts = el->points;
    switch (el->type) {
      case kCGPathElementMoveToPoint:
      case kCGPathElementAddLineToPoint:
        cur = pts[0];
        break;
      case kCGPathElementAddCurveToPoint: {
        hasCubic = true;
        const double mx = 0.125 * cur.x + 0.375 * pts[0].x + 0.375 * pts[1].x + 0.125 * pts[2].x;
        const double my = 0.125 * cur.y + 0.375 * pts[0].y + 0.375 * pts[1].y + 0.125 * pts[2].y;
        const double cx = 0.5 * (cur.x + pts[2].x);
        const double cy = 0.5 * (cur.y + pts[2].y);
        const double dm = (mx - center.x) * (mx - center.x) + (my - center.y) * (my - center.y);
        const double dc = (cx - center.x) * (cx - center.x) + (cy - center.y) * (cy - center.y);
        if (dm + 1e-3 < dc) anyConcave = true;
        cur = pts[2];
        break;
      }
      case kCGPathElementAddQuadCurveToPoint:
        cur = pts[1];
        break;
      case kCGPathElementCloseSubpath:
        break;
    }
  });
  return hasCubic && !anyConcave;
}

CGPathRef create_elliptical_rrect_path(CGRect r, std::array<CGSize, 4> cr) noexcept {
  const CGFloat x0 = r.origin.x, y0 = r.origin.y;
  const CGFloat w = r.size.width, h = r.size.height;
  const CGFloat x1 = x0 + w, y1 = y0 + h;
  for (auto &c : cr) {
    c.width = (std::isfinite(c.width) && c.width > 0.0) ? c.width : 0.0;
    c.height = (std::isfinite(c.height) && c.height > 0.0) ? c.height : 0.0;
  }
  CGFloat scale = 1.0;
  const auto limit = [&](CGFloat sum, CGFloat span) {
    if (sum > span && sum > 0.0) scale = std::min(scale, span / sum);
  };
  limit(cr[0].width + cr[1].width, w);
  limit(cr[3].width + cr[2].width, w);
  limit(cr[0].height + cr[3].height, h);
  limit(cr[1].height + cr[2].height, h);
  if (scale < 1.0) {
    for (auto &c : cr) { c.width *= scale; c.height *= scale; }
  }
  if (cr[0].width <= 0.0 && cr[0].height <= 0.0 && cr[1].width <= 0.0 && cr[1].height <= 0.0 &&
      cr[2].width <= 0.0 && cr[2].height <= 0.0 && cr[3].width <= 0.0 && cr[3].height <= 0.0) {
    return CGPathCreateWithRect(r, nullptr);
  }
  constexpr CGFloat kOmk = 1.0 - 0.5522847498307936;
  CGMutablePathRef p = CGPathCreateMutable();
  CGPathMoveToPoint(p, nullptr, x0 + cr[0].width, y0);
  CGPathAddLineToPoint(p, nullptr, x1 - cr[1].width, y0);
  if (cr[1].width > 0.0 && cr[1].height > 0.0) {
    CGPathAddCurveToPoint(p, nullptr, x1 - cr[1].width * kOmk, y0, x1, y0 + cr[1].height * kOmk, x1, y0 + cr[1].height);
  } else {
    CGPathAddLineToPoint(p, nullptr, x1, y0);
    CGPathAddLineToPoint(p, nullptr, x1, y0 + cr[1].height);
  }
  CGPathAddLineToPoint(p, nullptr, x1, y1 - cr[2].height);
  if (cr[2].width > 0.0 && cr[2].height > 0.0) {
    CGPathAddCurveToPoint(p, nullptr, x1, y1 - cr[2].height * kOmk, x1 - cr[2].width * kOmk, y1, x1 - cr[2].width, y1);
  } else {
    CGPathAddLineToPoint(p, nullptr, x1, y1);
    CGPathAddLineToPoint(p, nullptr, x1 - cr[2].width, y1);
  }
  CGPathAddLineToPoint(p, nullptr, x0 + cr[3].width, y1);
  if (cr[3].width > 0.0 && cr[3].height > 0.0) {
    CGPathAddCurveToPoint(p, nullptr, x0 + cr[3].width * kOmk, y1, x0, y1 - cr[3].height * kOmk, x0, y1 - cr[3].height);
  } else {
    CGPathAddLineToPoint(p, nullptr, x0, y1);
    CGPathAddLineToPoint(p, nullptr, x0, y1 - cr[3].height);
  }
  CGPathAddLineToPoint(p, nullptr, x0, y0 + cr[0].height);
  if (cr[0].width > 0.0 && cr[0].height > 0.0) {
    CGPathAddCurveToPoint(p, nullptr, x0, y0 + cr[0].height * kOmk, x0 + cr[0].width * kOmk, y0, x0 + cr[0].width, y0);
  } else {
    CGPathAddLineToPoint(p, nullptr, x0, y0);
    CGPathAddLineToPoint(p, nullptr, x0 + cr[0].width, y0);
  }
  CGPathCloseSubpath(p);
  return p;
}

CGPathRef _Nullable create_inner_contour_path(NvAppliedLayerStyle *state, CGSize box,
                                              CGPathRef _Nullable outerPath, CGRect outerBounds,
                                              const std::array<float, 4> &w) {
  const CGFloat wt = w[0], wr = w[1], wb = w[2], wl = w[3];
  const CGFloat iw = outerBounds.size.width - wl - wr;
  const CGFloat ih = outerBounds.size.height - wt - wb;
  if (!(iw > 0.0) || !(ih > 0.0)) return nullptr;
  const CGRect innerRect = CGRectMake(outerBounds.origin.x + wl, outerBounds.origin.y + wt, iw, ih);
  const bool uniformW = (w[0] == w[1] && w[1] == w[2] && w[2] == w[3]);
  if (!state->borderShapeBytes.empty()) {
    if (!nv::host::box_shape_offsets_exactly(state->borderShapeBytes)) {
      return outerPath != nullptr ? CGPathRetain(outerPath) : nullptr;
    }
    if (uniformW) {
      return w[0] > 0.0f
                 ? create_box_shape_path(state->borderShapeBytes, CGRectMake(0.0, 0.0, box.width, box.height), w[0])
                 : (outerPath != nullptr ? CGPathRetain(outerPath) : nullptr);
    }
    float radii[4] = {};
    bool continuous = false;
    if (nv::host::box_shape_rect_radii(state->borderShapeBytes, static_cast<float>(box.width),
                                       static_cast<float>(box.height), radii, continuous)) {
      const float maxR = std::max({radii[0], radii[1], radii[2], radii[3]});
      if (maxR <= 0.0f) return CGPathCreateWithRect(innerRect, nullptr);
      if (path_is_convex_rounded_rect(outerPath, outerBounds)) {
        return create_elliptical_rrect_path(innerRect, {{
            {std::max<CGFloat>(0.0, radii[0] - wl), std::max<CGFloat>(0.0, radii[0] - wt)},
            {std::max<CGFloat>(0.0, radii[1] - wr), std::max<CGFloat>(0.0, radii[1] - wt)},
            {std::max<CGFloat>(0.0, radii[2] - wr), std::max<CGFloat>(0.0, radii[2] - wb)},
            {std::max<CGFloat>(0.0, radii[3] - wl), std::max<CGFloat>(0.0, radii[3] - wb)},
        }});
      }
    }
    if (outerPath == nullptr) return CGPathCreateWithRect(innerRect, nullptr);
    const CGFloat sx = iw / outerBounds.size.width;
    const CGFloat sy = ih / outerBounds.size.height;
    const CGAffineTransform tx = CGAffineTransformMake(
        sx, 0.0, 0.0, sy,
        innerRect.origin.x - outerBounds.origin.x * sx,
        innerRect.origin.y - outerBounds.origin.y * sy);
    return CGPathCreateCopyByTransformingPath(outerPath, &tx);
  }
  const CGFloat baseR = std::fmax(0.0, std::fmin(static_cast<CGFloat>(state->borderRadius),
                                                 std::fmin(outerBounds.size.width, outerBounds.size.height) * 0.5));
  if (!(baseR > 0.0)) return CGPathCreateWithRect(innerRect, nullptr);
  if (uniformW) {
    const CGFloat ir = std::clamp(baseR - wt, 0.0, std::fmin(iw, ih) * 0.5);
    return create_rrect_path(innerRect, ir, state->cornerCurve);
  }
  return create_elliptical_rrect_path(innerRect, {{
      {std::max<CGFloat>(0.0, baseR - wl), std::max<CGFloat>(0.0, baseR - wt)},
      {std::max<CGFloat>(0.0, baseR - wr), std::max<CGFloat>(0.0, baseR - wt)},
      {std::max<CGFloat>(0.0, baseR - wr), std::max<CGFloat>(0.0, baseR - wb)},
      {std::max<CGFloat>(0.0, baseR - wl), std::max<CGFloat>(0.0, baseR - wb)},
  }});
}

CGFloat corner_extent_for_wedges(NvAppliedLayerStyle *state, CGSize box, CGRect outerBounds) noexcept {
  const CGFloat halfMin = std::fmin(outerBounds.size.width, outerBounds.size.height) * 0.5;
  if (!state->borderShapeBytes.empty()) {
    float radii[4] = {};
    bool continuous = false;
    if (nv::host::box_shape_rect_radii(state->borderShapeBytes, static_cast<float>(box.width),
                                       static_cast<float>(box.height), radii, continuous)) {
      const CGFloat maxR = static_cast<CGFloat>(std::max({radii[0], radii[1], radii[2], radii[3]}));
      return std::clamp(maxR * (continuous ? 1.53 : 1.0), 0.0, halfMin);
    }
    return halfMin;
  }
  const CGFloat r = std::fmax(0.0, static_cast<CGFloat>(state->borderRadius));
  const CGFloat factor = state->cornerCurve == NV_CORNER_CURVE_CONTINUOUS ? 1.53 : 1.0;
  return std::clamp(r * factor, 0.0, halfMin);
}

void append_side_wedge(CGMutablePathRef path, CGRect rect, const std::array<float, 4> &w,
                       CGFloat cornerExt, size_t sideIdx) noexcept {
  const CGFloat x0 = rect.origin.x, y0 = rect.origin.y;
  const CGFloat rw = rect.size.width, rh = rect.size.height;
  const CGFloat x1 = x0 + rw, y1 = y0 + rh;
  const CGFloat wt = w[0], wr = w[1], wb = w[2], wl = w[3];
  const CGFloat sx = (wl + wr > rw && wl + wr > 0.0) ? (rw / (wl + wr)) : 1.0;
  const CGFloat sy = (wt + wb > rh && wt + wb > 0.0) ? (rh / (wt + wb)) : 1.0;
  const auto cornerPt = [&](CGFloat wx, CGFloat wy) -> CGPoint {
    const CGFloat dx = wx * sx, dy = wy * sy;
    if (!(cornerExt > 0.0)) return CGPointMake(dx, dy);
    if (dx == 0.0 && dy == 0.0) return CGPointZero;
    if (dx == 0.0) return CGPointMake(0.0, std::min(std::max(dy, cornerExt), rh));
    if (dy == 0.0) return CGPointMake(std::min(std::max(dx, cornerExt), rw), 0.0);
    const CGFloat scale = std::max(cornerExt / std::max(dx, dy), 1.0);
    return CGPointMake(std::min(dx * scale, rw * 0.5), std::min(dy * scale, rh * 0.5));
  };
  const CGPoint tl = cornerPt(wl, wt), tr = cornerPt(wr, wt);
  const CGPoint br = cornerPt(wr, wb), bl = cornerPt(wl, wb);
  CGPoint pts[4];
  switch (sideIdx) {
    case 0: pts[0] = {x0, y0}; pts[1] = {x1, y0}; pts[2] = {x1 - tr.x, y0 + tr.y}; pts[3] = {x0 + tl.x, y0 + tl.y}; break;
    case 1: pts[0] = {x1, y0}; pts[1] = {x1, y1}; pts[2] = {x1 - br.x, y1 - br.y}; pts[3] = {x1 - tr.x, y0 + tr.y}; break;
    case 2: pts[0] = {x1, y1}; pts[1] = {x0, y1}; pts[2] = {x0 + bl.x, y1 - bl.y}; pts[3] = {x1 - br.x, y1 - br.y}; break;
    default: pts[0] = {x0, y1}; pts[1] = {x0, y0}; pts[2] = {x0 + tl.x, y0 + tl.y}; pts[3] = {x0 + bl.x, y1 - bl.y}; break;
  }
  CGPathMoveToPoint(path, nullptr, pts[0].x, pts[0].y);
  CGPathAddLineToPoint(path, nullptr, pts[1].x, pts[1].y);
  CGPathAddLineToPoint(path, nullptr, pts[2].x, pts[2].y);
  CGPathAddLineToPoint(path, nullptr, pts[3].x, pts[3].y);
  CGPathCloseSubpath(path);
}

void add_styled_edge(NSMutableArray<CALayer *> *subs, CGSize box, CGPoint p0, CGPoint p1,
                     CGPoint normal, const nv::host::ResolvedSideBorder &s,
                     bool has_dash, const nv::host::DashPattern &dash) {
  if (!s.visible()) return;
  if (s.style == NV_BORDER_STYLE_DOUBLE && s.width >= nv::host::kBorderDoubleMinWidth) {
    const CGFloat bw = static_cast<CGFloat>(s.width) / 3.0;
    const CGFloat off = (static_cast<CGFloat>(s.width) - bw) * 0.5;
    for (int k : {-1, 1}) {
      CGMutablePathRef path = CGPathCreateMutable();
      CGPathMoveToPoint(path, nullptr, p0.x + normal.x * off * k, p0.y + normal.y * off * k);
      CGPathAddLineToPoint(path, nullptr, p1.x + normal.x * off * k, p1.y + normal.y * off * k);
      CAShapeLayer *l = make_border_shape_sublayer(box);
      l.path = path;
      l.strokeColor = color_from_rgba(s.color).CGColor;
      l.lineWidth = bw;
      CGPathRelease(path);
      [subs addObject:l];
    }
    return;
  }
  CGMutablePathRef path = CGPathCreateMutable();
  CGPathMoveToPoint(path, nullptr, p0.x, p0.y);
  CGPathAddLineToPoint(path, nullptr, p1.x, p1.y);
  CAShapeLayer *l = make_border_shape_sublayer(box);
  l.path = path;
  l.strokeColor = color_from_rgba(s.color).CGColor;
  l.lineWidth = static_cast<CGFloat>(s.width);
  const float edgeLen = static_cast<float>(std::hypot(p1.x - p0.x, p1.y - p0.y));
  apply_border_dash_pattern(l, s.style, s.width, edgeLen, has_dash, dash);
  CGPathRelease(path);
  [subs addObject:l];
}

}  // namespace

CALayer *_Nullable make_edge_stripe_layer(NvAppliedLayerStyle *state, CGSize box,
                                          CGPathRef _Nullable outerPath, bool shapeEvenOdd) {
  const auto &rb = state->resolvedBorders;
  if (!rb.has_visible_stripe() || !(box.width > 0.0) || !(box.height > 0.0)) return nil;
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  const CGRect ob = path_tight_bounds(outerPath, bounds);
  const std::array<float, 4> bw = {
      rb.side_present(0) ? rb.sides[0].width : 0.0f,
      rb.side_present(1) ? rb.sides[1].width : 0.0f,
      rb.side_present(2) ? rb.sides[2].width : 0.0f,
      rb.side_present(3) ? rb.sides[3].width : 0.0f,
  };
  const CGFloat padW = ob.size.width - bw[3] - bw[1];
  const CGFloat padH = ob.size.height - bw[0] - bw[2];
  if (!(padW > 0.0) || !(padH > 0.0)) return nil;
  const CGRect padRect = CGRectMake(ob.origin.x + bw[3], ob.origin.y + bw[0], padW, padH);
  const CGFloat sw = static_cast<CGFloat>(rb.stripe.width);
  CGRect stripeRect = CGRectZero;
  switch (rb.stripe.side) {
    case 0: stripeRect = CGRectMake(padRect.origin.x, padRect.origin.y, padW, std::min(sw, padH)); break;
    case 1: stripeRect = CGRectMake(CGRectGetMaxX(padRect) - std::min(sw, padW), padRect.origin.y, std::min(sw, padW), padH); break;
    case 2: stripeRect = CGRectMake(padRect.origin.x, CGRectGetMaxY(padRect) - std::min(sw, padH), padW, std::min(sw, padH)); break;
    case 3: stripeRect = CGRectMake(padRect.origin.x, padRect.origin.y, std::min(sw, padW), padH); break;
    default: return nil;
  }
  if (!(stripeRect.size.width > 0.0) || !(stripeRect.size.height > 0.0)) return nil;
  CAShapeLayer *sl = make_border_shape_sublayer(box);
  CGPathRef srPath = CGPathCreateWithRect(stripeRect, nullptr);
  sl.path = srPath;
  CGPathRelease(srPath);
  sl.fillColor = color_from_rgba(rb.stripe.color).CGColor;
  const bool hasBorder = bw[0] > 0.0f || bw[1] > 0.0f || bw[2] > 0.0f || bw[3] > 0.0f;
  const bool needClip = !state->borderShapeBytes.empty() ||
                        (state->borderRadius > 0.0f && std::isfinite(state->borderRadius));
  if (needClip) {
    CGPathRef clipPath = hasBorder
        ? create_inner_contour_path(state, box, outerPath, ob, bw)
        : (outerPath != nullptr ? CGPathRetain(outerPath)
                                : create_rrect_path(bounds, state->borderRadius, state->cornerCurve));
    if (clipPath == nullptr) return nil;
    CAShapeLayer *mask = make_border_shape_sublayer(box);
    mask.path = clipPath;
    mask.fillColor = color_from_rgba(0xFF000000u).CGColor;
    if (!state->borderShapeBytes.empty() && shapeEvenOdd) mask.fillRule = kCAFillRuleEvenOdd;
    CGPathRelease(clipPath);
    sl.mask = mask;
  }
  return sl;
}

void append_per_side_border_sublayers(NSMutableArray<CALayer *> *subs, NvAppliedLayerStyle *state,
                                      CGSize box, CGPathRef _Nullable outerPath, bool shapeEvenOdd) {
  const auto &rb = state->resolvedBorders;
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  const CGRect ob = path_tight_bounds(outerPath, bounds);
  const bool hasShape = !state->borderShapeBytes.empty();
  const bool isRoundedOrShaped = hasShape || (state->borderRadius > 0.0f && std::isfinite(state->borderRadius));
  const std::array<float, 4> widths = {
      rb.side_present(0) ? rb.sides[0].width : 0.0f,
      rb.side_present(1) ? rb.sides[1].width : 0.0f,
      rb.side_present(2) ? rb.sides[2].width : 0.0f,
      rb.side_present(3) ? rb.sides[3].width : 0.0f,
  };

  // 1. Flat-clipped isolated solid sides: straight strips anchored to the shape's outer bounding box.
  const CGFloat fsx = (widths[3] + widths[1] > ob.size.width && widths[3] + widths[1] > 0.0)
                          ? (ob.size.width / (widths[3] + widths[1])) : 1.0;
  const CGFloat fsy = (widths[0] + widths[2] > ob.size.height && widths[0] + widths[2] > 0.0)
                          ? (ob.size.height / (widths[0] + widths[2])) : 1.0;
  bool anyCurved = false;
  for (size_t i = 0u; i < 4u; ++i) {
    if (!rb.sides[i].visible()) continue;
    if (!rb.is_flat_clipped_side(i)) { anyCurved = true; continue; }
    CGRect strip = CGRectZero;
    switch (i) {
      case 0: strip = CGRectMake(ob.origin.x, ob.origin.y, ob.size.width, widths[0] * fsy); break;
      case 1: strip = CGRectMake(CGRectGetMaxX(ob) - widths[1] * fsx, ob.origin.y, widths[1] * fsx, ob.size.height); break;
      case 2: strip = CGRectMake(ob.origin.x, CGRectGetMaxY(ob) - widths[2] * fsy, ob.size.width, widths[2] * fsy); break;
      default: strip = CGRectMake(ob.origin.x, ob.origin.y, widths[3] * fsx, ob.size.height); break;
    }
    CAShapeLayer *sl = make_border_shape_sublayer(box);
    CGPathRef p = CGPathCreateWithRect(strip, nullptr);
    sl.path = p;
    CGPathRelease(p);
    sl.fillColor = color_from_rgba(rb.sides[i].color).CGColor;
    [subs addObject:sl];
  }
  if (!anyCurved) return;

  // 2. Sharp-rectangle non-uniform sides (zero mask layers).
  if (!isRoundedOrShaped) {
    for (size_t i = 0u; i < 4u; ++i) {
      const auto &s = rb.sides[i];
      if (!s.visible() || rb.is_flat_clipped_side(i)) continue;
      if (s.style == NV_BORDER_STYLE_SOLID ||
          (s.style == NV_BORDER_STYLE_DOUBLE && s.width < nv::host::kBorderDoubleMinWidth)) {
        CGMutablePathRef p = CGPathCreateMutable();
        append_side_wedge(p, ob, widths, 0.0, i);
        CAShapeLayer *sl = make_border_shape_sublayer(box);
        sl.path = p;
        sl.fillColor = color_from_rgba(s.color).CGColor;
        CGPathRelease(p);
        [subs addObject:sl];
      } else {
        const CGFloat hw = s.width * 0.5;
        switch (i) {
          case 0: add_styled_edge(subs, box, {ob.origin.x, ob.origin.y + hw}, {CGRectGetMaxX(ob), ob.origin.y + hw}, {0, 1}, s, rb.has_dash, rb.dash); break;
          case 1: add_styled_edge(subs, box, {CGRectGetMaxX(ob) - hw, ob.origin.y}, {CGRectGetMaxX(ob) - hw, CGRectGetMaxY(ob)}, {1, 0}, s, rb.has_dash, rb.dash); break;
          case 2: add_styled_edge(subs, box, {ob.origin.x, CGRectGetMaxY(ob) - hw}, {CGRectGetMaxX(ob), CGRectGetMaxY(ob) - hw}, {0, 1}, s, rb.has_dash, rb.dash); break;
          default: add_styled_edge(subs, box, {ob.origin.x + hw, ob.origin.y}, {ob.origin.x + hw, CGRectGetMaxY(ob)}, {1, 0}, s, rb.has_dash, rb.dash); break;
        }
      }
    }
    return;
  }

  // 3. Curved rounded-rect / BoxShape sides: EvenOdd outer-minus-inner ring masked by miter wedges.
  const CGFloat cornerExt = corner_extent_for_wedges(state, box, ob);
  CGPathRef effectiveOuter = outerPath != nullptr
      ? CGPathRetain(outerPath)
      : create_rrect_path(bounds, state->borderRadius, state->cornerCurve);
  const bool exactOffset = !hasShape || nv::host::box_shape_offsets_exactly(state->borderShapeBytes);
  CGPathRef ringPath = nullptr;
  if (exactOffset) {
    CGMutablePathRef rp = CGPathCreateMutable();
    CGPathAddPath(rp, nullptr, effectiveOuter);
    if (CGPathRef inner = create_inner_contour_path(state, box, effectiveOuter, ob, widths)) {
      CGPathAddPath(rp, nullptr, inner);
      CGPathRelease(inner);
    }
    ringPath = rp;
  }
  const auto make_wedge_mask = [&](CGPathRef wedge) -> CAShapeLayer * {
    CAShapeLayer *m = make_border_shape_sublayer(box);
    m.path = wedge;
    m.fillColor = color_from_rgba(0xFF000000u).CGColor;
    return m;
  };
  bool solidHandled[4] = {false, false, false, false};
  for (size_t i = 0u; i < 4u; ++i) {
    const auto &s = rb.sides[i];
    if (!s.visible() || rb.is_flat_clipped_side(i) || solidHandled[i]) continue;
    const bool isSolidLike = s.style == NV_BORDER_STYLE_SOLID ||
                             (s.style == NV_BORDER_STYLE_DOUBLE && s.width < nv::host::kBorderDoubleMinWidth);
    if (isSolidLike && exactOffset) {
      // Merge same-color solid wedges into one NonZero mask path so adjacent joins have zero AA seam.
      CGMutablePathRef wedge = CGPathCreateMutable();
      for (size_t j = i; j < 4u; ++j) {
        const auto &sj = rb.sides[j];
        const bool sjSolid = sj.style == NV_BORDER_STYLE_SOLID ||
                             (sj.style == NV_BORDER_STYLE_DOUBLE && sj.width < nv::host::kBorderDoubleMinWidth);
        if (!sj.visible() || rb.is_flat_clipped_side(j) || !sjSolid || sj.color != s.color) continue;
        append_side_wedge(wedge, ob, widths, cornerExt, j);
        solidHandled[j] = true;
      }
      CAShapeLayer *sl = make_border_shape_sublayer(box);
      sl.path = ringPath;
      sl.fillRule = kCAFillRuleEvenOdd;
      sl.fillColor = color_from_rgba(s.color).CGColor;
      sl.mask = make_wedge_mask(wedge);
      CGPathRelease(wedge);
      [subs addObject:sl];
      continue;
    }
    CGMutablePathRef wedge = CGPathCreateMutable();
    append_side_wedge(wedge, ob, widths, cornerExt, i);
    if (isSolidLike) {
      CAShapeLayer *sl = make_border_shape_sublayer(box);
      sl.path = effectiveOuter;
      sl.strokeColor = color_from_rgba(s.color).CGColor;
      sl.lineWidth = static_cast<CGFloat>(s.width * 2.0f);
      sl.lineJoin = kCALineJoinRound;
      sl.lineCap = kCALineCapRound;
      sl.mask = make_wedge_mask(wedge);
      [subs addObject:sl];
    } else if (s.style == NV_BORDER_STYLE_DOUBLE) {
      const float band = s.width / 3.0f;
      CALayer *dblGroup = [CALayer layer];
      dblGroup.frame = bounds;
      dblGroup.masksToBounds = NO;
      dblGroup.actions = paint_layer_actions();
      NSMutableArray<CALayer *> *dblSubs = [NSMutableArray array];
      for (float inset : {0.5f * band, s.width - 0.5f * band}) {
        CGPathRef bp = hasShape
            ? (exactOffset ? create_box_shape_path(state->borderShapeBytes, bounds, inset) : CGPathRetain(effectiveOuter))
            : nullptr;
        if (!hasShape) {
          const CGRect r = CGRectInset(bounds, inset, inset);
          if (r.size.width > 0.0 && r.size.height > 0.0) {
            const CGFloat baseR = std::fmin(static_cast<CGFloat>(state->borderRadius), std::fmin(box.width, box.height) * 0.5);
            const CGFloat rad = std::clamp(baseR - inset, 0.0, std::fmin(r.size.width, r.size.height) * 0.5);
            bp = create_rrect_path(r, rad, state->cornerCurve);
          }
        }
        if (bp != nullptr) {
          CAShapeLayer *l = make_border_shape_sublayer(box);
          l.path = bp;
          l.strokeColor = color_from_rgba(s.color).CGColor;
          l.lineWidth = static_cast<CGFloat>((hasShape && !exactOffset) ? band * 2.0f : band);
          l.lineJoin = kCALineJoinRound;
          CGPathRelease(bp);
          [dblSubs addObject:l];
        }
      }
      dblGroup.sublayers = dblSubs;
      dblGroup.mask = make_wedge_mask(wedge);
      [subs addObject:dblGroup];
    } else {
      const float half = 0.5f * s.width;
      CGPathRef midPath = nullptr;
      float perim = 0.0f;
      bool doubleStroke = false;
      if (hasShape) {
        midPath = exactOffset ? create_box_shape_path(state->borderShapeBytes, bounds, half) : nullptr;
        if (midPath != nullptr) {
          perim = cgpath_perimeter(midPath);
        } else {
          midPath = CGPathRetain(effectiveOuter);
          perim = cgpath_perimeter(effectiveOuter);
          doubleStroke = true;
        }
      } else {
        const CGRect r = CGRectInset(bounds, half, half);
        if (r.size.width > 0.0 && r.size.height > 0.0) {
          const CGFloat baseR = std::fmin(static_cast<CGFloat>(state->borderRadius), std::fmin(box.width, box.height) * 0.5);
          const CGFloat rad = std::clamp(baseR - half, 0.0, std::fmin(r.size.width, r.size.height) * 0.5);
          midPath = create_rrect_path(r, rad, state->cornerCurve);
          perim = nv::host::rrect_perimeter(static_cast<float>(r.size.width), static_cast<float>(r.size.height),
                                            static_cast<float>(rad), state->cornerCurve);
        }
      }
      if (midPath != nullptr) {
        CAShapeLayer *l = make_border_shape_sublayer(box);
        l.path = midPath;
        l.strokeColor = color_from_rgba(s.color).CGColor;
        l.lineWidth = static_cast<CGFloat>(doubleStroke ? s.width * 2.0f : s.width);
        l.lineJoin = kCALineJoinRound;
        apply_border_dash_pattern(l, s.style, s.width, perim, rb.has_dash, rb.dash);
        l.mask = make_wedge_mask(wedge);
        CGPathRelease(midPath);
        [subs addObject:l];
      }
    }
    CGPathRelease(wedge);
  }
  if (ringPath != nullptr) CGPathRelease(ringPath);
  CGPathRelease(effectiveOuter);
  (void)shapeEvenOdd;
}

void sync_custom_borders_layer_host(CALayer *layer) {
  if (layer == nil) return;
  CALayer *group = static_cast<CALayer *>(objc_getAssociatedObject(layer, &kNvCustomBordersLayerKey));
  if (group != nil) sync_y_down_geometry(group, group.superlayer != nil ? group.superlayer : layer);
}

void remove_custom_borders_layer(CALayer *layer) {
  if (layer == nil) return;
  CALayer *b = static_cast<CALayer *>(objc_getAssociatedObject(layer, &kNvCustomBordersLayerKey));
  if (b != nil) {
    [b removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvCustomBordersLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
}

void apply_custom_borders_layer(CALayer *layer, NvAppliedLayerStyle *state, CGSize box) {
  if (layer == nil) return;
  const auto &rb = state->resolvedBorders;
  const bool drawCustomBorders =
      rb.has_visible_border() &&
      (!rb.is_uniform_border() || rb.sides[0].style != NV_BORDER_STYLE_SOLID || rb.has_dash);
  const bool needCustom = !state->borderShapeBytes.empty()
                              ? false
                              : (rb.has_visible_stripe() || drawCustomBorders);
  if (!needCustom || !(box.width > 0.0) || !(box.height > 0.0)) {
    remove_custom_borders_layer(layer);
    return;
  }
  CALayer *group = static_cast<CALayer *>(objc_getAssociatedObject(layer, &kNvCustomBordersLayerKey));
  if (group == nil) {
    group = [CALayer layer];
    group.masksToBounds = NO;
    group.actions = paint_layer_actions();
    group.zPosition = -1.0;
    objc_setAssociatedObject(layer, &kNvCustomBordersLayerKey, group, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  } else if (group.zPosition != -1.0) {
    group.zPosition = -1.0;
  }
  if (group.superlayer != layer) {
    [group removeFromSuperlayer];
    [layer addSublayer:group];
  }
  group.frame = CGRectMake(0.0, 0.0, box.width, box.height);
  group.mask = nil;
  sync_y_down_geometry(group, layer);
  NSMutableArray<CALayer *> *subs = [NSMutableArray array];
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  CGPathRef outerPath = (state->borderRadius > 0.0f && std::isfinite(state->borderRadius))
      ? create_rrect_path(bounds, state->borderRadius, state->cornerCurve)
      : nullptr;

  if (rb.has_visible_stripe()) {
    if (CALayer *stripe = make_edge_stripe_layer(state, box, outerPath, false)) {
      [subs addObject:stripe];
    }
  }

  if (drawCustomBorders) {
    if (rb.is_uniform_border()) {
      const auto &s = rb.sides[0];
      const CGFloat baseR = std::fmax(0.0, std::fmin(static_cast<CGFloat>(state->borderRadius),
                                                     std::fmin(box.width, box.height) * 0.5));
      if (s.style == NV_BORDER_STYLE_DOUBLE && s.width >= nv::host::kBorderDoubleMinWidth) {
        const float bw = s.width / 3.0f;
        for (float inset : {0.5f * bw, s.width - 0.5f * bw}) {
          const CGRect r = CGRectInset(bounds, inset, inset);
          if (r.size.width > 0.0 && r.size.height > 0.0) {
            const CGFloat rad = std::clamp(baseR - inset, 0.0, std::fmin(r.size.width, r.size.height) * 0.5);
            CAShapeLayer *l = make_border_shape_sublayer(box);
            CGPathRef p = create_rrect_path(r, rad, state->cornerCurve);
            l.path = p;
            CGPathRelease(p);
            l.strokeColor = color_from_rgba(s.color).CGColor;
            l.lineWidth = bw;
            [subs addObject:l];
          }
        }
      } else {
        const float inset = 0.5f * s.width;
        const CGRect r = CGRectInset(bounds, inset, inset);
        if (r.size.width > 0.0 && r.size.height > 0.0) {
          const CGFloat rad = std::clamp(baseR - inset, 0.0, std::fmin(r.size.width, r.size.height) * 0.5);
          CAShapeLayer *l = make_border_shape_sublayer(box);
          CGPathRef p = create_rrect_path(r, rad, state->cornerCurve);
          l.path = p;
          CGPathRelease(p);
          l.strokeColor = color_from_rgba(s.color).CGColor;
          l.lineWidth = static_cast<CGFloat>(s.width);
          const float perim = nv::host::rrect_perimeter(
              static_cast<float>(r.size.width), static_cast<float>(r.size.height),
              static_cast<float>(rad), state->cornerCurve);
          apply_border_dash_pattern(l, s.style, s.width, perim, rb.has_dash, rb.dash);
          [subs addObject:l];
        }
      }
    } else {
      CALayer *borderGroup = [CALayer layer];
      borderGroup.frame = bounds;
      borderGroup.masksToBounds = NO;
      borderGroup.actions = paint_layer_actions();
      NSMutableArray<CALayer *> *sideSubs = [NSMutableArray array];
      append_per_side_border_sublayers(sideSubs, state, box, outerPath, false);
      borderGroup.sublayers = sideSubs;
      if (outerPath != nullptr) {
        CAShapeLayer *mask = make_border_shape_sublayer(box);
        mask.path = outerPath;
        mask.fillColor = color_from_rgba(0xFF000000u).CGColor;
        borderGroup.mask = mask;
      }
      [subs addObject:borderGroup];
    }
  }

  if (outerPath != nullptr) CGPathRelease(outerPath);
  group.sublayers = subs;
}

}  // namespace nv::apple
