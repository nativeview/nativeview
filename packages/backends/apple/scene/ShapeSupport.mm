// Core Animation `Visual::border_shape` (`nv.res.box_shape`) paint: one paint host layer holding,
// in CSS paint order, outer `box-shadow`s (punched out under the box), the solid or gradient fill,
// inset shadows, and the concave-safe inner border (`CAShapeLayer` stroke at `2 * borderWidth`
// masked to the outer path). The host sits behind the node's children; when the node carries a
// `CALayer.mask` (overflow clip to the padding-box shape, clip-path, fading edge) it becomes an
// unmasked sibling directly below the node so the mask clips children but never the node's own
// shadows, fill, or border.
#import <nv/apple/support.h>
#import <nv/apple/text_core.h>

#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

@interface NvBoxShapeLayerState : NSObject {
 @public
  std::vector<uint8_t> bytes;
  CGSize box;
  uint32_t backgroundRgba;
  std::optional<nv::host::WideColor> backgroundWideColor;
  std::optional<nv::host::BackgroundFill> backgroundGradient;
  uint32_t borderRgba;
  float borderWidth;
  std::vector<nv::host::BoxShadow> boxShadows;
  bool hasActiveMask;
  CALayer *paintHostLayer;
}
@end

@implementation NvBoxShapeLayerState
@end

namespace nv::apple {

namespace {

char kNvBoxShapeLayerStateKey;
NSString *const kNvBoxShapePaintSublayerName = @"nv.box_shape.paint";
NSString *const kNvBoxShapePaintSiblingName = @"nv.box_shape.paint.sibling";

NSDictionary<NSString *, id<CAAction>> *nv_shape_no_actions() {
  static NSDictionary<NSString *, id<CAAction>> *actions = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    id<CAAction> none = static_cast<id<CAAction>>(NSNull.null);
    actions = @{
      @"path": none, @"fillColor": none, @"strokeColor": none, @"lineWidth": none,
      @"lineJoin": none, @"lineCap": none, @"fillRule": none, @"position": none,
      @"bounds": none, @"frame": none, @"hidden": none, @"opacity": none,
      @"zPosition": none, @"transform": none, @"sublayers": none, @"mask": none,
      @"shadowPath": none, @"shadowColor": none, @"shadowOpacity": none,
      @"shadowRadius": none, @"shadowOffset": none, @"geometryFlipped": none,
      @"colors": none, @"locations": none, @"startPoint": none, @"endPoint": none,
    };
  });
  return actions;
}

CGColorRef nv_copy_fill_cgcolor(uint32_t rgba, const std::optional<nv::host::WideColor> &wide) {
  if (wide.has_value()) {
    if (!wide->is_visible()) return nullptr;
    return nv_apple_cgcolor_from_wide(static_cast<uint8_t>(wide->space), wide->r, wide->g, wide->b, wide->a);
  }
  if ((rgba >> 24u) == 0u) return nullptr;
  return CGColorRetain(color_from_rgba(rgba).CGColor);
}

template <class L>
L *nv_shape_sublayer(CGRect bounds) {
  L *l = [L layer];
  l.frame = bounds;
  l.actions = nv_shape_no_actions();
  return l;
}

/// Filled `CAShapeLayer` mask of `path` (caller keeps ownership of `path`).
CAShapeLayer *nv_path_mask(CGRect bounds, CGPathRef _Nullable path, bool even_odd = false) {
  CAShapeLayer *m = nv_shape_sublayer<CAShapeLayer>(bounds);
  m.path = path;
  m.fillColor = color_from_rgba(0xFF000000u).CGColor;
  if (even_odd) m.fillRule = kCAFillRuleEvenOdd;
  return m;
}

/// `rect` grown by `margin` plus `hole` as an even-odd path: everything around `hole`.
CGPathRef nv_create_surround_path(CGRect rect, CGFloat margin, CGPathRef _Nullable hole) {
  CGMutablePathRef p = CGPathCreateMutable();
  CGPathAddRect(p, nullptr, CGRectInset(rect, -margin, -margin));
  if (hole != nullptr) CGPathAddPath(p, nullptr, hole);
  return p;
}

CGFloat nv_shadow_margin(const nv::host::BoxShadow &s) {
  const float sigma = std::max(0.0f, s.blur_radius) * nv::host::kBoxShadowSigmaPerBlur;
  return static_cast<CGFloat>(3.0f * sigma + std::fabs(s.spread_radius) + std::fabs(s.offset_x) +
                              std::fabs(s.offset_y) + 2.0f);
}

void nv_apply_shadow_props(CALayer *l, const nv::host::BoxShadow &s, bool opaque_color) {
  l.shadowColor = color_from_rgba(opaque_color ? (s.color | 0xFF000000u) : s.color).CGColor;
  l.shadowOpacity = 1.0f;
  l.shadowRadius = static_cast<CGFloat>(std::max(0.0f, s.blur_radius) * nv::host::kBoxShadowSigmaPerBlur);
  l.shadowOffset = CGSizeMake(static_cast<CGFloat>(s.offset_x), static_cast<CGFloat>(s.offset_y));
}

/// CSS `linear-gradient` / `radial-gradient` fill as a `CAGradientLayer` in unit coordinates.
CAGradientLayer *nv_gradient_layer(const nv::host::BackgroundFill &f, CGRect bounds) {
  CAGradientLayer *g = nv_shape_sublayer<CAGradientLayer>(bounds);
  NSMutableArray *colors = [NSMutableArray arrayWithCapacity:f.stops.size()];
  NSMutableArray<NSNumber *> *locations = [NSMutableArray arrayWithCapacity:f.stops.size()];
  for (const auto &stop : f.stops) {
    [colors addObject:(__bridge id)color_from_rgba(stop.color).CGColor];
    [locations addObject:@(std::clamp(stop.offset, 0.0f, 1.0f))];
  }
  if (colors.count == 1u) {  // A single stop paints solid: CAGradientLayer needs two.
    [colors addObject:colors[0]];
    [locations addObject:@1.0];
  }
  g.colors = colors;
  g.locations = locations;
  const CGFloat w = std::max<CGFloat>(bounds.size.width, 1e-3), h = std::max<CGFloat>(bounds.size.height, 1e-3);
  if (f.kind == nv::host::BackgroundFill::Kind::Radial) {
    g.type = kCAGradientLayerRadial;
    g.startPoint = CGPointMake(f.center_x, f.center_y);
    // `radius` is relative to the half-extent; CA reads the end offset as the ellipse radii.
    g.endPoint = CGPointMake(f.center_x + 0.5 * f.radius, f.center_y + 0.5 * f.radius);
  } else {
    // CSS angle: 0deg points up, 180deg down (y-down unit space); the gradient line spans the box
    // corners: length = |w sin| + |h cos|.
    const double rad = static_cast<double>(f.angle_deg) * M_PI / 180.0;
    const double dx = std::sin(rad), dy = -std::cos(rad);
    const double half = 0.5 * (std::fabs(w * dx) + std::fabs(h * dy));
    g.startPoint = CGPointMake(0.5 - dx * half / w, 0.5 - dy * half / h);
    g.endPoint = CGPointMake(0.5 + dx * half / w, 0.5 + dy * half / h);
  }
  return g;
}

void nv_add_outer_shadows(NSMutableArray<CALayer *> *subs, NvBoxShapeLayerState *state, CGRect bounds,
                          CGPathRef outerPath) {
  for (auto it = state->boxShadows.rbegin(); it != state->boxShadows.rend(); ++it) {
    const nv::host::BoxShadow &s = *it;
    if (s.inset || (s.color >> 24u) == 0u) continue;
    CGPathRef sPath = s.spread_radius != 0.0f ? create_box_shape_path(state->bytes, bounds, -s.spread_radius)
                                              : CGPathRetain(outerPath);
    if (sPath == nullptr) continue;
    CALayer *sl = nv_shape_sublayer<CALayer>(bounds);
    sl.masksToBounds = NO;
    sl.shadowPath = sPath;
    CGPathRelease(sPath);
    nv_apply_shadow_props(sl, s, false);
    // CSS clips outer shadows to outside the border box: punch the box out so translucent
    // backgrounds never show the shadow through.
    CGPathRef surround = nv_create_surround_path(bounds, nv_shadow_margin(s), outerPath);
    sl.mask = nv_path_mask(bounds, surround, true);
    CGPathRelease(surround);
    [subs addObject:sl];
  }
}

void nv_add_inset_shadows(NSMutableArray<CALayer *> *subs, NvBoxShapeLayerState *state, CGRect bounds,
                          float bw) {
  CGPathRef padding = nullptr;
  for (auto it = state->boxShadows.rbegin(); it != state->boxShadows.rend(); ++it) {
    const nv::host::BoxShadow &s = *it;
    if (!s.inset || (s.color >> 24u) == 0u) continue;
    if (padding == nullptr) {
      padding = create_box_shape_path(state->bytes, bounds, bw);
      if (padding == nullptr) return;  // border collapsed the padding box: nothing to shade
    }
    // A solid frame around the spread-shrunk padding shape casts its shadow inward; masking to the
    // padding shape keeps the spread band and the shadow, and drops the frame outside it.
    CGPathRef hole = create_box_shape_path(state->bytes, bounds, bw + s.spread_radius);
    CGPathRef frame = nv_create_surround_path(bounds, nv_shadow_margin(s), hole);
    if (hole != nullptr) CGPathRelease(hole);
    CAShapeLayer *il = nv_shape_sublayer<CAShapeLayer>(bounds);
    il.path = frame;
    il.fillRule = kCAFillRuleEvenOdd;
    il.fillColor = color_from_rgba(s.color).CGColor;
    nv_apply_shadow_props(il, s, true);  // the frame's alpha already carries the color alpha
    CGPathRelease(frame);
    il.mask = nv_path_mask(bounds, padding);
    [subs addObject:il];
  }
  if (padding != nullptr) CGPathRelease(padding);
}

void nv_rebuild_box_shape_layers(CALayer *layer, NvBoxShapeLayerState *state) {
  if (layer == nil || state == nil) return;
  const CGRect bounds = CGRectMake(0.0, 0.0, state->box.width, state->box.height);
  CGPathRef outerPath = create_box_shape_path(state->bytes, bounds, 0.0f);
  if (outerPath == nullptr) {
    [state->paintHostLayer removeFromSuperlayer];
    state->paintHostLayer = nil;
    return;
  }
  NSMutableArray<CALayer *> *subs = [NSMutableArray array];
  nv_add_outer_shadows(subs, state, bounds, outerPath);

  if (state->backgroundGradient.has_value() && !state->backgroundGradient->stops.empty()) {
    CAGradientLayer *g = nv_gradient_layer(*state->backgroundGradient, bounds);
    g.mask = nv_path_mask(bounds, outerPath);
    [subs addObject:g];
  } else if (CGColorRef fillColor = nv_copy_fill_cgcolor(state->backgroundRgba, state->backgroundWideColor)) {
    CAShapeLayer *fill = nv_shape_sublayer<CAShapeLayer>(bounds);
    fill.path = outerPath;
    fill.strokeColor = nil;
    fill.fillColor = fillColor;
    CGColorRelease(fillColor);
    [subs addObject:fill];
  }

  const bool borderVisible = (state->borderRgba >> 24u) != 0u && state->borderWidth > 0.0f;
  nv_add_inset_shadows(subs, state, bounds, borderVisible ? state->borderWidth : 0.0f);

  if (borderVisible) {
    CAShapeLayer *border = nv_shape_sublayer<CAShapeLayer>(bounds);
    border.fillColor = nil;
    border.lineJoin = kCALineJoinRound;
    border.lineCap = kCALineCapRound;
    border.path = outerPath;
    border.strokeColor = color_from_rgba(state->borderRgba).CGColor;
    border.lineWidth = static_cast<CGFloat>(state->borderWidth * 2.0f);
    border.mask = nv_path_mask(bounds, outerPath);
    [subs addObject:border];
  }
  CGPathRelease(outerPath);

  if (subs.count == 0u) {
    [state->paintHostLayer removeFromSuperlayer];
    state->paintHostLayer = nil;
    return;
  }
  if (state->paintHostLayer == nil) {
    state->paintHostLayer = [CALayer layer];
    state->paintHostLayer.masksToBounds = NO;
    state->paintHostLayer.actions = nv_shape_no_actions();
  }
  state->paintHostLayer.name = state->hasActiveMask ? kNvBoxShapePaintSiblingName : kNvBoxShapePaintSublayerName;
  state->paintHostLayer.sublayers = subs;
  sync_box_shape_layer_host(layer);
}

}  // namespace

CGPathRef _Nullable create_box_shape_path(std::span<const uint8_t> bytes, CGRect rect, float inset_px) {
  if (bytes.empty() || !std::isfinite(rect.origin.x) || !std::isfinite(rect.origin.y) ||
      !std::isfinite(rect.size.width) || !std::isfinite(rect.size.height) ||
      !(rect.size.width > 0.0) || !(rect.size.height > 0.0) || !std::isfinite(inset_px)) {
    return nullptr;
  }
  CGMutablePathRef path = CGPathCreateMutable();
  bool any = false;
  const bool ok = nv::host::resolve_box_shape(
      bytes.data(), static_cast<uint32_t>(bytes.size()),
      static_cast<float>(rect.origin.x), static_cast<float>(rect.origin.y),
      static_cast<float>(rect.size.width), static_cast<float>(rect.size.height),
      inset_px,
      [&](uint8_t verb, const float *c) {
        any = true;
        switch (verb) {
          case NV_PATH_VERB_MOVE_TO:
            CGPathMoveToPoint(path, nullptr, static_cast<CGFloat>(c[0]), static_cast<CGFloat>(c[1]));
            break;
          case NV_PATH_VERB_LINE_TO:
            CGPathAddLineToPoint(path, nullptr, static_cast<CGFloat>(c[0]), static_cast<CGFloat>(c[1]));
            break;
          case NV_PATH_VERB_CUBIC_TO:
            CGPathAddCurveToPoint(
                path, nullptr,
                static_cast<CGFloat>(c[0]), static_cast<CGFloat>(c[1]),
                static_cast<CGFloat>(c[2]), static_cast<CGFloat>(c[3]),
                static_cast<CGFloat>(c[4]), static_cast<CGFloat>(c[5]));
            break;
          case NV_PATH_VERB_CLOSE:
            CGPathCloseSubpath(path);
            break;
          default:
            break;
        }
      });
  if (!ok || !any || CGPathIsEmpty(path)) {
    CGPathRelease(path);
    return nullptr;
  }
  return path;
}

void sync_box_shape_layer_host(CALayer *layer) {
  if (layer == nil) return;
  NvBoxShapeLayerState *state =
      static_cast<NvBoxShapeLayerState *>(objc_getAssociatedObject(layer, &kNvBoxShapeLayerStateKey));
  if (state == nil || state->paintHostLayer == nil) return;
  CALayer *paint = state->paintHostLayer;
  CALayer *host = layer.superlayer;
#if TARGET_OS_OSX
  if (host == nil && [layer.delegate isKindOfClass:[NSView class]]) {
    NSView *superview = ((NSView *)layer.delegate).superview;
    if (superview != nil) {
      superview.wantsLayer = YES;
      host = superview.layer;
    }
  }
#endif
  const BOOL wantSibling = [paint.name isEqualToString:kNvBoxShapePaintSiblingName] && host != nil;
  if (wantSibling) {
    if (paint.superlayer != host) {
      [paint removeFromSuperlayer];
      if (layer.superlayer == host) [host insertSublayer:paint below:layer];
      else [host insertSublayer:paint atIndex:0u];
    } else if (layer.superlayer == host) {
      NSArray<CALayer *> *subs = host.sublayers;
      const NSUInteger li = [subs indexOfObjectIdenticalTo:layer];
      const NSUInteger si = [subs indexOfObjectIdenticalTo:paint];
      if (li != NSNotFound && si != NSNotFound && si + 1u != li) {
        [paint removeFromSuperlayer];
        [host insertSublayer:paint below:layer];
      }
    }
    CGRect targetFrame = layer.frame;
#if TARGET_OS_OSX
    if (CGRectIsEmpty(targetFrame) && [layer.delegate isKindOfClass:[NSView class]]) {
      targetFrame = ((NSView *)layer.delegate).frame;
    }
#endif
    if (paint.geometryFlipped != layer.geometryFlipped) paint.geometryFlipped = layer.geometryFlipped;
    if (!CGRectEqualToRect(paint.frame, targetFrame)) paint.frame = targetFrame;
    if (paint.opacity != layer.opacity) paint.opacity = layer.opacity;
    if (paint.hidden != layer.hidden) paint.hidden = layer.hidden;
    if (paint.zPosition != layer.zPosition) paint.zPosition = layer.zPosition;
    if (!CATransform3DEqualToTransform(paint.transform, layer.transform)) paint.transform = layer.transform;
  } else {
    if (paint.superlayer != layer) {
      [paint removeFromSuperlayer];
      [layer insertSublayer:paint atIndex:0u];
    }
    if (paint.geometryFlipped != NO) paint.geometryFlipped = NO;
    const CGRect bounds = CGRectMake(0.0, 0.0, state->box.width, state->box.height);
    if (!CGRectEqualToRect(paint.frame, bounds)) paint.frame = bounds;
    if (paint.opacity != 1.0f) paint.opacity = 1.0f;
    if (paint.hidden != NO) paint.hidden = NO;
    // Behind every child (CSS paints a box's own shadows, background, and border before children).
    if (paint.zPosition != -1.0) paint.zPosition = -1.0;
    if (!CATransform3DEqualToTransform(paint.transform, CATransform3DIdentity)) {
      paint.transform = CATransform3DIdentity;
    }
  }
}

void apply_box_shape_layers(CALayer *layer, const NodeStyle &style, CGSize box, bool has_active_mask) {
  if (layer == nil) return;
  if (style.border_shape_bytes.empty()) {
    remove_box_shape_layers(layer);
    return;
  }
  NvBoxShapeLayerState *state =
      static_cast<NvBoxShapeLayerState *>(objc_getAssociatedObject(layer, &kNvBoxShapeLayerStateKey));
  if (state == nil) {
    state = [[NvBoxShapeLayerState alloc] init];
    objc_setAssociatedObject(layer, &kNvBoxShapeLayerStateKey, state, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  state->bytes = style.border_shape_bytes;
  state->box = box;
  state->backgroundRgba = style.background_rgba;
  state->backgroundWideColor = style.background_wide_color;
  state->backgroundGradient = style.background_gradient;
  state->borderRgba = style.border_rgba;
  state->borderWidth = style.border_width;
  state->boxShadows = style.box_shadows;
  state->hasActiveMask = has_active_mask;
  nv_rebuild_box_shape_layers(layer, state);
}

void sync_box_shape_layers(CALayer *layer, CGSize box) {
  if (layer == nil) return;
  NvBoxShapeLayerState *state =
      static_cast<NvBoxShapeLayerState *>(objc_getAssociatedObject(layer, &kNvBoxShapeLayerStateKey));
  if (state == nil || state->bytes.empty()) return;
  if (state->box.width == box.width && state->box.height == box.height) {
    sync_box_shape_layer_host(layer);
    return;
  }
  state->box = box;
  nv_rebuild_box_shape_layers(layer, state);
}

void remove_box_shape_layers(CALayer *layer) {
  if (layer == nil) return;
  NvBoxShapeLayerState *state =
      static_cast<NvBoxShapeLayerState *>(objc_getAssociatedObject(layer, &kNvBoxShapeLayerStateKey));
  if (state == nil) return;
  [state->paintHostLayer removeFromSuperlayer];
  objc_setAssociatedObject(layer, &kNvBoxShapeLayerStateKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

bool configure_box_shape_outline_layer(CAShapeLayer *outline, const NodeStyle &style, CGSize box) {
  if (outline == nil || style.border_shape_bytes.size() < 4u || !(style.outline_width > 0.0f) ||
      !std::isfinite(style.outline_width) || (style.outline_rgba >> 24u) == 0u) {
    return false;
  }
  const float off = std::isfinite(style.outline_offset) ? style.outline_offset : 0.0f;
  const float outerInset = -(off + style.outline_width);
  if (!std::isfinite(outerInset)) return false;
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  CGPathRef outerPath = create_box_shape_path(style.border_shape_bytes, bounds, outerInset);
  if (outerPath == nullptr) return false;
  if (nv::host::box_shape_offsets_exactly(style.border_shape_bytes)) {  // exact offsets -> EvenOdd ring
    CGPathRef innerPath = create_box_shape_path(style.border_shape_bytes, bounds, -off);
    CGMutablePathRef ring = CGPathCreateMutable();
    CGPathAddPath(ring, nullptr, outerPath);
    if (innerPath != nullptr) {
      CGPathAddPath(ring, nullptr, innerPath);
      CGPathRelease(innerPath);
    }
    outline.path = ring;
    outline.fillRule = kCAFillRuleEvenOdd;
    outline.fillColor = color_from_rgba(style.outline_rgba).CGColor;
    outline.strokeColor = nil;
    outline.lineWidth = 0.0;
    CGPathRelease(ring);
  } else {  // `BoxShape::Path` ignores insets: stroke the authored path instead.
    outline.path = outerPath;
    outline.fillColor = nil;
    outline.strokeColor = color_from_rgba(style.outline_rgba).CGColor;
    outline.lineWidth = static_cast<CGFloat>(style.outline_width);
    outline.lineJoin = kCALineJoinRound;
  }
  CGPathRelease(outerPath);
  return true;
}

void apply_rectangular_layer_background(CALayer *layer, uint32_t rgba,
                                        const std::optional<nv::host::WideColor> &wide) {
  if (layer == nil) return;
  CGColorRef col = nv_copy_fill_cgcolor(rgba, wide);
  layer.backgroundColor = col;
  if (col != nullptr) CGColorRelease(col);
}

}  // namespace nv::apple
