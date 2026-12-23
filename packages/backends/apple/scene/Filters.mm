// `filter` / `backdrop-filter` on Core Animation layers from the lowered stage chain
// (`nv/host/filter_stages.hpp`): every color matrix comes from Rust, so this file only maps the
// three primitive stages onto the platform's layer filters.
//
// Backdrop (both platforms): a private `CABackdropLayer` carrying private `CAFilter`s
// (`gaussianBlur`, `colorMatrix`) as the node's bottom sublayer, clipped to its corners. On AppKit
// this is what `NSVisualEffectView` uses; public `backgroundFilters` with Core Image filters blur
// the whole window instead of the region behind the layer, and Core Image filters on a
// `CABackdropLayer` do nothing. Both are looked up at runtime (`NSClassFromString`,
// `respondsToSelector:`, `+filterTypes`), never linked; when missing, filters are skipped
// (logged once).
// Content `filter`: UIKit uses the same `CAFilter`s on `layer.filters`. AppKit uses public Core
// Image (`CIGaussianBlur`, `CIColorMatrix`, ...) with `layerUsesCoreImageFilters`; the chain is
// bracketed by `CILinearToSRGBToneCurve` / `CISRGBToneCurveToLinear` so the matrices run on sRGB
// values like CSS (Core Image works in linear light).
// Drop shadows map to the layer shadow (the composited silhouette), the chain's last shadow wins;
// a shadow spread is not available there. Morphology and directional blur use Core Image on AppKit
// (`CIMorphologyRectangleMaximum` / `Minimum`, `CIMotionBlur`); UIKit's `CAFilter` has no such
// types (`+filterTypes` on iOS 27), so those stages are skipped on UIKit.
#import <QuartzCore/QuartzCore.h>
#import <objc/message.h>
#import <objc/runtime.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <CoreImage/CoreImage.h>
#else
#import <UIKit/UIKit.h>
#endif

#include <os/log.h>

#include "nv/apple/support.h"
#include "nv/host/filter_stages.hpp"

namespace {

using nv::host::FilterStage;
using nv::host::FilterStages;

/// The stages last applied to a layer (skip work when unchanged).
struct AppliedFilters {
  FilterStages content;
  FilterStages backdrop;
  CGSize box{0, 0};
  float radius{0};
};

}  // namespace

@interface NvAppliedFilters : NSObject {
 @public
  AppliedFilters state;
  CALayer *backdropLayer;
  uint8_t blendMode;
}
@end
@implementation NvAppliedFilters
@end

static char kNvFiltersKey;

#if !(defined(NV_APPLE_PUBLIC_API_ONLY) && NV_APPLE_PUBLIC_API_ONLY)
/// Private `CAFilter` availability: class, factory selector and the two filter types.
static bool ca_filters_available() {
  static const bool ok = [] {
    Class cls = NSClassFromString(@"CAFilter");
    SEL make = NSSelectorFromString(@"filterWithType:");
    SEL types = NSSelectorFromString(@"filterTypes");
    if (cls == nil || ![cls respondsToSelector:make] || ![cls respondsToSelector:types]) return false;
    NSArray *list = ((NSArray * (*)(id, SEL))objc_msgSend)(cls, types);
    const bool has = [list containsObject:@"gaussianBlur"] && [list containsObject:@"colorMatrix"];
    if (!has) os_log(OS_LOG_DEFAULT, "nativeview: CAFilter types missing; filters are skipped");
    return has;
  }();
  return ok;
}

static id ca_filter(NSString *type) {
  Class cls = NSClassFromString(@"CAFilter");
  return ((id (*)(id, SEL, NSString *))objc_msgSend)(cls, NSSelectorFromString(@"filterWithType:"), type);
}

/// `CAColorMatrix` is 20 floats in the `feColorMatrix` order; CA's bias column is in 0..1 units.
static NSValue *ca_color_matrix(const FilterStage &s) {
  float m[20];
  for (int i = 0; i < 20; ++i) m[i] = s.f[i];
  return [NSValue valueWithBytes:m objCType:"{CAColorMatrix=ffffffffffffffffffff}"];
}
#endif

/// `CAFilter`s for the blur and matrix stages of `stages` (other kinds have no `CAFilter` type).
static NSArray *ca_layer_filters(const FilterStages &stages) {
#if defined(NV_APPLE_PUBLIC_API_ONLY) && NV_APPLE_PUBLIC_API_ONLY
  (void)stages;
  return @[];
#else
  NSMutableArray *out = [NSMutableArray array];
  if (!ca_filters_available()) return out;
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_BLUR) {
      id f = ca_filter(@"gaussianBlur");
      [f setValue:@(s.f[0]) forKey:@"inputRadius"];
      [out addObject:f];
    } else if (s.kind == NV_FILTER_STAGE_MATRIX) {
      id f = ca_filter(@"colorMatrix");
      [f setValue:ca_color_matrix(s) forKey:@"inputColorMatrix"];
      [out addObject:f];
    }
  }
  return out;
#endif
}

/// The platform filter objects of `stages` (drop shadows excluded).
static NSArray *layer_filters(const FilterStages &stages) {
#if TARGET_OS_OSX
  NSMutableArray *out = [NSMutableArray array];
  bool any = false;
  for (const FilterStage &s : stages) any |= s.kind != NV_FILTER_STAGE_DROP_SHADOW;
  if (!any) return out;
  [out addObject:[CIFilter filterWithName:@"CILinearToSRGBToneCurve"]];
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_BLUR) {
      CIFilter *f = [CIFilter filterWithName:@"CIGaussianBlur"];
      [f setValue:@(s.f[0]) forKey:kCIInputRadiusKey];
      [out addObject:f];
    } else if (s.kind == NV_FILTER_STAGE_MATRIX) {
      CIFilter *f = [CIFilter filterWithName:@"CIColorMatrix"];
      const auto &m = s.f;
      [f setValue:[CIVector vectorWithX:m[0] Y:m[1] Z:m[2] W:m[3]] forKey:@"inputRVector"];
      [f setValue:[CIVector vectorWithX:m[5] Y:m[6] Z:m[7] W:m[8]] forKey:@"inputGVector"];
      [f setValue:[CIVector vectorWithX:m[10] Y:m[11] Z:m[12] W:m[13]] forKey:@"inputBVector"];
      [f setValue:[CIVector vectorWithX:m[15] Y:m[16] Z:m[17] W:m[18]] forKey:@"inputAVector"];
      [f setValue:[CIVector vectorWithX:m[4] Y:m[9] Z:m[14] W:m[19]] forKey:@"inputBiasVector"];
      [out addObject:f];
      [out addObject:[CIFilter filterWithName:@"CIColorClamp"]];
    } else if (s.kind == NV_FILTER_STAGE_MORPHOLOGY) {
      CIFilter *f = [CIFilter filterWithName:s.f[0] == 0.0f ? @"CIMorphologyRectangleMaximum" : @"CIMorphologyRectangleMinimum"];
      [f setValue:@(2.0f * s.f[1] + 1.0f) forKey:@"inputWidth"];
      [f setValue:@(2.0f * s.f[2] + 1.0f) forKey:@"inputHeight"];
      [out addObject:f];
    } else if (s.kind == NV_FILTER_STAGE_DIRECTIONAL_BLUR) {
      CIFilter *f = [CIFilter filterWithName:@"CIMotionBlur"];
      [f setValue:@(s.f[0]) forKey:kCIInputRadiusKey];
      [f setValue:@(s.f[1] * M_PI / 180.0) forKey:kCIInputAngleKey];
      [out addObject:f];
    }
  }
  [out addObject:[CIFilter filterWithName:@"CISRGBToneCurveToLinear"]];
  return out;
#else
  return ca_layer_filters(stages);
#endif
}

static void apply_shadow(CALayer *layer, const FilterStages &stages) {
  const FilterStage *shadow = nullptr;
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_DROP_SHADOW) shadow = &s;
  }
  if (shadow == nullptr) {
    if (layer.shadowOpacity != 0.0f) layer.shadowOpacity = 0.0f;
    return;
  }
  layer.shadowPath = nil;
  layer.shadowOpacity = shadow->a();
  layer.shadowRadius = static_cast<CGFloat>(shadow->f[2]);
  layer.shadowOffset = CGSizeMake(shadow->f[0], layer.geometryFlipped ? -shadow->f[1] : shadow->f[1]);
#if TARGET_OS_OSX
  layer.shadowColor = [NSColor colorWithSRGBRed:shadow->r() green:shadow->g() blue:shadow->b() alpha:1.0].CGColor;
#else
  layer.shadowColor = [UIColor colorWithRed:shadow->r() green:shadow->g() blue:shadow->b() alpha:1.0].CGColor;
#endif
}

static CALayer *backdrop_layer(NvAppliedFilters *applied) {
#if defined(NV_APPLE_PUBLIC_API_ONLY) && NV_APPLE_PUBLIC_API_ONLY
  (void)applied;
  return nil;
#else
  if (applied->backdropLayer != nil) return applied->backdropLayer;
  if (!ca_filters_available()) return nil;
  Class cls = NSClassFromString(@"CABackdropLayer");
  if (cls == nil || ![cls isSubclassOfClass:[CALayer class]]) return nil;
  CALayer *layer = [cls layer];
  layer.name = @"nv.backdrop_filter";
  layer.actions = @{@"bounds": [NSNull null], @"position": [NSNull null], @"filters": [NSNull null],
                    @"cornerRadius": [NSNull null]};
  applied->backdropLayer = layer;
  return layer;
#endif
}

static id _Nullable blend_compositing_filter(uint8_t mode) {
  if (mode == NV_BLEND_MODE_NORMAL) return nil;
#if TARGET_OS_OSX
  NSString *name = nil;
  switch (mode) {
    case NV_BLEND_MODE_MULTIPLY: name = @"CIMultiplyBlendMode"; break;
    case NV_BLEND_MODE_SCREEN: name = @"CIScreenBlendMode"; break;
    case NV_BLEND_MODE_OVERLAY: name = @"CIOverlayBlendMode"; break;
    case NV_BLEND_MODE_DARKEN: name = @"CIDarkenBlendMode"; break;
    case NV_BLEND_MODE_LIGHTEN: name = @"CILightenBlendMode"; break;
    case NV_BLEND_MODE_COLOR_DODGE: name = @"CIColorDodgeBlendMode"; break;
    case NV_BLEND_MODE_COLOR_BURN: name = @"CIColorBurnBlendMode"; break;
    case NV_BLEND_MODE_HARD_LIGHT: name = @"CIHardLightBlendMode"; break;
    case NV_BLEND_MODE_SOFT_LIGHT: name = @"CISoftLightBlendMode"; break;
    case NV_BLEND_MODE_DIFFERENCE: name = @"CIDifferenceBlendMode"; break;
    case NV_BLEND_MODE_EXCLUSION: name = @"CIExclusionBlendMode"; break;
    case NV_BLEND_MODE_HUE: name = @"CIHueBlendMode"; break;
    case NV_BLEND_MODE_SATURATION: name = @"CISaturationBlendMode"; break;
    case NV_BLEND_MODE_COLOR: name = @"CIColorBlendMode"; break;
    case NV_BLEND_MODE_LUMINOSITY: name = @"CILuminosityBlendMode"; break;
    case NV_BLEND_MODE_PLUS_LIGHTER: name = @"CIAdditionCompositing"; break;
    default: return nil;
  }
  return [CIFilter filterWithName:name];
#elif defined(NV_APPLE_PUBLIC_API_ONLY) && NV_APPLE_PUBLIC_API_ONLY
  (void)mode;
  return nil;
#else
  if (!ca_filters_available()) return nil;
  NSString *type = nil;
  switch (mode) {
    case NV_BLEND_MODE_MULTIPLY: type = @"multiplyBlendMode"; break;
    case NV_BLEND_MODE_SCREEN: type = @"screenBlendMode"; break;
    case NV_BLEND_MODE_OVERLAY: type = @"overlayBlendMode"; break;
    case NV_BLEND_MODE_DARKEN: type = @"darkenBlendMode"; break;
    case NV_BLEND_MODE_LIGHTEN: type = @"lightenBlendMode"; break;
    case NV_BLEND_MODE_COLOR_DODGE: type = @"colorDodgeBlendMode"; break;
    case NV_BLEND_MODE_COLOR_BURN: type = @"colorBurnBlendMode"; break;
    case NV_BLEND_MODE_HARD_LIGHT: type = @"hardLightBlendMode"; break;
    case NV_BLEND_MODE_SOFT_LIGHT: type = @"softLightBlendMode"; break;
    case NV_BLEND_MODE_DIFFERENCE: type = @"differenceBlendMode"; break;
    case NV_BLEND_MODE_EXCLUSION: type = @"exclusionBlendMode"; break;
    case NV_BLEND_MODE_HUE: type = @"hueBlendMode"; break;
    case NV_BLEND_MODE_SATURATION: type = @"saturationBlendMode"; break;
    case NV_BLEND_MODE_COLOR: type = @"colorBlendMode"; break;
    case NV_BLEND_MODE_LUMINOSITY: type = @"luminosityBlendMode"; break;
    case NV_BLEND_MODE_PLUS_LIGHTER: type = @"plusL"; break;
    default: return nil;
  }
  return ca_filter(type);
#endif
}

namespace nv::apple {

void sync_blend_mode_superview(NvPlatformView *view) {
#if TARGET_OS_OSX
  if (view == nil) return;
  CALayer *layer = view.layer;
  if (layer == nil) return;
  NvAppliedFilters *applied = objc_getAssociatedObject(layer, &kNvFiltersKey);
  if (applied != nil && applied->blendMode != NV_BLEND_MODE_NORMAL) {
    view.layerUsesCoreImageFilters = YES;
    if (view.superview != nil) {
      view.superview.wantsLayer = YES;
      view.superview.layerUsesCoreImageFilters = YES;
    }
  }
#else
  (void)view;
#endif
}

void reset_layer_filters_for_recycle(CALayer *layer) {
  if (layer == nil) return;
  NvAppliedFilters *applied = objc_getAssociatedObject(layer, &kNvFiltersKey);
  if (applied != nil) {
    [applied->backdropLayer removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvFiltersKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  if (layer.compositingFilter != nil) layer.compositingFilter = nil;
  if (layer.filters != nil) layer.filters = nil;
}

void apply_layer_blend_mode(CALayer *layer, uint8_t blend_mode) {
  if (layer == nil) return;
  const uint8_t mode = nv::host::is_valid_blend_mode(blend_mode) ? blend_mode : NV_BLEND_MODE_NORMAL;
  NvAppliedFilters *applied = objc_getAssociatedObject(layer, &kNvFiltersKey);
  if (applied == nil) {
    if (mode == NV_BLEND_MODE_NORMAL) return;
    applied = [[NvAppliedFilters alloc] init];
    objc_setAssociatedObject(layer, &kNvFiltersKey, applied, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  if (applied->blendMode == mode) {
#if TARGET_OS_OSX
    if (mode != NV_BLEND_MODE_NORMAL && [layer.delegate isKindOfClass:[NSView class]]) {
      sync_blend_mode_superview((NSView *)layer.delegate);
    }
#endif
    return;
  }
  applied->blendMode = mode;
#if TARGET_OS_OSX
  if (mode != NV_BLEND_MODE_NORMAL && [layer.delegate isKindOfClass:[NSView class]]) {
    sync_blend_mode_superview((NSView *)layer.delegate);
  }
#endif
  layer.compositingFilter = blend_compositing_filter(mode);
}

void apply_layer_filters(CALayer *layer, const NodeStyle &style, CGSize box) {
  if (layer == nil) return;
  NvAppliedFilters *applied = objc_getAssociatedObject(layer, &kNvFiltersKey);
  if (applied == nil) {
    if (style.filter.empty() && style.backdrop_filter.empty()) return;
    applied = [[NvAppliedFilters alloc] init];
    objc_setAssociatedObject(layer, &kNvFiltersKey, applied, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  AppliedFilters &st = applied->state;
#if TARGET_OS_OSX
  if (!style.filter.empty() && [layer.delegate isKindOfClass:[NSView class]]) {
    ((NSView *)layer.delegate).layerUsesCoreImageFilters = YES;
  }
#endif
  if (!(st.content == style.filter)) {
    layer.filters = style.filter.empty() ? nil : layer_filters(style.filter);
    apply_shadow(layer, style.filter);
    st.content = style.filter;
  }
  const bool geometry = !CGSizeEqualToSize(st.box, box) || st.radius != style.border_radius;
  if (!(st.backdrop == style.backdrop_filter) || geometry) {
    if (style.backdrop_filter.empty()) {
      [applied->backdropLayer removeFromSuperlayer];
    } else if (CALayer *bd = backdrop_layer(applied)) {
      if (bd.superlayer != layer) [layer insertSublayer:bd atIndex:0];
      bd.frame = CGRectMake(0, 0, box.width, box.height);
      bd.cornerRadius = std::min<CGFloat>(style.border_radius, std::min(box.width, box.height) / 2);
      bd.masksToBounds = YES;
      bd.filters = ca_layer_filters(style.backdrop_filter);
    }
    st.backdrop = style.backdrop_filter;
    st.box = box;
    st.radius = style.border_radius;
  }
}

}  // namespace nv::apple
