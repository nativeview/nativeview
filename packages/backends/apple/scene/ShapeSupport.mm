// Ordinary boxes use native corners and borders with a gradient clipped to its own corners.
// An explicit border shape groups outer shadows, fill, inset shadows and border in paint order.
// A view that draws its own content needs its background below its backing layer.
#import "LayerStyle.h"
#import <nv/apple/text_core.h>

#import <QuartzCore/QuartzCore.h>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

namespace nv::apple {

NSDictionary<NSString *, id<CAAction>> *paint_layer_actions() {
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
      @"cornerRadius": none, @"cornerCurve": none, @"type": none, @"masksToBounds": none,
      @"colors": none, @"locations": none, @"startPoint": none, @"endPoint": none,
    };
  });
  return actions;
}

namespace {

CGColorRef nv_copy_fill_cgcolor(NvAppliedLayerStyle *state) {
  // A single stop or a zero-radius radial gradient resolves to its last color.
  const auto &gradient = state->backgroundGradient;
  const auto &wide = state->backgroundWideColor;
  if (wide.has_value()) {
    if (!wide->is_visible()) return nullptr;
    return nv_apple_cgcolor_from_wide(static_cast<uint8_t>(wide->space), wide->r, wide->g, wide->b, wide->a);
  }
  const uint32_t rgba = gradient && !gradient->stops.empty() ? gradient->stops.back().color : state->backgroundRgba;
  if ((rgba >> 24u) == 0u) return nullptr;
  return CGColorRetain(color_from_rgba(rgba).CGColor);
}

template <class L>
L *nv_shape_sublayer(CGRect bounds) {
  L *l = [L layer];
  l.actions = paint_layer_actions();
  l.frame = bounds;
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
void nv_set_gradient_stops(CAGradientLayer *g, const nv::host::BackgroundFill &f) {
  NSMutableArray *colors = [NSMutableArray arrayWithCapacity:f.stops.size()];
  NSMutableArray<NSNumber *> *locations = [NSMutableArray arrayWithCapacity:f.stops.size()];
  for (const auto &stop : f.stops) {
    [colors addObject:(__bridge id)color_from_rgba(stop.color).CGColor];
    [locations addObject:@(std::clamp(stop.offset, 0.0f, 1.0f))];
  }
  g.colors = colors;
  g.locations = locations;
}

void nv_set_gradient_geometry(CAGradientLayer *g, const nv::host::BackgroundFill &f, CGSize box) {
  const CGFloat w = std::max<CGFloat>(box.width, 1e-3), h = std::max<CGFloat>(box.height, 1e-3);
  if (f.kind == nv::host::BackgroundFill::Kind::Conic) {
    g.type = kCAGradientLayerConic;
    g.startPoint = CGPointMake(0.5, 0.5);
    // Square conic sublayer is always oriented Y-down (`contentsAreFlipped == YES`), where 12 o'clock
    // is `(0.5, 0.0)` and CoreAnimation sweeps clockwise from `startPoint -> endPoint`.
    const double rad = static_cast<double>(f.start_angle_rad);
    g.endPoint = CGPointMake(0.5 + 0.5 * std::sin(rad), 0.5 - 0.5 * std::cos(rad));
  } else if (f.kind == nv::host::BackgroundFill::Kind::Radial) {
    g.type = kCAGradientLayerRadial;
    g.startPoint = CGPointMake(f.center_x, f.center_y);
    // `radius` is relative to the half-extent; CA reads the end offset as the ellipse radii.
    g.endPoint = CGPointMake(f.center_x + 0.5 * f.radius, f.center_y + 0.5 * f.radius);
  } else {
    g.type = kCAGradientLayerAxial;
    // CA projects in unit coordinates. Scale the CSS normal by the box first, then
    // span its extrema on the unit square so the corner colors remain the endpoints.
    const double rad = static_cast<double>(f.angle_deg) * M_PI / 180.0;
    const double a = w * std::sin(rad), b = -h * std::cos(rad);
    const double k = 0.5 * (std::fabs(a) + std::fabs(b)) / (a * a + b * b);
    g.startPoint = CGPointMake(0.5 - a * k, 0.5 - b * k);
    g.endPoint = CGPointMake(0.5 + a * k, 0.5 + b * k);
  }
}

void nv_add_outer_shadows(NSMutableArray<CALayer *> *subs, NvAppliedLayerStyle *state, CGRect bounds,
                          CGPathRef outerPath) {
  for (auto it = state->boxShadows.rbegin(); it != state->boxShadows.rend(); ++it) {
    const nv::host::BoxShadow &s = *it;
    if (s.inset || (s.color >> 24u) == 0u) continue;
    CGPathRef sPath = s.spread_radius != 0.0f ? create_box_shape_path(state->borderShapeBytes, bounds, -s.spread_radius)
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

void nv_add_inset_shadows(NSMutableArray<CALayer *> *subs, NvAppliedLayerStyle *state, CGRect bounds,
                          float bw) {
  CGPathRef padding = nullptr;
  for (auto it = state->boxShadows.rbegin(); it != state->boxShadows.rend(); ++it) {
    const nv::host::BoxShadow &s = *it;
    if (!s.inset || (s.color >> 24u) == 0u) continue;
    if (padding == nullptr) {
      padding = create_box_shape_path(state->borderShapeBytes, bounds, bw);
      if (padding == nullptr) return;  // border collapsed the padding box: nothing to shade
    }
    // A solid frame around the spread-shrunk padding shape casts its shadow inward; masking to the
    // padding shape keeps the spread band and the shadow, and drops the frame outside it.
    CGPathRef hole = create_box_shape_path(state->borderShapeBytes, bounds, bw + s.spread_radius);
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

/// Positions and flips a square conic `CAGradientLayer` inside its clipping container so non-square
/// boxes keep true isotropic CSS angles and AppKit/UIKit Y-flip state never inverts CW sweep.
void nv_sync_conic_sublayer(CAGradientLayer *g, const nv::host::BackgroundFill &f, CGSize box) {
  if (g == nil) return;
  const CGFloat w = std::max<CGFloat>(box.width, 0.0), h = std::max<CGFloat>(box.height, 0.0);
  const CGFloat cx = static_cast<CGFloat>(f.center_x) * w;
  const CGFloat cy = static_cast<CGFloat>(f.center_y) * h;
  const CGFloat rx = std::max(std::fabs(cx), std::fabs(w - cx));
  const CGFloat ry = std::max(std::fabs(cy), std::fabs(h - cy));
  const CGFloat side = std::max<CGFloat>(2.0, 2.0 * std::hypot(rx, ry));
  CALayer *parent = g.superlayer;
  const BOOL parentFlipped = parent != nil ? parent.contentsAreFlipped : YES;
  const BOOL needFlip = !parentFlipped;
  if (g.geometryFlipped != needFlip) g.geometryFlipped = needFlip;
  const CGFloat cyParent = parentFlipped ? cy : (h - cy);
  const CGRect sqFrame = CGRectMake(cx - side * 0.5, cyParent - side * 0.5, side, side);
  if (!CGRectEqualToRect(g.frame, sqFrame)) g.frame = sqFrame;
}

void nv_rebuild_box_shape_layers(NvAppliedLayerStyle *state) {
  const CGRect bounds = CGRectMake(0.0, 0.0, state->box.width, state->box.height);
  CGPathRef outerPath = create_box_shape_path(state->borderShapeBytes, bounds, 0.0f);
  if (outerPath == nullptr) {
    [state removePaint];
    return;
  }
  state->conicGradientLayer = nil;
  NSMutableArray<CALayer *> *subs = [NSMutableArray array];
  nv_add_outer_shadows(subs, state, bounds, outerPath);

  if (state.needsGradientLayer) {
    const auto &grad = *state->backgroundGradient;
    if (grad.kind == nv::host::BackgroundFill::Kind::Conic) {
      CALayer *container = nv_shape_sublayer<CALayer>(bounds);
      container.masksToBounds = YES;
      CAGradientLayer *g = nv_shape_sublayer<CAGradientLayer>(bounds);
      nv_set_gradient_stops(g, grad);
      nv_set_gradient_geometry(g, grad, state->box);
      [container addSublayer:g];
      container.mask = nv_path_mask(bounds, outerPath);
      state->conicGradientLayer = g;
      [subs addObject:container];
    } else {
      CAGradientLayer *g = nv_shape_sublayer<CAGradientLayer>(bounds);
      nv_set_gradient_stops(g, grad);
      nv_set_gradient_geometry(g, grad, state->box);
      g.mask = nv_path_mask(bounds, outerPath);
      [subs addObject:g];
    }
  } else if (CGColorRef fillColor = nv_copy_fill_cgcolor(state)) {
    CAShapeLayer *fill = nv_shape_sublayer<CAShapeLayer>(bounds);
    fill.path = outerPath;
    fill.strokeColor = nil;
    fill.fillColor = fillColor;
    CGColorRelease(fillColor);
    [subs addObject:fill];
  }

  const auto &rb = state->resolvedBorders;
  const float shapeBw = rb.is_uniform_border() && rb.sides[0].visible() ? rb.sides[0].width : 0.0f;
  nv_add_inset_shadows(subs, state, bounds, shapeBw);

  if (rb.has_visible_border()) {
    if (rb.is_uniform_border()) {
      const auto &s0 = rb.sides[0];
      const auto add_band = [&](float inset, float bandW) {
        CGPathRef bp = inset == 0.0f ? CGPathRetain(outerPath)
                                     : create_box_shape_path(state->borderShapeBytes, bounds, inset);
        if (bp == nullptr) return;
        CAShapeLayer *border = nv_shape_sublayer<CAShapeLayer>(bounds);
        border.fillColor = nil;
        border.lineJoin = kCALineJoinRound;
        border.lineCap = kCALineCapRound;
        border.path = bp;
        border.strokeColor = color_from_rgba(s0.color).CGColor;
        border.lineWidth = static_cast<CGFloat>(bandW * 2.0f);
        border.mask = nv_path_mask(bounds, bp);
        CGPathRelease(bp);
        [subs addObject:border];
      };
      if (s0.style == NV_BORDER_STYLE_DOUBLE && s0.width >= nv::host::kBorderDoubleMinWidth) {
        const float band = s0.width / 3.0f;
        add_band(0.0f, band);
        add_band(s0.width - band, band);
      } else if (s0.style == NV_BORDER_STYLE_DASHED || s0.style == NV_BORDER_STYLE_DOTTED) {
        CGPathRef midPath = create_box_shape_path(state->borderShapeBytes, bounds, 0.5f * s0.width);
        CAShapeLayer *border = nv_shape_sublayer<CAShapeLayer>(bounds);
        border.fillColor = nil;
        border.lineJoin = kCALineJoinRound;
        border.strokeColor = color_from_rgba(s0.color).CGColor;
        if (midPath != nullptr) {
          border.path = midPath;
          border.lineWidth = static_cast<CGFloat>(s0.width);
          apply_border_dash_pattern(border, s0.style, s0.width);
          CGPathRelease(midPath);
        } else {
          border.path = outerPath;
          border.lineWidth = static_cast<CGFloat>(s0.width * 2.0f);
          apply_border_dash_pattern(border, s0.style, s0.width);
          border.mask = nv_path_mask(bounds, outerPath);
        }
        [subs addObject:border];
      } else if (s0.width > 0.0f) {
        add_band(0.0f, s0.width);
      }
    } else {
      CALayer *borderGroup = nv_shape_sublayer<CALayer>(bounds);
      borderGroup.masksToBounds = NO;
      NSMutableArray<CALayer *> *sideSubs = [NSMutableArray array];
      append_per_side_border_sublayers(sideSubs, state->box, rb);
      borderGroup.sublayers = sideSubs;
      borderGroup.mask = nv_path_mask(bounds, outerPath);
      [subs addObject:borderGroup];
    }
  }
  CGPathRelease(outerPath);

  if (subs.count == 0u) {
    [state removePaint];
    return;
  }
  if (state->paintHostLayer == nil) {
    state->paintHostLayer = [CALayer layer];
    state->paintHostLayer.masksToBounds = NO;
    state->paintHostLayer.actions = paint_layer_actions();
  }
  state->paintHostLayer.sublayers = subs;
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

void sync_box_paint_host(CALayer *layer) {
  if (layer == nil) return;
  NvAppliedLayerStyle *state = applied_layer_style(layer);
  if (state == nil || state->paintHostLayer == nil) return;
  CALayer *paint = state->paintHostLayer;
  CALayer *host = state->paintAsSibling ? sibling_host(layer) : nil;
  if (host != nil) {
    if (paint.superlayer != host) {
      [paint removeFromSuperlayer];
      if (layer.superlayer == host) [host insertSublayer:paint below:layer];
      else [host insertSublayer:paint atIndex:0u];
    }
    // A flipped AppKit view's own geometryFlipped changes as it attaches to a
    // flipped parent. The relative contents orientation is stable across mounting.
    const BOOL flipped = layer.contentsAreFlipped != host.contentsAreFlipped;
    if (paint.geometryFlipped != flipped) paint.geometryFlipped = flipped;
    mirror_layer_geometry(paint, layer);
#if TARGET_OS_OSX
    if (state->paintOwner != layer) {
      state->paintOwner = layer;
      paint.delegate = state;
    }
    [paint setNeedsLayout];
#else
    [state placePaintBelow:layer];
#endif
  } else {
#if TARGET_OS_OSX
    if (state->paintOwner != nil) {
      paint.delegate = nil;
      state->paintOwner = nil;
    }
#endif
    if (paint.superlayer != layer) {
      [paint removeFromSuperlayer];
      [layer insertSublayer:paint atIndex:0u];
    }
    if (paint.geometryFlipped != NO) paint.geometryFlipped = NO;
    const CGRect bounds = {layer.bounds.origin, state->box};
    if (!CGRectEqualToRect(paint.frame, bounds)) paint.frame = bounds;
    if (paint.opacity != 1.0f) paint.opacity = 1.0f;
    if (paint.hidden != NO) paint.hidden = NO;
    // Behind every child (CSS paints a box's own shadows, background, and border before children).
    constexpr CGFloat belowChildren = static_cast<CGFloat>(INT32_MIN) - 1.0;
    if (paint.zPosition != belowChildren) paint.zPosition = belowChildren;
    if (!CATransform3DEqualToTransform(paint.transform, CATransform3DIdentity)) {
      paint.transform = CATransform3DIdentity;
    }
  }
  if (state->conicGradientLayer != nil && state->backgroundGradient.has_value() &&
      state->backgroundGradient->kind == nv::host::BackgroundFill::Kind::Conic) {
    nv_sync_conic_sublayer(state->conicGradientLayer, *state->backgroundGradient, state->box);
  }
}

void apply_box_paint(CALayer *layer, NvAppliedLayerStyle *state, bool gradient_changed) {
  if (!state->borderShapeBytes.empty()) {
    nv_rebuild_box_shape_layers(state);
  } else if (state.needsGradientLayer) {
    const auto &grad = *state->backgroundGradient;
    const bool isConic = grad.kind == nv::host::BackgroundFill::Kind::Conic;
    if (isConic) {
      if (state->paintHostLayer == nil || state->conicGradientLayer == nil ||
          [state->paintHostLayer isKindOfClass:[CAGradientLayer class]]) {
        [state removePaint];
        layer.backgroundColor = nil;
        CALayer *container = nv_shape_sublayer<CALayer>({layer.bounds.origin, state->box});
        container.masksToBounds = YES;
        CAGradientLayer *g = nv_shape_sublayer<CAGradientLayer>({CGPointZero, state->box});
        [container addSublayer:g];
        state->paintHostLayer = container;
        state->conicGradientLayer = g;
        gradient_changed = true;
      }
      if (gradient_changed) nv_set_gradient_stops(state->conicGradientLayer, grad);
      nv_set_gradient_geometry(state->conicGradientLayer, grad, state->box);
      state->paintHostLayer.cornerRadius = layer.cornerRadius;
      if (@available(macOS 10.15, iOS 13.0, *)) state->paintHostLayer.cornerCurve = layer.cornerCurve;
    } else {
      if (state->paintHostLayer != nil && ![state->paintHostLayer isKindOfClass:[CAGradientLayer class]]) {
        [state removePaint];
        gradient_changed = true;
      }
      CAGradientLayer *gradient = static_cast<CAGradientLayer *>(state->paintHostLayer);
      if (gradient == nil) {
        layer.backgroundColor = nil;  // translucent stops reveal the backdrop
        gradient = nv_shape_sublayer<CAGradientLayer>({layer.bounds.origin, state->box});
        gradient.masksToBounds = YES;  // round the fill independently of overflow on the parent
        state->paintHostLayer = gradient;
        gradient_changed = true;
      }
      if (gradient_changed) nv_set_gradient_stops(gradient, grad);
      nv_set_gradient_geometry(gradient, grad, state->box);
      gradient.cornerRadius = layer.cornerRadius;
      if (@available(macOS 10.15, iOS 13.0, *)) gradient.cornerCurve = layer.cornerCurve;
    }
  } else {
    [state removePaint];
    CGColorRef col = nv_copy_fill_cgcolor(state);
    layer.backgroundColor = col;
    CGColorRelease(col);
    return;
  }
  if (state->paintAsSibling) apply_clip_path_mask(state->paintHostLayer, state->clipPathBytes, state->box);
  sync_box_paint_host(layer);
}

void sync_box_paint(CALayer *layer, CGSize box) {
  NvAppliedLayerStyle *state = applied_layer_style(layer);
  if (state == nil || (state->paintHostLayer == nil && state->borderShapeBytes.empty())) return;
  if (!CGSizeEqualToSize(state->box, box)) {
    state->box = box;
    apply_box_paint(layer, state, false);
  } else if (state->paintHostLayer != nil && !state->paintAsSibling &&
             !CGPointEqualToPoint(state->paintHostLayer.frame.origin, layer.bounds.origin)) {
    state->paintHostLayer.frame = {layer.bounds.origin, box};  // follow the UIScrollView viewport
  }
}

bool configure_box_shape_outline_layer(CAShapeLayer *outline, const NodeStyle &style, CGSize box) {
  if (outline == nil || style.border_shape_bytes.size() < 4u || !(style.outline_width > 0.0f) ||
      !std::isfinite(style.outline_width) || (style.outline_rgba >> 24u) == 0u ||
      style.outline_style == NV_BORDER_STYLE_NONE) {
    return false;
  }
  const float off = std::isfinite(style.outline_offset) ? style.outline_offset : 0.0f;
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  if (style.outline_style == NV_BORDER_STYLE_DASHED || style.outline_style == NV_BORDER_STYLE_DOTTED) {
    const float mid = off + 0.5f * style.outline_width;
    CGPathRef midPath = create_box_shape_path(style.border_shape_bytes, bounds, -mid);
    if (midPath == nullptr) return false;
    outline.path = midPath;
    outline.fillColor = nil;
    outline.strokeColor = color_from_rgba(style.outline_rgba).CGColor;
    outline.lineWidth = static_cast<CGFloat>(style.outline_width);
    outline.lineJoin = kCALineJoinRound;
    apply_border_dash_pattern(outline, style.outline_style, style.outline_width);
    CGPathRelease(midPath);
    return true;
  }
  if (style.outline_style == NV_BORDER_STYLE_DOUBLE && style.outline_width >= nv::host::kBorderDoubleMinWidth) {
    const float band = style.outline_width / 3.0f;
    CGMutablePathRef dp = CGPathCreateMutable();
    for (float o : {off, off + style.outline_width - band}) {
      if (CGPathRef sp = create_box_shape_path(style.border_shape_bytes, bounds, -(o + 0.5f * band))) {
        CGPathAddPath(dp, nullptr, sp);
        CGPathRelease(sp);
      }
    }
    if (CGPathIsEmpty(dp)) { CGPathRelease(dp); return false; }
    outline.path = dp;
    outline.fillColor = nil;
    outline.strokeColor = color_from_rgba(style.outline_rgba).CGColor;
    outline.lineWidth = static_cast<CGFloat>(band);
    outline.lineJoin = kCALineJoinRound;
    outline.lineDashPattern = nil;
    CGPathRelease(dp);
    return true;
  }
  const float outerInset = -(off + style.outline_width);
  if (!std::isfinite(outerInset)) return false;
  CGPathRef outerPath = create_box_shape_path(style.border_shape_bytes, bounds, outerInset);
  if (outerPath == nullptr) return false;
  outline.lineDashPattern = nil;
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

}  // namespace nv::apple
