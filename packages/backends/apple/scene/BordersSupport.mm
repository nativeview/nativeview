#import <nv/apple/support.h>
#import "LayerStyle.h"

#include <objc/runtime.h>
#include <algorithm>
#include <cmath>

namespace nv::apple {
namespace {

char kNvCustomBordersLayerKey = 0;
char kNvFocusRingLayerKey = 0;
NSString *const kNvRingSiblingName = @"nv.ring.sibling";
NSString *const kNvRingSublayerName = @"nv.ring";

void apply_dash(CAShapeLayer *l, uint8_t style, float width) {
  const auto pat = nv::host::border_dash_pattern(style, width);
  if (pat[0] > 0.0f) {
    l.lineDashPattern = @[ @(pat[0]), @(pat[1]) ];
    l.lineCap = style == NV_BORDER_STYLE_DOTTED ? kCALineCapRound : kCALineCapButt;
  } else {
    l.lineDashPattern = nil;
    l.lineCap = kCALineCapButt;
  }
}

CGPathRef create_ring_band_path(const NodeStyle &style, CGSize box, float width, float offset) {
  if (!style.border_shape_bytes.empty()) {
    const float mid = offset + 0.5f * width;
    return create_box_shape_path(style.border_shape_bytes, CGRectMake(0.0, 0.0, box.width, box.height), -mid);
  }
  const auto sh = nv::host::outline_stroke_shape(
      0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height),
      style.border_radius, width, offset);
  if (sh.empty()) return nullptr;
  return create_rrect_path(CGRectMake(sh.x, sh.y, sh.width, sh.height), sh.radius, style.corner_curve);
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
                     CGPoint normal, const nv::host::ResolvedSideBorder &s) {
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
  apply_dash(l, s.style, s.width);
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

void apply_border_dash_pattern(CAShapeLayer *layer, uint8_t style, float width) {
  if (layer != nil) apply_dash(layer, style, width);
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
    add_styled_edge(subs, box, {0, t.width * 0.5}, {w, t.width * 0.5}, {0, 1}, t);
    add_styled_edge(subs, box, {w - r.width * 0.5, 0}, {w - r.width * 0.5, h}, {1, 0}, r);
    add_styled_edge(subs, box, {0, h - b.width * 0.5}, {w, h - b.width * 0.5}, {0, 1}, b);
    add_styled_edge(subs, box, {l.width * 0.5, 0}, {l.width * 0.5, h}, {1, 0}, l);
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

void apply_custom_borders_layer(CALayer *layer, const NodeStyle &style, CGSize box) {
  if (layer == nil) return;
  const auto &rb = style.resolved_borders;
  const bool needCustom = !style.border_shape_bytes.empty()
                              ? false
                              : (rb.has_visible_border() &&
                                 (!rb.is_uniform_border() || rb.sides[0].style != NV_BORDER_STYLE_SOLID));
  if (!needCustom || !(box.width > 0.0) || !(box.height > 0.0)) {
    remove_custom_borders_layer(layer);
    return;
  }
  CALayer *group = static_cast<CALayer *>(objc_getAssociatedObject(layer, &kNvCustomBordersLayerKey));
  if (group == nil) {
    group = [CALayer layer];
    group.masksToBounds = NO;
    group.actions = paint_layer_actions();
    group.zPosition = 9998.0;
    objc_setAssociatedObject(layer, &kNvCustomBordersLayerKey, group, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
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
    if (s.style == NV_BORDER_STYLE_DOUBLE && s.width >= nv::host::kBorderDoubleMinWidth) {
      const float bw = s.width / 3.0f;
      for (float inset : {0.5f * bw, s.width - 0.5f * bw}) {
        const CGRect r = CGRectInset(CGRectMake(0.0, 0.0, box.width, box.height), inset, inset);
        if (r.size.width > 0.0 && r.size.height > 0.0) {
          CAShapeLayer *l = make_shape_sublayer(box);
          CGPathRef p = create_rrect_path(r, std::max<CGFloat>(0.0, style.border_radius - inset), style.corner_curve);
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
        CAShapeLayer *l = make_shape_sublayer(box);
        CGPathRef p = create_rrect_path(r, std::max<CGFloat>(0.0, style.border_radius - inset), style.corner_curve);
        l.path = p;
        CGPathRelease(p);
        l.strokeColor = color_from_rgba(s.color).CGColor;
        l.lineWidth = static_cast<CGFloat>(s.width);
        apply_dash(l, s.style, s.width);
        [subs addObject:l];
      }
    }
  } else {
    if (style.border_radius > 0.0f && std::isfinite(style.border_radius)) {
      const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
      CGPathRef clipPath = create_rrect_path(bounds, style.border_radius, style.corner_curve);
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
    [ring removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvFocusRingLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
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
    }
    ring.bounds = layer.bounds;
    ring.anchorPoint = layer.anchorPoint;
    ring.position = layer.position;
    ring.transform = layer.transform;
    ring.zPosition = layer.zPosition;
    ring.opacity = layer.opacity;
    ring.hidden = layer.hidden;
    sync_y_down_geometry(ring, host);
  } else {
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

void apply_focus_ring_layer(CALayer *layer, const NodeStyle &style, CGSize box) {
  if (layer == nil) return;
  const auto &ring = style.resolved_borders.ring;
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
  group.name = ((style.clips_children || layer.mask != nil) && protrudes) ? kNvRingSiblingName : kNvRingSublayerName;
  NSMutableArray<CALayer *> *subs = [NSMutableArray array];
  if (ring.offset_width > 0.0f && (ring.offset_color >> 24u) != 0u) {
    const float off = ring.inset ? -ring.offset_width : 0.0f;
    if (CGPathRef bp = create_ring_band_path(style, box, ring.offset_width, off)) {
      CAShapeLayer *bl = make_shape_sublayer(box);
      bl.path = bp;
      bl.strokeColor = color_from_rgba(ring.offset_color).CGColor;
      bl.lineWidth = static_cast<CGFloat>(ring.offset_width);
      CGPathRelease(bp);
      [subs addObject:bl];
    }
  }
  const float ringOff = ring.inset ? -(ring.offset_width + ring.width) : ring.offset_width;
  if (CGPathRef rp = create_ring_band_path(style, box, ring.width, ringOff)) {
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
