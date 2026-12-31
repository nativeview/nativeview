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
      @"lineJoin": none, @"lineCap": none, @"lineDashPattern": none, @"fillRule": none, @"position": none,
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
  const float sigma = s.blur_radius * nv::host::kBoxShadowSigmaPerBlur;
  return static_cast<CGFloat>(3.0f * sigma + std::fabs(s.spread_radius) + std::fabs(s.offset_x) +
                              std::fabs(s.offset_y) + 2.0f);
}

void nv_apply_shadow_props(CALayer *l, const nv::host::BoxShadow &s, bool opaque_color) {
  l.shadowColor = color_from_rgba(opaque_color ? (s.color | 0xFF000000u) : s.color).CGColor;
  l.shadowOpacity = 1.0f;
  l.shadowRadius = static_cast<CGFloat>(s.blur_radius * nv::host::kBoxShadowSigmaPerBlur);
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

CGPathRef nv_create_box_path(NvAppliedLayerStyle *state, CGRect bounds, float inset) {
  if (!state->borderShapeBytes.empty()) {
    return create_box_shape_path(state->borderShapeBytes, bounds, inset);
  }
  const CGRect r = CGRectInset(bounds, static_cast<CGFloat>(inset), static_cast<CGFloat>(inset));
  if (!(r.size.width > 0.0) || !(r.size.height > 0.0)) return nullptr;
  const CGFloat baseR = std::fmax(0.0, std::fmin(static_cast<CGFloat>(state->borderRadius),
                                                 std::fmin(bounds.size.width, bounds.size.height) * 0.5));
  const CGFloat rad = baseR > 0.0
      ? std::clamp(baseR - static_cast<CGFloat>(inset), 0.0, std::fmin(r.size.width, r.size.height) * 0.5)
      : 0.0;
  return create_rrect_path(r, rad, state->cornerCurve);
}

void nv_add_outer_shadows(NSMutableArray<CALayer *> *subs, NvAppliedLayerStyle *state, CGRect bounds,
                          CGPathRef outerPath) {
  for (auto it = state->boxShadows.rbegin(); it != state->boxShadows.rend(); ++it) {
    const nv::host::BoxShadow &s = *it;
    if (s.inset || (s.color >> 24u) == 0u) continue;
    CGPathRef sPath = s.spread_radius != 0.0f ? nv_create_box_path(state, bounds, -s.spread_radius)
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
    const uint32_t alpha = (s.color >> 24u) & 0xFFu;
    if (!s.inset || alpha == 0u) continue;
    if (padding == nullptr) {
      padding = nv_create_box_path(state, bounds, bw);
      if (padding == nullptr) return;  // border collapsed the padding box: nothing to shade
    }
    // Translate the spread-shrunk hole by `(offset_x, offset_y)` so both the spread band and the
    // Gaussian blur shift together; fill and shadow with full-alpha geometry, then scale by the
    // shadow color alpha so translucent inset shadows never double-compound at the spread rim.
    CGPathRef rawHole = nv_create_box_path(state, bounds, bw + s.spread_radius);
    CGPathRef hole = rawHole;
    if (rawHole != nullptr && (s.offset_x != 0.0f || s.offset_y != 0.0f)) {
      const CGAffineTransform tx = CGAffineTransformMakeTranslation(s.offset_x, s.offset_y);
      hole = CGPathCreateCopyByTransformingPath(rawHole, &tx);
      CGPathRelease(rawHole);
    }
    CGPathRef frame = nv_create_surround_path(bounds, nv_shadow_margin(s), hole);
    if (hole != nullptr) CGPathRelease(hole);
    const uint32_t opaqueColor = s.color | 0xFF000000u;
    CGColorRef cgOpaque = color_from_rgba(opaqueColor).CGColor;
    CAShapeLayer *il = nv_shape_sublayer<CAShapeLayer>(bounds);
    il.path = frame;
    il.fillRule = kCAFillRuleEvenOdd;
    il.fillColor = cgOpaque;
    if (s.blur_radius > 0.0f) {
      il.shadowColor = cgOpaque;
      il.shadowOpacity = 1.0f;
      il.shadowRadius = static_cast<CGFloat>(s.blur_radius * nv::host::kBoxShadowSigmaPerBlur);
      il.shadowOffset = CGSizeZero;
    } else {
      il.shadowOpacity = 0.0f;
    }
    CGPathRelease(frame);
    const bool padEvenOdd = !nv::host::box_shape_is_nonzero(state->borderShapeBytes);
    if (alpha < 255u) {
      CALayer *wrap = nv_shape_sublayer<CALayer>(bounds);
      wrap.allowsGroupOpacity = YES;
      wrap.opacity = static_cast<float>(alpha) / 255.0f;
      wrap.mask = nv_path_mask(bounds, padding, padEvenOdd);
      [wrap addSublayer:il];
      [subs addObject:wrap];
    } else {
      il.mask = nv_path_mask(bounds, padding, padEvenOdd);
      [subs addObject:il];
    }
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

void nv_rebuild_box_paint_layers(NvAppliedLayerStyle *state) {
  const CGRect bounds = CGRectMake(0.0, 0.0, state->box.width, state->box.height);
  const bool hasShape = !state->borderShapeBytes.empty();
  const bool shapeEvenOdd = hasShape && !nv::host::box_shape_is_nonzero(state->borderShapeBytes);
  CGPathRef outerPath = nv_create_box_path(state, bounds, 0.0f);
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
      container.mask = nv_path_mask(bounds, outerPath, shapeEvenOdd);
      state->conicGradientLayer = g;
      [subs addObject:container];
    } else {
      CAGradientLayer *g = nv_shape_sublayer<CAGradientLayer>(bounds);
      nv_set_gradient_stops(g, grad);
      nv_set_gradient_geometry(g, grad, state->box);
      g.mask = nv_path_mask(bounds, outerPath, shapeEvenOdd);
      [subs addObject:g];
    }
  } else if (CGColorRef fillColor = nv_copy_fill_cgcolor(state)) {
    CAShapeLayer *fill = nv_shape_sublayer<CAShapeLayer>(bounds);
    fill.path = outerPath;
    fill.fillRule = shapeEvenOdd ? kCAFillRuleEvenOdd : kCAFillRuleNonZero;
    fill.strokeColor = nil;
    fill.fillColor = fillColor;
    CGColorRelease(fillColor);
    [subs addObject:fill];
  }

  const auto &rb = state->resolvedBorders;
  nv_add_inset_shadows(subs, state, bounds, rb.uniform_width());
  if (hasShape) {
    if (CALayer *stripe = make_edge_stripe_layer(state, state->box, outerPath, shapeEvenOdd)) {
      [subs addObject:stripe];
    }
  }

  if (hasShape && rb.has_visible_border()) {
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
        border.mask = nv_path_mask(bounds, bp, shapeEvenOdd);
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
          apply_border_dash_pattern(border, s0.style, s0.width, cgpath_perimeter(midPath), rb.has_dash, rb.dash);
          CGPathRelease(midPath);
        } else {
          border.path = outerPath;
          border.lineWidth = static_cast<CGFloat>(s0.width * 2.0f);
          apply_border_dash_pattern(border, s0.style, s0.width, cgpath_perimeter(outerPath), rb.has_dash, rb.dash);
          border.mask = nv_path_mask(bounds, outerPath, shapeEvenOdd);
        }
        [subs addObject:border];
      } else if (s0.width > 0.0f) {
        add_band(0.0f, s0.width);
      }
    } else {
      CALayer *borderGroup = nv_shape_sublayer<CALayer>(bounds);
      borderGroup.masksToBounds = NO;
      NSMutableArray<CALayer *> *sideSubs = [NSMutableArray array];
      append_per_side_border_sublayers(sideSubs, state, state->box, outerPath, shapeEvenOdd);
      borderGroup.sublayers = sideSubs;
      borderGroup.mask = nv_path_mask(bounds, outerPath, shapeEvenOdd);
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
  const BOOL flippedBefore = paint.contentsAreFlipped;
  CALayer *host = state->paintAsSibling ? sibling_host(layer) : nil;
  if (host != nil) {
    if (paint.superlayer != host) {
      [paint removeFromSuperlayer];
      if (layer.superlayer == host) [host insertSublayer:paint below:layer];
      else [host insertSublayer:paint atIndex:0u];
    }
    mirror_layer_geometry(paint, layer);
    sync_y_down_geometry(paint, host);
    if (paint.contentsAreFlipped != flippedBefore && (!state->clipPathBytes.empty() || !state->maskImageBytes.empty())) {
      clear_layer_masks(paint);
      apply_clip_path_mask(paint, state->clipPathBytes, state->box);
      apply_mask_image_mask(paint, state->maskImageBytes, state->box);
    }
#if TARGET_OS_OSX
    state->paintOwner = layer;
    if (paint.delegate != state) paint.delegate = state;
    [paint setNeedsLayout];
#else
    [state placePaintBelow:layer];
#endif
  } else {
#if TARGET_OS_OSX
    if (paint.delegate == state) paint.delegate = nil;
    [state clearPaintOwnerIfUnused];
#endif
    if (paint.superlayer != layer) {
      [paint removeFromSuperlayer];
      [layer insertSublayer:paint atIndex:0u];
    }
    sync_y_down_geometry(paint, layer);
    const CGRect bounds = {layer.bounds.origin, state->box};
    if (!CGRectEqualToRect(paint.frame, bounds)) paint.frame = bounds;
    if (paint.opacity != 1.0f) paint.opacity = 1.0f;
    if (paint.hidden != NO) paint.hidden = NO;
    // Behind customBorders (-1.0) and managed children (0.0), above backdropLayer (-3.0).
    constexpr CGFloat belowChildren = -2.0;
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
  if (!state->borderShapeBytes.empty() || !state->boxShadows.empty()) {
    layer.backgroundColor = nil;
    nv_rebuild_box_paint_layers(state);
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
  sync_box_paint_host(layer);
  if (state->paintAsSibling && state->paintHostLayer != nil) {
    apply_clip_path_mask(state->paintHostLayer, state->clipPathBytes, state->box);
    apply_mask_image_mask(state->paintHostLayer, state->maskImageBytes, state->box);
  } else if (state->paintHostLayer != nil) {
    clear_layer_masks(state->paintHostLayer);
  }
}

void sync_box_paint(CALayer *layer, CGSize box) {
  NvAppliedLayerStyle *state = applied_layer_style(layer);
  if (state == nil) return;
  const bool painted = state->paintHostLayer != nil || !state->borderShapeBytes.empty() || !state->boxShadows.empty();
  if (!CGSizeEqualToSize(state->box, box)) {
    state->box = box;
    if (painted) apply_box_paint(layer, state, false);
    // Every edge drawn as a path belongs to one size of the box.
    apply_custom_borders_layer(layer, state, box);
    apply_focus_ring_layer(layer, state, box);
    apply_outline_layer(layer, state, box);
  } else if (state->paintHostLayer != nil && !state->paintAsSibling &&
             !CGPointEqualToPoint(state->paintHostLayer.frame.origin, layer.bounds.origin)) {
    state->paintHostLayer.frame = {layer.bounds.origin, box};  // follow the UIScrollView viewport
  }
  if (painted) refresh_uikit_ci_overlay(layer, box);
}

bool configure_box_shape_outline_layer(CAShapeLayer *outline, NvAppliedLayerStyle *state, CGSize box) {
  if (outline == nil || state->borderShapeBytes.size() < 4u || !(state->outlineWidth > 0.0f) ||
      !std::isfinite(state->outlineWidth) || (state->outlineRgba >> 24u) == 0u ||
      state->outlineStyle == NV_BORDER_STYLE_NONE) {
    return false;
  }
  const float off = std::isfinite(state->outlineOffset) ? state->outlineOffset : 0.0f;
  const CGRect bounds = CGRectMake(0.0, 0.0, box.width, box.height);
  if (state->outlineStyle == NV_BORDER_STYLE_DASHED || state->outlineStyle == NV_BORDER_STYLE_DOTTED) {
    const float mid = off + 0.5f * state->outlineWidth;
    CGPathRef midPath = create_box_shape_path(state->borderShapeBytes, bounds, -mid);
    if (midPath == nullptr) return false;
    outline.path = midPath;
    outline.fillColor = nil;
    outline.strokeColor = color_from_rgba(state->outlineRgba).CGColor;
    outline.lineWidth = static_cast<CGFloat>(state->outlineWidth);
    outline.lineJoin = kCALineJoinRound;
    apply_border_dash_pattern(outline, state->outlineStyle, state->outlineWidth, cgpath_perimeter(midPath));
    CGPathRelease(midPath);
    return true;
  }
  if (state->outlineStyle == NV_BORDER_STYLE_DOUBLE && state->outlineWidth >= nv::host::kBorderDoubleMinWidth) {
    const float band = state->outlineWidth / 3.0f;
    CGMutablePathRef dp = CGPathCreateMutable();
    for (float o : {off, off + state->outlineWidth - band}) {
      if (CGPathRef sp = create_box_shape_path(state->borderShapeBytes, bounds, -(o + 0.5f * band))) {
        CGPathAddPath(dp, nullptr, sp);
        CGPathRelease(sp);
      }
    }
    if (CGPathIsEmpty(dp)) { CGPathRelease(dp); return false; }
    outline.path = dp;
    outline.fillColor = nil;
    outline.strokeColor = color_from_rgba(state->outlineRgba).CGColor;
    outline.lineWidth = static_cast<CGFloat>(band);
    outline.lineJoin = kCALineJoinRound;
    outline.lineDashPattern = nil;
    CGPathRelease(dp);
    return true;
  }
  const float outerInset = -(off + state->outlineWidth);
  if (!std::isfinite(outerInset)) return false;
  CGPathRef outerPath = create_box_shape_path(state->borderShapeBytes, bounds, outerInset);
  if (outerPath == nullptr) return false;
  outline.lineDashPattern = nil;
  if (nv::host::box_shape_offsets_exactly(state->borderShapeBytes)) {  // exact offsets -> EvenOdd ring
    CGPathRef innerPath = create_box_shape_path(state->borderShapeBytes, bounds, -off);
    CGMutablePathRef ring = CGPathCreateMutable();
    CGPathAddPath(ring, nullptr, outerPath);
    if (innerPath != nullptr) {
      CGPathAddPath(ring, nullptr, innerPath);
      CGPathRelease(innerPath);
    }
    outline.path = ring;
    outline.fillRule = kCAFillRuleEvenOdd;
    outline.fillColor = color_from_rgba(state->outlineRgba).CGColor;
    outline.strokeColor = nil;
    outline.lineWidth = 0.0;
    CGPathRelease(ring);
  } else {  // `BoxShape::Path` ignores insets: stroke the authored path instead.
    outline.path = outerPath;
    outline.fillColor = nil;
    outline.strokeColor = color_from_rgba(state->outlineRgba).CGColor;
    outline.lineWidth = static_cast<CGFloat>(state->outlineWidth);
    outline.lineJoin = kCALineJoinRound;
  }
  CGPathRelease(outerPath);
  return true;
}

}  // namespace nv::apple
