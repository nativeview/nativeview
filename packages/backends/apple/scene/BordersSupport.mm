#import <nv/apple/support.h>
#import "LayerStyle.h"

#include <objc/runtime.h>
#include <algorithm>
#include <cmath>

namespace nv::apple {
namespace {

char kNvCustomBordersLayerKey = 0;
char kNvFocusRingLayerKey = 0;
char kNvOutlineLayerKey = 0;
NSString *const kNvRingSiblingName = @"nv.ring.sibling";
NSString *const kNvRingSublayerName = @"nv.ring";
NSString *const kNvOutlineSublayerName = @"nv.outline";
NSString *const kNvOutlineSiblingName = @"nv.outline.sibling";

void apply_dash(CAShapeLayer *l, uint8_t style, float width, float perimeter_px,
                bool has_dash, const nv::host::DashPattern &dash) {
  const auto res = nv::host::resolve_dash_with_dot_eps(style, width, perimeter_px, has_dash, dash);
  if (res.has_value()) {
    l.lineDashPattern = @[ @(res->on), @(res->off) ];
    switch (res->cap) {
      case NV_STROKE_CAP_ROUND: l.lineCap = kCALineCapRound; break;
      case NV_STROKE_CAP_SQUARE: l.lineCap = kCALineCapSquare; break;
      default: l.lineCap = kCALineCapButt; break;
    }
  } else {
    l.lineDashPattern = nil;
    l.lineCap = kCALineCapButt;
  }
}

float cubic_arc_length(CGPoint p0, CGPoint p1, CGPoint p2, CGPoint p3) noexcept {
  constexpr double kNodes[5] = {0.04691008, 0.23076534, 0.5, 0.76923466, 0.95308992};
  constexpr double kWeights[5] = {0.11846344, 0.23931434, 0.28444444, 0.23931434, 0.11846344};
  const double ax = p1.x - p0.x, ay = p1.y - p0.y;
  const double bx = p2.x - p1.x, by = p2.y - p1.y;
  const double cx = p3.x - p2.x, cy = p3.y - p2.y;
  double sum = 0.0;
  for (int i = 0; i < 5; ++i) {
    const double t = kNodes[i], mt = 1.0 - t;
    const double dx = 3.0 * mt * mt * ax + 6.0 * mt * t * bx + 3.0 * t * t * cx;
    const double dy = 3.0 * mt * mt * ay + 6.0 * mt * t * by + 3.0 * t * t * cy;
    sum += kWeights[i] * std::hypot(dx, dy);
  }
  return static_cast<float>(sum);
}

CGPathRef create_ring_band_path(NvAppliedLayerStyle *state, CGSize box, float width, float offset) {
  if (!state->borderShapeBytes.empty()) {
    const float mid = offset + 0.5f * width;
    return create_box_shape_path(state->borderShapeBytes, CGRectMake(0.0, 0.0, box.width, box.height), -mid);
  }
  const auto sh = nv::host::outline_stroke_shape(
      0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height),
      state->borderRadius, width, offset);
  if (sh.empty()) return nullptr;
  return create_rrect_path(CGRectMake(sh.x, sh.y, sh.width, sh.height), sh.radius, state->cornerCurve);
}

CAShapeLayer *make_shape_sublayer(CGSize box) {
  CAShapeLayer *s = [CAShapeLayer layer];
  s.frame = CGRectMake(0.0, 0.0, box.width, box.height);
  s.masksToBounds = NO;
  s.actions = paint_layer_actions();
  s.fillColor = nil;
  return s;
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
      CAShapeLayer *l = make_shape_sublayer(box);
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
  CAShapeLayer *l = make_shape_sublayer(box);
  l.path = path;
  l.strokeColor = color_from_rgba(s.color).CGColor;
  l.lineWidth = static_cast<CGFloat>(s.width);
  const float edgeLen = static_cast<float>(std::hypot(p1.x - p0.x, p1.y - p0.y));
  apply_dash(l, s.style, s.width, edgeLen, has_dash, dash);
  CGPathRelease(path);
  [subs addObject:l];
}

}  // namespace

void sync_y_down_geometry(CALayer *child, CALayer *parent) {
  if (child == nil) return;
#if TARGET_OS_OSX
  const BOOL wantFlip = parent != nil ? !parent.contentsAreFlipped : YES;
  if (child.geometryFlipped != wantFlip) child.geometryFlipped = wantFlip;
#else
  (void)parent;
  if (child.geometryFlipped != NO) child.geometryFlipped = NO;
#endif
}

float cgpath_perimeter(CGPathRef _Nullable path) noexcept {
  if (path == nullptr) return 0.0f;
  __block CGPoint start = CGPointZero;
  __block CGPoint cur = CGPointZero;
  __block bool hasSubpath = false;
  __block double total = 0.0;
  CGPathApplyWithBlock(path, ^(const CGPathElement *el) {
    if (el == nullptr) return;
    const CGPoint *pts = el->points;
    switch (el->type) {
      case kCGPathElementMoveToPoint:
        start = pts[0];
        cur = pts[0];
        hasSubpath = true;
        break;
      case kCGPathElementAddLineToPoint:
        total += std::hypot(pts[0].x - cur.x, pts[0].y - cur.y);
        cur = pts[0];
        break;
      case kCGPathElementAddQuadCurveToPoint: {
        const CGPoint c1 = CGPointMake(cur.x + (2.0 / 3.0) * (pts[0].x - cur.x),
                                       cur.y + (2.0 / 3.0) * (pts[0].y - cur.y));
        const CGPoint c2 = CGPointMake(pts[1].x + (2.0 / 3.0) * (pts[0].x - pts[1].x),
                                       pts[1].y + (2.0 / 3.0) * (pts[0].y - pts[1].y));
        total += cubic_arc_length(cur, c1, c2, pts[1]);
        cur = pts[1];
        break;
      }
      case kCGPathElementAddCurveToPoint:
        total += cubic_arc_length(cur, pts[0], pts[1], pts[2]);
        cur = pts[2];
        break;
      case kCGPathElementCloseSubpath:
        if (hasSubpath) {
          total += std::hypot(start.x - cur.x, start.y - cur.y);
          cur = start;
          hasSubpath = false;
        }
        break;
    }
  });
  return static_cast<float>(total);
}

void apply_border_dash_pattern(CAShapeLayer *layer, uint8_t style, float width, float perimeter_px,
                               bool has_dash, const nv::host::DashPattern &dash) {
  if (layer != nil) apply_dash(layer, style, width, perimeter_px, has_dash, dash);
}

void append_per_side_border_sublayers(NSMutableArray<CALayer *> *subs, CGSize box,
                                      const nv::host::ResolvedBoxBorders &rb) {
  const CGFloat w = box.width, h = box.height;
  const auto &t = rb.sides[0], &r = rb.sides[1], &b = rb.sides[2], &l = rb.sides[3];
  const bool allSolid = (!t.visible() || t.style == NV_BORDER_STYLE_SOLID) &&
                        (!r.visible() || r.style == NV_BORDER_STYLE_SOLID) &&
                        (!b.visible() || b.style == NV_BORDER_STYLE_SOLID) &&
                        (!l.visible() || l.style == NV_BORDER_STYLE_SOLID);
  if (allSolid) {
    const CGFloat tw = t.visible() ? t.width : 0.0, rw = r.visible() ? r.width : 0.0;
    const CGFloat bw = b.visible() ? b.width : 0.0, lw = l.visible() ? l.width : 0.0;
    const auto add_trap = [&](const nv::host::ResolvedSideBorder &s, CGPoint a, CGPoint c, CGPoint d, CGPoint e) {
      if (!s.visible()) return;
      CGMutablePathRef p = CGPathCreateMutable();
      CGPathMoveToPoint(p, nullptr, a.x, a.y);
      CGPathAddLineToPoint(p, nullptr, c.x, c.y);
      CGPathAddLineToPoint(p, nullptr, d.x, d.y);
      CGPathAddLineToPoint(p, nullptr, e.x, e.y);
      CGPathCloseSubpath(p);
      CAShapeLayer *sl = make_shape_sublayer(box);
      sl.path = p;
      sl.fillColor = color_from_rgba(s.color).CGColor;
      CGPathRelease(p);
      [subs addObject:sl];
    };
    add_trap(t, {0, 0}, {w, 0}, {w - rw, tw}, {lw, tw});
    add_trap(r, {w, 0}, {w, h}, {w - rw, h - bw}, {w - rw, tw});
    add_trap(b, {w, h}, {0, h}, {lw, h - bw}, {w - rw, h - bw});
    add_trap(l, {0, h}, {0, 0}, {lw, tw}, {lw, h - bw});
  } else {
    add_styled_edge(subs, box, {0, t.width * 0.5}, {w, t.width * 0.5}, {0, 1}, t, rb.has_dash, rb.dash);
    add_styled_edge(subs, box, {w - r.width * 0.5, 0}, {w - r.width * 0.5, h}, {1, 0}, r, rb.has_dash, rb.dash);
    add_styled_edge(subs, box, {0, h - b.width * 0.5}, {w, h - b.width * 0.5}, {0, 1}, b, rb.has_dash, rb.dash);
    add_styled_edge(subs, box, {l.width * 0.5, 0}, {l.width * 0.5, h}, {1, 0}, l, rb.has_dash, rb.dash);
  }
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
  const bool needCustom = !state->borderShapeBytes.empty()
                              ? false
                              : (rb.has_visible_border() &&
                                 (!rb.is_uniform_border() || rb.sides[0].style != NV_BORDER_STYLE_SOLID || rb.has_dash));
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
  sync_y_down_geometry(group, layer);
  NSMutableArray<CALayer *> *subs = [NSMutableArray array];

  if (rb.is_uniform_border()) {
    group.mask = nil;
    const auto &s = rb.sides[0];
    const CGFloat baseR = std::fmax(0.0, std::fmin(static_cast<CGFloat>(state->borderRadius),
                                                   std::fmin(box.width, box.height) * 0.5));
    if (s.style == NV_BORDER_STYLE_DOUBLE && s.width >= nv::host::kBorderDoubleMinWidth) {
      const float bw = s.width / 3.0f;
      for (float inset : {0.5f * bw, s.width - 0.5f * bw}) {
        const CGRect r = CGRectInset(CGRectMake(0.0, 0.0, box.width, box.height), inset, inset);
        if (r.size.width > 0.0 && r.size.height > 0.0) {
          const CGFloat rad = std::clamp(baseR - inset, 0.0, std::fmin(r.size.width, r.size.height) * 0.5);
          CAShapeLayer *l = make_shape_sublayer(box);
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
      const CGRect r = CGRectInset(CGRectMake(0.0, 0.0, box.width, box.height), inset, inset);
      if (r.size.width > 0.0 && r.size.height > 0.0) {
        const CGFloat rad = std::clamp(baseR - inset, 0.0, std::fmin(r.size.width, r.size.height) * 0.5);
        CAShapeLayer *l = make_shape_sublayer(box);
        CGPathRef p = create_rrect_path(r, rad, state->cornerCurve);
        l.path = p;
        CGPathRelease(p);
        l.strokeColor = color_from_rgba(s.color).CGColor;
        l.lineWidth = static_cast<CGFloat>(s.width);
        const float perim = nv::host::rrect_perimeter(
            static_cast<float>(r.size.width), static_cast<float>(r.size.height),
            static_cast<float>(rad), state->cornerCurve);
        apply_dash(l, s.style, s.width, perim, rb.has_dash, rb.dash);
        [subs addObject:l];
      }
    }
  } else {
    if (state->borderRadius > 0.0f && std::isfinite(state->borderRadius)) {
      const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
      CGPathRef clipPath = create_rrect_path(bounds, state->borderRadius, state->cornerCurve);
      CAShapeLayer *mask = make_shape_sublayer(box);
      mask.path = clipPath;
      mask.fillColor = color_from_rgba(0xFF000000u).CGColor;
      CGPathRelease(clipPath);
      group.mask = mask;
    } else {
      group.mask = nil;
    }
    append_per_side_border_sublayers(subs, box, rb);
  }
  group.sublayers = subs;
}

void remove_focus_ring_layer(CALayer *layer) {
  if (layer == nil) return;
  CALayer *ring = static_cast<CALayer *>(objc_getAssociatedObject(layer, &kNvFocusRingLayerKey));
  if (ring != nil) {
#if TARGET_OS_OSX
    ring.delegate = nil;
    if (NvAppliedLayerStyle *st = applied_layer_style(layer); st != nil) {
      if (st->siblingRingLayer == ring) st->siblingRingLayer = nil;
      [st clearPaintOwnerIfUnused];
    }
#endif
    [ring removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvFocusRingLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
}

void place_sibling_ring_above(CALayer *owner, CALayer *ring) {
  CALayer *host = owner.superlayer;
  if (host == nil || host != ring.superlayer) return;
  NSArray<CALayer *> *subs = host.sublayers;
  const NSUInteger li = [subs indexOfObjectIdenticalTo:owner];
  const NSUInteger ri = [subs indexOfObjectIdenticalTo:ring];
  if (li != NSNotFound && ri != NSNotFound && ri != li + 1u) {
    [ring removeFromSuperlayer];
    [host insertSublayer:ring above:owner];
  }
}

void place_sibling_outline_above(CALayer *owner, CALayer *outline) {
  CALayer *host = owner.superlayer;
  if (host == nil || host != outline.superlayer) return;
  NSArray<CALayer *> *subs = host.sublayers;
  const NSUInteger li = [subs indexOfObjectIdenticalTo:owner];
  const NSUInteger oi = [subs indexOfObjectIdenticalTo:outline];
  const BOOL hasRing = li != NSNotFound && li + 1u < subs.count && [subs[li + 1u].name isEqualToString:kNvRingSiblingName];
  const NSUInteger ai = hasRing ? li + 1u : li;
  if (ai != NSNotFound && oi != NSNotFound && oi != ai + 1u) {
    [outline removeFromSuperlayer];
    [host insertSublayer:outline above:(hasRing ? subs[ai] : owner)];
  }
}

void sync_focus_ring_layer_host(CALayer *layer) {
  if (layer == nil) return;
  CALayer *ring = static_cast<CALayer *>(objc_getAssociatedObject(layer, &kNvFocusRingLayerKey));
  if (ring == nil) return;
  CALayer *host = sibling_host(layer);
  const BOOL wantSibling = [ring.name isEqualToString:kNvRingSiblingName] && host != nil;
  if (wantSibling) {
    if (ring.superlayer != host) {
      [ring removeFromSuperlayer];
      if (layer.superlayer == host) [host insertSublayer:ring above:layer];
      else [host addSublayer:ring];
    } else if (layer.superlayer == host) {
      place_sibling_ring_above(layer, ring);
    }
    mirror_layer_geometry(ring, layer);
    sync_y_down_geometry(ring, host);
#if TARGET_OS_OSX
    if (NvAppliedLayerStyle *state = applied_layer_style(layer); state != nil) {
      state->paintOwner = layer;
      state->siblingRingLayer = ring;
      if (ring.delegate != state) ring.delegate = state;
      [ring setNeedsLayout];
    }
#endif
  } else {
#if TARGET_OS_OSX
    if (ring.delegate != nil) ring.delegate = nil;
    if (NvAppliedLayerStyle *state = applied_layer_style(layer); state != nil) {
      if (state->siblingRingLayer == ring) state->siblingRingLayer = nil;
      [state clearPaintOwnerIfUnused];
    }
#endif
    if (ring.superlayer != layer) {
      [ring removeFromSuperlayer];
      [layer addSublayer:ring];
    }
    ring.frame = CGRectMake(0.0, 0.0, layer.bounds.size.width, layer.bounds.size.height);
    ring.opacity = 1.0f;
    ring.hidden = NO;
    ring.zPosition = 9999.0;
    ring.transform = CATransform3DIdentity;
    sync_y_down_geometry(ring, layer);
  }
}

void sync_outline_layer_host(CALayer *layer) {
  if (layer == nil) return;
  sync_box_paint_host(layer);
  sync_custom_borders_layer_host(layer);
  sync_focus_ring_layer_host(layer);
  CAShapeLayer *outline = static_cast<CAShapeLayer *>(objc_getAssociatedObject(layer, &kNvOutlineLayerKey));
  if (outline == nil) return;
  CALayer *host = sibling_host(layer);
  const BOOL wantSibling = [outline.name isEqualToString:kNvOutlineSiblingName] && host != nil;
  if (wantSibling) {
    if (outline.superlayer != host) {
      [outline removeFromSuperlayer];
      if (layer.superlayer == host) {
        NSArray<CALayer *> *subs = host.sublayers;
        const NSUInteger li = [subs indexOfObjectIdenticalTo:layer];
        const BOOL hasRing = li != NSNotFound && li + 1u < subs.count && [subs[li + 1u].name isEqualToString:kNvRingSiblingName];
        [host insertSublayer:outline above:(hasRing ? subs[li + 1u] : layer)];
      } else {
        [host addSublayer:outline];
      }
    } else if (layer.superlayer == host) {
      place_sibling_outline_above(layer, outline);
    }
    mirror_layer_geometry(outline, layer);
    sync_y_down_geometry(outline, host);
#if TARGET_OS_OSX
    if (NvAppliedLayerStyle *state = applied_layer_style(layer); state != nil) {
      state->paintOwner = layer;
      state->siblingOutlineLayer = outline;
      if (outline.delegate != state) outline.delegate = state;
      [outline setNeedsLayout];
    }
#endif
  } else {
#if TARGET_OS_OSX
    if (outline.delegate != nil) outline.delegate = nil;
    if (NvAppliedLayerStyle *state = applied_layer_style(layer); state != nil) {
      if (state->siblingOutlineLayer == outline) state->siblingOutlineLayer = nil;
      [state clearPaintOwnerIfUnused];
    }
#endif
    if (outline.superlayer != layer) {
      [outline removeFromSuperlayer];
      [layer addSublayer:outline];
    }
    if (!CGRectEqualToRect(outline.frame, CGRectMake(0.0, 0.0, layer.bounds.size.width, layer.bounds.size.height))) {
      outline.frame = CGRectMake(0.0, 0.0, layer.bounds.size.width, layer.bounds.size.height);
    }
    if (outline.opacity != 1.0f) outline.opacity = 1.0f;
    if (outline.hidden != NO) outline.hidden = NO;
    if (outline.zPosition != 10000.0) outline.zPosition = 10000.0;
    if (!CATransform3DEqualToTransform(outline.transform, CATransform3DIdentity)) {
      outline.transform = CATransform3DIdentity;
    }
    sync_y_down_geometry(outline, layer);
  }
}

void remove_outline_layer(CALayer *layer) {
  if (layer == nil) return;
  remove_focus_ring_layer(layer);
  remove_custom_borders_layer(layer);
  CAShapeLayer *outline = static_cast<CAShapeLayer *>(objc_getAssociatedObject(layer, &kNvOutlineLayerKey));
  if (outline != nil) {
#if TARGET_OS_OSX
    outline.delegate = nil;
    if (NvAppliedLayerStyle *st = applied_layer_style(layer); st != nil) {
      if (st->siblingOutlineLayer == outline) st->siblingOutlineLayer = nil;
      [st clearPaintOwnerIfUnused];
    }
#endif
    [outline removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvOutlineLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  if (NvAppliedLayerStyle *cached = applied_layer_style(layer); cached != nil) {
    cached->outlineRgba = 0u;
    cached->outlineWidth = 0.0f;
  }
}

void apply_outline_layer(CALayer *layer, NvAppliedLayerStyle *state, CGSize box) {
  CAShapeLayer *outline = static_cast<CAShapeLayer *>(objc_getAssociatedObject(layer, &kNvOutlineLayerKey));
  if (outline == nil) {
    for (CALayer *sub in layer.sublayers) {
      if (([sub.name isEqualToString:kNvOutlineSublayerName] || [sub.name isEqualToString:kNvOutlineSiblingName]) &&
          [sub isKindOfClass:[CAShapeLayer class]]) {
        outline = static_cast<CAShapeLayer *>(sub);
        objc_setAssociatedObject(layer, &kNvOutlineLayerKey, outline, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        break;
      }
    }
  }
  const auto drop_outline = [&]() {
    if (outline == nil) return;
#if TARGET_OS_OSX
    outline.delegate = nil;
    if (NvAppliedLayerStyle *st = applied_layer_style(layer); st != nil) {
      if (st->siblingOutlineLayer == outline) st->siblingOutlineLayer = nil;
      [st clearPaintOwnerIfUnused];
    }
#endif
    [outline removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvOutlineLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  };
  const auto ensure_outline = [&]() {
    if (outline == nil) {
      outline = [CAShapeLayer layer];
      outline.masksToBounds = NO;
      outline.actions = paint_layer_actions();
      objc_setAssociatedObject(layer, &kNvOutlineLayerKey, outline, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    const bool protrudes = (state->outlineOffset + state->outlineWidth) > 0.0f;
    outline.name = ((state->clipsChildren || layer.mask != nil) && protrudes) ? kNvOutlineSiblingName : kNvOutlineSublayerName;
  };
  const bool outlineEnabled = state->outlineStyle != NV_BORDER_STYLE_NONE && (state->outlineRgba >> 24u) != 0u && state->outlineWidth > 0.0f;
  if (!state->borderShapeBytes.empty() && outlineEnabled) {
    ensure_outline();
    if (configure_box_shape_outline_layer(outline, state, box)) sync_outline_layer_host(layer);
    else drop_outline();
    return;
  }
  const auto shape = nv::host::outline_stroke_shape(
      0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height),
      state->borderRadius, state->outlineWidth, state->outlineOffset);
  if (outlineEnabled && !shape.empty()) {
    ensure_outline();
    outline.fillColor = nil;
    if (state->outlineStyle == NV_BORDER_STYLE_DOUBLE && shape.stroke_width >= nv::host::kBorderDoubleMinWidth) {
      const float bw = shape.stroke_width / 3.0f;
      CGMutablePathRef dp = CGPathCreateMutable();
      for (float off : {state->outlineOffset, state->outlineOffset + state->outlineWidth - bw}) {
        const auto s2 = nv::host::outline_stroke_shape(0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height), state->borderRadius, bw, off);
        if (!s2.empty()) {
          CGPathRef sub = create_rrect_path(CGRectMake(s2.x, s2.y, s2.width, s2.height), s2.radius, state->cornerCurve);
          CGPathAddPath(dp, nullptr, sub);
          CGPathRelease(sub);
        }
      }
      outline.path = dp; CGPathRelease(dp);
      outline.lineWidth = static_cast<CGFloat>(bw); outline.lineDashPattern = nil;
    } else {
      CGPathRef p = create_rrect_path(CGRectMake(shape.x, shape.y, shape.width, shape.height), shape.radius, state->cornerCurve);
      outline.path = p; CGPathRelease(p);
      outline.lineWidth = static_cast<CGFloat>(shape.stroke_width);
      const float perim = nv::host::rrect_perimeter(shape.width, shape.height, shape.radius, state->cornerCurve);
      apply_border_dash_pattern(outline, state->outlineStyle, shape.stroke_width, perim);
    }
    outline.strokeColor = color_from_rgba(state->outlineRgba).CGColor;
    sync_outline_layer_host(layer);
  } else {
    drop_outline();
  }
}

void apply_focus_ring_layer(CALayer *layer, NvAppliedLayerStyle *state, CGSize box) {
  if (layer == nil) return;
  const auto &ring = state->resolvedBorders.ring;
  if (!ring.visible() || !(box.width > 0.0) || !(box.height > 0.0)) {
    remove_focus_ring_layer(layer);
    return;
  }
  CALayer *group = static_cast<CALayer *>(objc_getAssociatedObject(layer, &kNvFocusRingLayerKey));
  if (group == nil) {
    group = [CALayer layer];
    group.masksToBounds = NO;
    group.actions = paint_layer_actions();
    objc_setAssociatedObject(layer, &kNvFocusRingLayerKey, group, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  const bool protrudes = !ring.inset;
  group.name = ((state->clipsChildren || layer.mask != nil) && protrudes) ? kNvRingSiblingName : kNvRingSublayerName;
  NSMutableArray<CALayer *> *subs = [NSMutableArray array];
  if (ring.offset_width > 0.0f && (ring.offset_color >> 24u) != 0u) {
    const float off = ring.inset ? -ring.offset_width : 0.0f;
    if (CGPathRef bp = create_ring_band_path(state, box, ring.offset_width, off)) {
      CAShapeLayer *bl = make_shape_sublayer(box);
      bl.path = bp;
      bl.strokeColor = color_from_rgba(ring.offset_color).CGColor;
      bl.lineWidth = static_cast<CGFloat>(ring.offset_width);
      CGPathRelease(bp);
      [subs addObject:bl];
    }
  }
  const float ringOff = ring.inset ? -(ring.offset_width + ring.width) : ring.offset_width;
  if (CGPathRef rp = create_ring_band_path(state, box, ring.width, ringOff)) {
    CAShapeLayer *rl = make_shape_sublayer(box);
    rl.path = rp;
    rl.strokeColor = color_from_rgba(ring.color).CGColor;
    rl.lineWidth = static_cast<CGFloat>(ring.width);
    CGPathRelease(rp);
    [subs addObject:rl];
  }
  group.sublayers = subs;
  sync_focus_ring_layer_host(layer);
}

}  // namespace nv::apple
