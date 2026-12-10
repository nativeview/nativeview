// Core Animation `Visual::border_shape` (`nv.res.box_shape`) geometry, fill, concave-safe inner
// border (`CAShapeLayer` stroke at `2 * borderWidth` masked to outer path), and unmasked shadow
// sibling split so `CALayer.mask` never clips outer `box-shadow`.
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
  uint32_t borderRgba;
  float borderWidth;
  std::vector<nv::host::BoxShadow> boxShadows;
  bool hasActiveMask;
  CAShapeLayer *fillLayer;
  CAShapeLayer *borderLayer;
  CAShapeLayer *borderMaskLayer;
  CALayer *shadowHostLayer;
}
@end

@implementation NvBoxShapeLayerState
@end

namespace nv::apple {

namespace {

char kNvBoxShapeLayerStateKey;
NSString *const kNvBoxShapeFillName = @"nv.box_shape.fill";
NSString *const kNvBoxShapeBorderName = @"nv.box_shape.border";
NSString *const kNvBoxShapeShadowSublayerName = @"nv.box_shape.shadow";
NSString *const kNvBoxShapeShadowSiblingName = @"nv.box_shape.shadow.sibling";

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

void nv_rebuild_box_shape_layers(CALayer *layer, NvBoxShapeLayerState *state) {
  if (layer == nil || state == nil) return;
  const CGRect bounds = CGRectMake(0.0, 0.0, state->box.width, state->box.height);
  CGPathRef outerPath = create_box_shape_path(state->bytes, bounds, 0.0f);
  if (outerPath == nullptr) {
    [state->fillLayer removeFromSuperlayer];
    state->fillLayer = nil;
    [state->borderLayer removeFromSuperlayer];
    state->borderLayer = nil;
    state->borderMaskLayer = nil;
    [state->shadowHostLayer removeFromSuperlayer];
    state->shadowHostLayer = nil;
    return;
  }

  // 1. Background fill `CAShapeLayer` behind child sublayers.
  CGColorRef fillColor = nv_copy_fill_cgcolor(state->backgroundRgba, state->backgroundWideColor);
  if (fillColor != nullptr) {
    if (state->fillLayer == nil) {
      state->fillLayer = [CAShapeLayer layer];
      state->fillLayer.name = kNvBoxShapeFillName;
      state->fillLayer.strokeColor = nil;
      state->fillLayer.actions = nv_shape_no_actions();
      state->fillLayer.zPosition = -1.0;
    }
    state->fillLayer.frame = bounds;
    state->fillLayer.path = outerPath;
    state->fillLayer.fillColor = fillColor;
    CGColorRelease(fillColor);
    if (state->fillLayer.superlayer != layer) {
      [state->fillLayer removeFromSuperlayer];
      [layer insertSublayer:state->fillLayer atIndex:0u];
    }
  } else if (state->fillLayer != nil) {
    [state->fillLayer removeFromSuperlayer];
    state->fillLayer = nil;
  }

  // 2. Concave-safe CSS border-box inner border: stroke `outerPath` at `2 * borderWidth` with
  //    `kCALineJoinRound` and mask the stroke layer to `outerPath`.
  const bool borderVisible = (state->borderRgba >> 24u) != 0u && state->borderWidth > 0.0f;
  if (borderVisible) {
    if (state->borderLayer == nil) {
      state->borderLayer = [CAShapeLayer layer];
      state->borderLayer.name = kNvBoxShapeBorderName;
      state->borderLayer.fillColor = nil;
      state->borderLayer.lineJoin = kCALineJoinRound;
      state->borderLayer.lineCap = kCALineCapRound;
      state->borderLayer.zPosition = 9999.0;
      state->borderLayer.actions = nv_shape_no_actions();
    }
    if (state->borderMaskLayer == nil) {
      state->borderMaskLayer = [CAShapeLayer layer];
      state->borderMaskLayer.fillColor = color_from_rgba(0xFF000000u).CGColor;
      state->borderMaskLayer.actions = nv_shape_no_actions();
    }
    state->borderMaskLayer.frame = bounds;
    state->borderMaskLayer.path = outerPath;
    state->borderLayer.frame = bounds;
    state->borderLayer.path = outerPath;
    state->borderLayer.strokeColor = color_from_rgba(state->borderRgba).CGColor;
    state->borderLayer.lineWidth = static_cast<CGFloat>(state->borderWidth * 2.0f);
    if (state->borderLayer.mask != state->borderMaskLayer) {
      state->borderLayer.mask = state->borderMaskLayer;
    }
    if (state->borderLayer.superlayer != layer) {
      [state->borderLayer removeFromSuperlayer];
      [layer addSublayer:state->borderLayer];
    }
  } else if (state->borderLayer != nil) {
    [state->borderLayer removeFromSuperlayer];
    state->borderLayer = nil;
    state->borderMaskLayer = nil;
  }

  // 3. Outer `box-shadow` layers: when `layer` carries an active `CALayer.mask`, attach the shadow
  //    host as an unmasked sibling directly below `layer` in `layer.superlayer` so `layer.mask`
  //    never clips the drop shadow.
  bool hasOuterShadow = false;
  for (const nv::host::BoxShadow &s : state->boxShadows) {
    if (!s.inset && (s.color >> 24u) != 0u) {
      hasOuterShadow = true;
      break;
    }
  }
  if (hasOuterShadow) {
    if (state->shadowHostLayer == nil) {
      state->shadowHostLayer = [CALayer layer];
      state->shadowHostLayer.masksToBounds = NO;
      state->shadowHostLayer.actions = nv_shape_no_actions();
    }
    state->shadowHostLayer.name =
        state->hasActiveMask ? kNvBoxShapeShadowSiblingName : kNvBoxShapeShadowSublayerName;
    NSMutableArray<CALayer *> *shadowSubs = [NSMutableArray array];
    for (auto it = state->boxShadows.rbegin(); it != state->boxShadows.rend(); ++it) {
      const nv::host::BoxShadow &s = *it;
      if (s.inset || (s.color >> 24u) == 0u) continue;
      CGPathRef sPath = s.spread_radius != 0.0f
                            ? create_box_shape_path(state->bytes, bounds, -s.spread_radius)
                            : CGPathRetain(outerPath);
      if (sPath == nullptr) continue;
      CALayer *sl = [CALayer layer];
      sl.frame = bounds;
      sl.masksToBounds = NO;
      sl.actions = nv_shape_no_actions();
      sl.shadowPath = sPath;
      CGPathRelease(sPath);
      sl.shadowColor = color_from_rgba(s.color).CGColor;
      sl.shadowOpacity = 1.0f;
      sl.shadowRadius = static_cast<CGFloat>(std::max(0.0f, s.blur_radius) * nv::host::kBoxShadowSigmaPerBlur);
      sl.shadowOffset = CGSizeMake(static_cast<CGFloat>(s.offset_x), static_cast<CGFloat>(s.offset_y));
      [shadowSubs addObject:sl];
    }
    state->shadowHostLayer.sublayers = shadowSubs;
    sync_box_shape_layer_host(layer);
  } else if (state->shadowHostLayer != nil) {
    [state->shadowHostLayer removeFromSuperlayer];
    state->shadowHostLayer = nil;
  }

  CGPathRelease(outerPath);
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
  if (state == nil || state->shadowHostLayer == nil) return;
  CALayer *shadow = state->shadowHostLayer;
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
  const BOOL wantSibling = [shadow.name isEqualToString:kNvBoxShapeShadowSiblingName] && host != nil;
  if (wantSibling) {
    if (shadow.superlayer != host) {
      [shadow removeFromSuperlayer];
      if (layer.superlayer == host) [host insertSublayer:shadow below:layer];
      else [host insertSublayer:shadow atIndex:0u];
    } else if (layer.superlayer == host) {
      NSArray<CALayer *> *subs = host.sublayers;
      const NSUInteger li = [subs indexOfObjectIdenticalTo:layer];
      const NSUInteger si = [subs indexOfObjectIdenticalTo:shadow];
      if (li != NSNotFound && si != NSNotFound && si > li) {
        [shadow removeFromSuperlayer];
        [host insertSublayer:shadow below:layer];
      }
    }
    CGRect targetFrame = layer.frame;
#if TARGET_OS_OSX
    if (CGRectIsEmpty(targetFrame) && [layer.delegate isKindOfClass:[NSView class]]) {
      targetFrame = ((NSView *)layer.delegate).frame;
    }
#endif
    if (shadow.geometryFlipped != layer.geometryFlipped) shadow.geometryFlipped = layer.geometryFlipped;
    if (!CGRectEqualToRect(shadow.frame, targetFrame)) shadow.frame = targetFrame;
    if (shadow.opacity != layer.opacity) shadow.opacity = layer.opacity;
    if (shadow.hidden != layer.hidden) shadow.hidden = layer.hidden;
    if (shadow.zPosition != layer.zPosition) shadow.zPosition = layer.zPosition;
    if (!CATransform3DEqualToTransform(shadow.transform, layer.transform)) shadow.transform = layer.transform;
  } else {
    if (shadow.superlayer != layer) {
      [shadow removeFromSuperlayer];
      [layer insertSublayer:shadow atIndex:0u];
    }
    if (shadow.geometryFlipped != NO) shadow.geometryFlipped = NO;
    const CGRect bounds = CGRectMake(0.0, 0.0, state->box.width, state->box.height);
    if (!CGRectEqualToRect(shadow.frame, bounds)) shadow.frame = bounds;
    if (shadow.opacity != 1.0f) shadow.opacity = 1.0f;
    if (shadow.hidden != NO) shadow.hidden = NO;
    if (shadow.zPosition != -2.0) shadow.zPosition = -2.0;
    if (!CATransform3DEqualToTransform(shadow.transform, CATransform3DIdentity)) {
      shadow.transform = CATransform3DIdentity;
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
  [state->fillLayer removeFromSuperlayer];
  [state->borderLayer removeFromSuperlayer];
  [state->shadowHostLayer removeFromSuperlayer];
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
  const uint32_t tag = nv_load_u32_le(style.border_shape_bytes.data());
  if (tag != 7u) {  // Non-`BoxShape::Path` shapes support exact signed normal offsetting -> EvenOdd ring.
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
  } else {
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
