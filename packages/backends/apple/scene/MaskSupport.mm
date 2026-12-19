// Core Animation layer path, clip-path (`CAShapeLayer`, EvenOdd `nv.res.box_shape`), scroll fading-edge
// (`CAGradientLayer`) mask composition, and hit-test containment, split out of `Support.mm`.
#import <nv/apple/component_view_base.h>
#import "LayerStyle.h"
#import <nv/apple/support.h>

#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

@interface NvLayerMaskState : NSObject {
 @public
  std::vector<uint8_t> clipPathBytes;
  CGSize clipBox;
  std::vector<uint8_t> borderShapeBytes;
  bool borderShapeClips;
  float borderShapeInset;
  CGSize borderShapeBox;
  CGPoint fadeOffset;
  CGSize fadeViewport;
  bool hasFade;
  CAShapeLayer *clipLayer;
  CAShapeLayer *borderShapeMaskLayer;
  CAGradientLayer *fadePrimary;
  CAGradientLayer *fadeSecondary;
}
@end

@implementation NvLayerMaskState
@end

namespace nv::apple {

namespace {

char kNvLayerMaskStateKey;
NSString *const kNvClipPathMaskName = @"nv.clip_path";
NSString *const kNvBorderShapeMaskName = @"nv.box_shape.mask";
NSString *const kNvFadingEdgeMaskName = @"nv.fading_edge";

NSDictionary<NSString *, id<CAAction>> *nv_mask_no_actions() {
  static NSDictionary<NSString *, id<CAAction>> *actions = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    id<CAAction> none = static_cast<id<CAAction>>(NSNull.null);
    actions = @{
      @"path": none, @"fillRule": none, @"position": none, @"bounds": none, @"frame": none,
      @"hidden": none, @"opacity": none, @"mask": none, @"colors": none, @"locations": none,
      @"startPoint": none, @"endPoint": none,
    };
  });
  return actions;
}

NvLayerMaskState *nv_mask_state(CALayer *layer, bool create) {
  NvLayerMaskState *state = static_cast<NvLayerMaskState *>(objc_getAssociatedObject(layer, &kNvLayerMaskStateKey));
  if (state == nil && create) {
    state = [[NvLayerMaskState alloc] init];
    objc_setAssociatedObject(layer, &kNvLayerMaskStateKey, state, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  return state;
}

void nv_reconcile_layer_mask(CALayer *layer, NvLayerMaskState *state) {
  if (layer == nil || state == nil) return;
  const bool hasClip = nv::host::box_shape_active(state->clipPathBytes);
  const bool hasBorderMask = state->borderShapeClips && !state->borderShapeBytes.empty();
  const bool hasFade = state->hasFade && state->fadePrimary != nil;
  if (!hasClip && !hasBorderMask && !hasFade) {
    if ([layer.mask.name isEqualToString:kNvClipPathMaskName] ||
        [layer.mask.name isEqualToString:kNvBorderShapeMaskName] ||
        [layer.mask.name isEqualToString:kNvFadingEdgeMaskName]) {
      layer.mask = nil;
    }
    return;
  }
  CALayer *chain = nil;
  auto push_mask = [&](CALayer *m) {
    m.mask = chain;
    chain = m;
  };
  if (hasFade) {
    const BOOL isInner = hasClip || hasBorderMask;
    state->fadePrimary.frame =
        isInner ? CGRectMake(0.0, 0.0, state->fadeViewport.width, state->fadeViewport.height)
                : CGRectMake(state->fadeOffset.x, state->fadeOffset.y, state->fadeViewport.width, state->fadeViewport.height);
    state->fadePrimary.mask = state->fadeSecondary;
    chain = state->fadePrimary;
  }
  if (hasClip) {
    if (state->clipLayer == nil) {
      state->clipLayer = [CAShapeLayer layer];
      state->clipLayer.name = kNvClipPathMaskName;
      state->clipLayer.actions = nv_mask_no_actions();
    }
    state->clipLayer.fillRule = kCAFillRuleEvenOdd;
    state->clipLayer.frame =
        hasBorderMask ? CGRectMake(0.0, 0.0, state->clipBox.width, state->clipBox.height)
                      : CGRectMake(state->fadeOffset.x, state->fadeOffset.y, state->clipBox.width, state->clipBox.height);
    CGPathRef p = create_box_shape_path(state->clipPathBytes,
                                        CGRectMake(0.0, 0.0, state->clipBox.width, state->clipBox.height), 0.0f);
    state->clipLayer.path = p;
    if (p != nullptr) CGPathRelease(p);
    push_mask(state->clipLayer);
  }
  if (hasBorderMask) {
    if (state->borderShapeMaskLayer == nil) {
      state->borderShapeMaskLayer = [CAShapeLayer layer];
      state->borderShapeMaskLayer.name = kNvBorderShapeMaskName;
      state->borderShapeMaskLayer.actions = nv_mask_no_actions();
    }
    state->borderShapeMaskLayer.frame =
        CGRectMake(state->fadeOffset.x, state->fadeOffset.y, state->borderShapeBox.width, state->borderShapeBox.height);
    CGPathRef p = create_box_shape_path(
        state->borderShapeBytes, CGRectMake(0.0, 0.0, state->borderShapeBox.width, state->borderShapeBox.height),
        state->borderShapeInset);
    state->borderShapeMaskLayer.path = p;
    if (p != nullptr) CGPathRelease(p);
    push_mask(state->borderShapeMaskLayer);
  }
  if (layer.mask != chain) layer.mask = chain;
}

}  // namespace

CGPathRef create_rrect_path(CGRect r, CGFloat radius, uint8_t curve) {
  if (radius <= 0.0) return CGPathCreateWithRect(r, nullptr);
  if (curve != NV_CORNER_CURVE_CONTINUOUS) return CGPathCreateWithRoundedRect(r, radius, radius, nullptr);
  CGMutablePathRef path = CGPathCreateMutable();
  nv::host::emit_continuous_rrect(
      static_cast<float>(r.origin.x), static_cast<float>(r.origin.y),
      static_cast<float>(r.size.width), static_cast<float>(r.size.height), static_cast<float>(radius),
      [&](float x, float y) { CGPathMoveToPoint(path, nullptr, x, y); },
      [&](float x, float y) { CGPathAddLineToPoint(path, nullptr, x, y); },
      [&](float c1x, float c1y, float c2x, float c2y, float x, float y) {
        CGPathAddCurveToPoint(path, nullptr, c1x, c1y, c2x, c2y, x, y);
      },
      [&]() { CGPathCloseSubpath(path); });
  return path;
}

void clear_layer_masks(CALayer *layer) {
  if (layer == nil) return;
  if (objc_getAssociatedObject(layer, &kNvLayerMaskStateKey) != nil) {
    objc_setAssociatedObject(layer, &kNvLayerMaskStateKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  if (layer.mask != nil) layer.mask = nil;
}

void apply_clip_path_mask(CALayer *layer, std::span<const uint8_t> clip, CGSize box) {
  if (layer == nil) return;
  const bool active = nv::host::box_shape_active(clip);
  if ([layer.delegate isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)layer.delegate).nvHasClipPath = active ? YES : NO;
  }
  NvLayerMaskState *state = nv_mask_state(layer, active);
  if (state == nil) return;
  if (!std::ranges::equal(state->clipPathBytes, clip)) {
    state->clipPathBytes.assign(clip.begin(), clip.end());
  }
  state->clipBox = box;
  nv_reconcile_layer_mask(layer, state);
}

void apply_box_shape_mask(CALayer *layer, std::span<const uint8_t> bytes, bool clips_children, float border_width,
                          CGSize box) {
  if (layer == nil) return;
  const bool active = !bytes.empty();
  if ([layer.delegate isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)layer.delegate).nvHasBoxShape = active ? YES : NO;
  }
  NvLayerMaskState *state = nv_mask_state(layer, active);
  if (state == nil) return;
  if (!std::ranges::equal(state->borderShapeBytes, bytes)) {
    state->borderShapeBytes.assign(bytes.begin(), bytes.end());
  }
  state->borderShapeClips = active && clips_children;
  state->borderShapeInset = std::isfinite(border_width) ? std::max(0.0f, border_width) : 0.0f;
  state->borderShapeBox = box;
  nv_reconcile_layer_mask(layer, state);
}

void sync_clip_path_mask(CALayer *layer, CGSize box) {
  if (layer == nil) return;
  NvLayerMaskState *state = nv_mask_state(layer, false);
  if (state == nil) return;
  bool dirty = false;
  if (nv::host::box_shape_active(state->clipPathBytes)) {
    state->clipBox = box;
    dirty = true;
  }
  if (state->borderShapeClips && !state->borderShapeBytes.empty()) {
    state->borderShapeBox = box;
    dirty = true;
  }
  if (dirty) nv_reconcile_layer_mask(layer, state);
}

void apply_scroll_fading_edge_mask(CALayer *layer, uint8_t axes, float length, CGSize viewport, CGPoint offset,
                                   CGSize content) {
  if (layer == nil) return;
  const bool allowX = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool allowY = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
  const nv::host::ScrollFadingStops stops = nv::host::resolve_scroll_fading_stops(
      static_cast<float>(offset.x), static_cast<float>(offset.y),
      static_cast<float>(content.width), static_cast<float>(content.height),
      static_cast<float>(viewport.width), static_cast<float>(viewport.height), length, allowX, allowY);
  const bool anyFade = stops.x.has_value() || stops.y.has_value();
  NvLayerMaskState *state = nv_mask_state(layer, anyFade);
  if (state == nil) return;
  state->fadeOffset = offset;
  state->fadeViewport = viewport;
  state->hasFade = anyFade;
  if (!anyFade) {
    state->fadeSecondary = nil;
    nv_reconcile_layer_mask(layer, state);
    return;
  }
  CGColorRef clear = color_from_rgba(0u).CGColor, opaque = color_from_rgba(0xFF000000u).CGColor;
  auto cfg = [&](CAGradientLayer *g, const nv::host::FadingEdgeStops &st, bool horiz) {
    g.name = kNvFadingEdgeMaskName;
    g.actions = nv_mask_no_actions();
    g.startPoint = CGPointZero;
    g.endPoint = horiz ? CGPointMake(1.0, 0.0) : CGPointMake(0.0, 1.0);
    g.locations = @[ @(st.positions[0]), @(st.positions[1]), @(st.positions[2]), @(st.positions[3]) ];
    g.colors = @[
      (__bridge id)(st.alphas[0] > 0.5f ? opaque : clear),
      (__bridge id)opaque,
      (__bridge id)opaque,
      (__bridge id)(st.alphas[3] > 0.5f ? opaque : clear),
    ];
  };
  if (state->fadePrimary == nil) state->fadePrimary = [CAGradientLayer layer];
  if (stops.y) {
    cfg(state->fadePrimary, *stops.y, false);
    if (stops.x) {
      if (state->fadeSecondary == nil) state->fadeSecondary = [CAGradientLayer layer];
      cfg(state->fadeSecondary, *stops.x, true);
      state->fadeSecondary.frame = CGRectMake(0.0, 0.0, viewport.width, viewport.height);
    } else {
      state->fadeSecondary = nil;
    }
  } else {
    cfg(state->fadePrimary, *stops.x, true);
    state->fadeSecondary = nil;
  }
  nv_reconcile_layer_mask(layer, state);
}

bool clip_path_contains_point(CALayer *layer, CGPoint localPoint, CGSize box) noexcept {
  if (layer == nil) return true;
  NvLayerMaskState *state = nv_mask_state(layer, false);
  if (state == nil || !nv::host::box_shape_active(state->clipPathBytes)) return true;
  return nv::host::box_shape_contains_point(state->clipPathBytes, static_cast<float>(localPoint.x),
                                            static_cast<float>(localPoint.y), static_cast<float>(box.width),
                                            static_cast<float>(box.height));
}

bool box_shape_contains_point(CALayer *layer, CGPoint localPoint, CGSize box) noexcept {
  if (layer == nil) return true;
  NvLayerMaskState *state = nv_mask_state(layer, false);
  if (state == nil || state->borderShapeBytes.empty()) return true;
  return nv::host::box_shape_contains_point(
      state->borderShapeBytes.data(), static_cast<uint32_t>(state->borderShapeBytes.size()),
      static_cast<float>(localPoint.x), static_cast<float>(localPoint.y),
      static_cast<float>(box.width), static_cast<float>(box.height));
}

}  // namespace nv::apple
