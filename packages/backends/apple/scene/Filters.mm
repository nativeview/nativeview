// `filter` / `backdrop-filter` on Core Animation layers from `nv/host/filter_stages.hpp`.
#import <CoreImage/CoreImage.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/message.h>
#import <objc/runtime.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#else
#import <UIKit/UIKit.h>
#endif

#include <os/log.h>

#import <nv/apple/private_spi_core.h>
#include "nv/apple/support.h"
#include "nv/host/filter_stages.hpp"
#include "nv/host/private_api.h"

#include <algorithm>
#include <cmath>

namespace {

using nv::host::FilterStage;
using nv::host::FilterStages;

struct AppliedFilters {
  FilterStages content;
  FilterStages backdrop;
  CGSize box{0, 0};
  float radius{0};
};

}  // namespace

/// Core Image `DropShadow` with spread: dilate/erode, tint, blur, offset, source-over.
@interface NvDropShadowCIFilter : CIFilter
@property(nonatomic, strong) CIImage *inputImage;
@property(nonatomic, assign) CGFloat inputOffsetX;
@property(nonatomic, assign) CGFloat inputOffsetY;
@property(nonatomic, assign) CGFloat inputRadius;
@property(nonatomic, assign) CGFloat inputSpread;
@property(nonatomic, strong) CIColor *inputColor;
@property(nonatomic, assign) BOOL inputFlipY;
@end

@implementation NvDropShadowCIFilter

- (CIImage *)outputImage {
  CIImage *src = self.inputImage;
  if (src == nil || CGRectIsEmpty(src.extent)) return src;
  CIColor *col = self.inputColor;
  if (col == nil || col.alpha <= 0.0) return src;

  CIImage *sil = src;
  const CGFloat spread = self.inputSpread;
  if (spread > 0.001) {
    CIFilter *dilate = [CIFilter filterWithName:@"CIMorphologyRectangleMaximum"];
    [dilate setValue:sil forKey:kCIInputImageKey];
    [dilate setValue:@(2.0 * spread + 1.0) forKey:@"inputWidth"];
    [dilate setValue:@(2.0 * spread + 1.0) forKey:@"inputHeight"];
    if (CIImage *out = dilate.outputImage) sil = out;
  } else if (spread < -0.001) {
    const CGFloat r = -spread;
    CIFilter *erode = [CIFilter filterWithName:@"CIMorphologyRectangleMinimum"];
    [erode setValue:sil forKey:kCIInputImageKey];
    [erode setValue:@(2.0 * r + 1.0) forKey:@"inputWidth"];
    [erode setValue:@(2.0 * r + 1.0) forKey:@"inputHeight"];
    if (CIImage *out = erode.outputImage) sil = out;
  }

  CIFilter *fill = [CIFilter filterWithName:@"CIConstantColorGenerator"];
  [fill setValue:col forKey:kCIInputColorKey];
  CIImage *solid = [fill.outputImage imageByCroppingToRect:sil.extent];
  CIFilter *tint = [CIFilter filterWithName:@"CISourceInCompositing"];
  [tint setValue:solid forKey:kCIInputImageKey];
  [tint setValue:sil forKey:kCIInputBackgroundImageKey];
  CIImage *shadow = tint.outputImage ?: sil;

  if (self.inputRadius > 0.001) {
    CIFilter *blur = [CIFilter filterWithName:@"CIGaussianBlur"];
    [blur setValue:shadow forKey:kCIInputImageKey];
    [blur setValue:@(self.inputRadius) forKey:kCIInputRadiusKey];
    if (CIImage *out = blur.outputImage) shadow = out;
  }

  const CGFloat dy = self.inputFlipY ? -self.inputOffsetY : self.inputOffsetY;
  if (std::fabs(self.inputOffsetX) > 1e-4 || std::fabs(dy) > 1e-4) {
    shadow = [shadow imageByApplyingTransform:CGAffineTransformMakeTranslation(self.inputOffsetX, dy)];
  }

  CIFilter *over = [CIFilter filterWithName:@"CISourceOverCompositing"];
  [over setValue:src forKey:kCIInputImageKey];
  [over setValue:shadow forKey:kCIInputBackgroundImageKey];
  return over.outputImage ?: src;
}

@end

@interface NvAppliedFilters : NSObject {
 @public
  AppliedFilters state;
  CALayer *backdropLayer;
  CALayer *ciOverlayLayer;
  uint8_t blendMode;
#if !TARGET_OS_OSX
  BOOL ciSuppressingOriginals;
  BOOL uikitContentDirty;
  BOOL clipsChildren;
  CGColorRef savedBgColor;
  CGColorRef savedBorderColor;
  CGFloat savedBorderWidth;
  id savedContents;
  NSMutableArray<CALayer *> *hiddenOriginals;
#endif
}
@end
@implementation NvAppliedFilters
#if !TARGET_OS_OSX
- (void)dealloc {
  if (savedBgColor != NULL) CGColorRelease(savedBgColor);
  if (savedBorderColor != NULL) CGColorRelease(savedBorderColor);
}
#endif
@end

#if !TARGET_OS_OSX
static void restore_uikit_originals(CALayer *layer, NvAppliedFilters *applied) {
  if (layer == nil || applied == nil || !applied->ciSuppressingOriginals) return;
  if (layer.backgroundColor == NULL && applied->savedBgColor != NULL) layer.backgroundColor = applied->savedBgColor;
  if (layer.borderWidth == 0.0 && applied->savedBorderWidth > 0.0) layer.borderWidth = applied->savedBorderWidth;
  if (layer.borderColor == NULL && applied->savedBorderColor != NULL) layer.borderColor = applied->savedBorderColor;
  if (layer.contents == nil && applied->savedContents != nil) layer.contents = applied->savedContents;
  for (CALayer *sub in applied->hiddenOriginals) sub.hidden = NO;
  [applied->hiddenOriginals removeAllObjects];
  if (applied->savedBgColor != NULL) { CGColorRelease(applied->savedBgColor); applied->savedBgColor = NULL; }
  if (applied->savedBorderColor != NULL) { CGColorRelease(applied->savedBorderColor); applied->savedBorderColor = NULL; }
  applied->savedBorderWidth = 0.0; applied->savedContents = nil; applied->ciSuppressingOriginals = NO;
}
static void suppress_uikit_originals(CALayer *layer, NvAppliedFilters *applied) {
  if (layer == nil || applied == nil) return;
  restore_uikit_originals(layer, applied);
  applied->savedBgColor = layer.backgroundColor != NULL ? CGColorRetain(layer.backgroundColor) : NULL;
  applied->savedBorderColor = layer.borderColor != NULL ? CGColorRetain(layer.borderColor) : NULL;
  applied->savedBorderWidth = layer.borderWidth; applied->savedContents = layer.contents;
  layer.backgroundColor = NULL; layer.borderWidth = 0.0; layer.borderColor = NULL; layer.contents = nil;
  if (applied->hiddenOriginals == nil) applied->hiddenOriginals = [NSMutableArray array];
  for (CALayer *sub in layer.sublayers) {
    if (sub == applied->ciOverlayLayer || sub == applied->backdropLayer || sub.hidden) continue;
    sub.hidden = YES; [applied->hiddenOriginals addObject:sub];
  }
  applied->ciSuppressingOriginals = YES;
}
static bool uikit_originals_visible(CALayer *layer, NvAppliedFilters *applied) {
  if (layer == nil || applied == nil || !applied->ciSuppressingOriginals) return false;
  if (layer.backgroundColor != NULL || layer.borderWidth != 0.0 || layer.contents != nil) return true;
  for (CALayer *sub in layer.sublayers)
    if (sub != applied->ciOverlayLayer && sub != applied->backdropLayer && !sub.hidden) return true;
  return false;
}
#endif

static char kNvFiltersKey;

static bool stages_need_ci_drop_shadow(const FilterStages &stages) {
  bool seen_shadow = false;
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_DROP_SHADOW) { if (std::fabs(s.f[3]) > 1e-3f) return true; seen_shadow = true; }
    else if (seen_shadow) return true;
  }
  return false;
}

#if !TARGET_OS_OSX
static bool stages_need_uikit_ci(const FilterStages &stages) {
  if (stages_need_ci_drop_shadow(stages)) return true;
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_MORPHOLOGY || s.kind == NV_FILTER_STAGE_DIRECTIONAL_BLUR) return true;
  }
  return false;
}
#endif

static NSArray<CIFilter *> *build_ci_filters(const FilterStages &stages,
                                             bool include_shadows,
                                             CGFloat scale,
                                             bool flip_y) {
  NSMutableArray<CIFilter *> *out = [NSMutableArray array];
  bool any = false;
  for (const FilterStage &s : stages) {
    any |= include_shadows || s.kind != NV_FILTER_STAGE_DROP_SHADOW;
  }
  if (!any) return out;
  const CGFloat sc = scale > 0.0 ? scale : 1.0;
  [out addObject:[CIFilter filterWithName:@"CILinearToSRGBToneCurve"]];
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_BLUR) {
      CIFilter *f = [CIFilter filterWithName:@"CIGaussianBlur"];
      [f setValue:@(s.f[0] * sc) forKey:kCIInputRadiusKey];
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
      [f setValue:@(2.0 * s.f[1] * sc + 1.0) forKey:@"inputWidth"];
      [f setValue:@(2.0 * s.f[2] * sc + 1.0) forKey:@"inputHeight"];
      [out addObject:f];
    } else if (s.kind == NV_FILTER_STAGE_DIRECTIONAL_BLUR) {
      CIFilter *f = [CIFilter filterWithName:@"CIMotionBlur"];
      [f setValue:@(s.f[0] * sc) forKey:kCIInputRadiusKey];
      const double angle_rad = (flip_y ? -s.f[1] : s.f[1]) * M_PI / 180.0;
      [f setValue:@(angle_rad) forKey:kCIInputAngleKey];
      [out addObject:f];
    } else if (include_shadows && s.kind == NV_FILTER_STAGE_DROP_SHADOW) {
      NvDropShadowCIFilter *f = [[NvDropShadowCIFilter alloc] init];
      f.inputOffsetX = s.f[0] * sc;
      f.inputOffsetY = s.f[1] * sc;
      f.inputRadius = s.f[2] * sc;
      f.inputSpread = s.f[3] * sc;
      f.inputFlipY = flip_y ? YES : NO;
      const CGFloat r = static_cast<CGFloat>(s.color & 0xFFu) / 255.0;
      const CGFloat g = static_cast<CGFloat>((s.color >> 8u) & 0xFFu) / 255.0;
      const CGFloat b = static_cast<CGFloat>((s.color >> 16u) & 0xFFu) / 255.0;
      const CGFloat a = static_cast<CGFloat>((s.color >> 24u) & 0xFFu) / 255.0;
      f.inputColor = [CIColor colorWithRed:r green:g blue:b alpha:a];
      [out addObject:f];
    }
  }
  [out addObject:[CIFilter filterWithName:@"CISRGBToneCurveToLinear"]];
  return out;
}

static CIContext *shared_ci_context(void) {
  static CIContext *ctx = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    ctx = [CIContext contextWithOptions:@{kCIContextUseSoftwareRenderer : @NO}];
    if (ctx == nil) ctx = [CIContext contextWithOptions:nil];
  });
  return ctx;

}

#if NV_ALLOW_PRIVATE_APIS
static NSValue *ca_color_matrix(const FilterStage &s) {
  float m[20];
  for (int i = 0; i < 20; ++i) m[i] = s.f[i];
  return [NSValue valueWithBytes:m objCType:"{CAColorMatrix=ffffffffffffffffffff}"];
}

static bool match_pure_saturation_matrix(const FilterStage &s, float &out_amount) {
  const auto &m = s.f;
  if (std::fabs(m[3]) > 1e-4f || std::fabs(m[4]) > 1e-4f ||
      std::fabs(m[8]) > 1e-4f || std::fabs(m[9]) > 1e-4f ||
      std::fabs(m[13]) > 1e-4f || std::fabs(m[14]) > 1e-4f ||
      std::fabs(m[15]) > 1e-4f || std::fabs(m[16]) > 1e-4f ||
      std::fabs(m[17]) > 1e-4f || std::fabs(m[18] - 1.0f) > 1e-4f ||
      std::fabs(m[19]) > 1e-4f) {
    return false;
  }
  const float amount = m[0] - m[5];
  if (!std::isfinite(amount) || amount < 0.0f) return false;
  constexpr float kWeights[2][3] = {
      {0.2126f, 0.7152f, 0.0722f},
      {0.213f, 0.715f, 0.072f},
  };
  for (const auto &w : kWeights) {
    const float inv = 1.0f - amount;
    const float expected[9] = {
        w[0] * inv + amount, w[1] * inv,          w[2] * inv,
        w[0] * inv,          w[1] * inv + amount, w[2] * inv,
        w[0] * inv,          w[1] * inv,          w[2] * inv + amount,
    };
    const float actual[9] = {m[0], m[1], m[2], m[5], m[6], m[7], m[10], m[11], m[12]};
    bool ok = true;
    for (int i = 0; i < 9; ++i) if (std::fabs(actual[i] - expected[i]) > 2e-3f) { ok = false; break; }
    if (ok) { out_amount = amount; return true; }
  }
  return false;
}
#endif

static NSArray *ca_layer_filters(const FilterStages &stages) {
#if !NV_ALLOW_PRIVATE_APIS
  (void)stages;
  return @[];
#else
  NSMutableArray *out = [NSMutableArray array];
  if (!nv_apple_ca_filter_spi_available()) return out;
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_BLUR) {
      if (id f = nv_apple_make_ca_filter(@"gaussianBlur")) {
        [f setValue:@(s.f[0]) forKey:@"inputRadius"];
        [out addObject:f];
      }
    } else if (s.kind == NV_FILTER_STAGE_MATRIX) {
      float satAmount = 0.0f;
      if (match_pure_saturation_matrix(s, satAmount)) {
        if (id sat = nv_apple_make_ca_filter_color_saturate(satAmount)) {
          [out addObject:sat];
          continue;
        }
      }
      if (id f = nv_apple_make_ca_filter(@"colorMatrix")) {
        [f setValue:ca_color_matrix(s) forKey:@"inputColorMatrix"];
        [out addObject:f];
      }
    }
  }
  return out;
#endif
}

static NSArray *layer_filters(const FilterStages &stages) {
#if TARGET_OS_OSX
  return build_ci_filters(stages, stages_need_ci_drop_shadow(stages), 1.0, false);
#else
  return ca_layer_filters(stages);
#endif
}

static void apply_shadow(CALayer *layer, const FilterStages &stages) {
#if TARGET_OS_OSX
  if (stages_need_ci_drop_shadow(stages)) {
    if (layer.shadowOpacity != 0.0f) layer.shadowOpacity = 0.0f;
    return;
  }
#endif
  const FilterStage *shadow = nullptr;
  for (const FilterStage &s : stages) {
    if (s.kind == NV_FILTER_STAGE_DROP_SHADOW) shadow = &s;
  }
  if (shadow == nullptr) {
    if (layer.shadowOpacity != 0.0f) layer.shadowOpacity = 0.0f;
    return;
  }
  layer.shadowPath = nil;
  nv::host::apple::PlatformColor *const color = nv::host::apple::color_from_rgba(shadow->color);
  layer.shadowOpacity = static_cast<float>(CGColorGetAlpha(color.CGColor));
  layer.shadowRadius = static_cast<CGFloat>(shadow->f[2]);
  layer.shadowOffset = CGSizeMake(shadow->f[0], layer.geometryFlipped ? -shadow->f[1] : shadow->f[1]);
  layer.shadowColor = [color colorWithAlphaComponent:1.0].CGColor;
}

static CALayer *backdrop_layer(NvAppliedFilters *applied) {
#if !NV_ALLOW_PRIVATE_APIS
  (void)applied;
  return nil;
#else
  if (!nv_apple_ca_filter_spi_available() || !nv_apple_backdrop_layer_spi_available()) return nil;
  if (applied->backdropLayer != nil) return applied->backdropLayer;
  CALayer *layer = nv_apple_make_backdrop_layer(@"nv.backdrop_filter");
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
#elif !NV_ALLOW_PRIVATE_APIS
  (void)mode;
  return nil;
#else
  if (!nv_apple_ca_filter_spi_available()) return nil;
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
  return nv_apple_make_ca_filter(type);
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
#if !TARGET_OS_OSX
    restore_uikit_originals(layer, applied);
#endif
    [applied->backdropLayer removeFromSuperlayer];
    [applied->ciOverlayLayer removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvFiltersKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  if (layer.compositingFilter != nil) layer.compositingFilter = nil;
  if (layer.filters != nil) layer.filters = nil;
}

CGImageRef _Nullable render_filter_stages_ci(CGImageRef _Nullable source,
                                             const FilterStages &stages,
                                             CGFloat scale,
                                             bool flip_y,
                                             bool already_padded) {
  if (source == NULL || stages.empty()) return NULL;
  const CGFloat sc = scale > 0.0 ? scale : 1.0;
  CIImage *img = [CIImage imageWithCGImage:source];
  if (img == nil) return NULL;
  NSArray<CIFilter *> *chain = build_ci_filters(stages, true, sc, flip_y);
  for (CIFilter *f in chain) {
    [f setValue:img forKey:kCIInputImageKey];
    CIImage *next = f.outputImage;
    if (next != nil) img = next;
  }
  const CGRect base = CGRectMake(0.0, 0.0, CGImageGetWidth(source), CGImageGetHeight(source));
  const CGFloat pad = already_padded ? 0.0 : std::ceil(static_cast<CGFloat>(nv::host::filter_paint_outset(stages)) * sc);
  const CGRect out_rect = CGRectInset(base, -pad, -pad);
  img = [img imageByCroppingToRect:out_rect];
  return [shared_ci_context() createCGImage:img fromRect:out_rect];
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
#if !TARGET_OS_OSX
  applied->clipsChildren = style.clips_children ? YES : NO;
  const bool uikitContentMutated = applied->uikitContentDirty || uikit_originals_visible(layer, applied);
  if (!(st.content == style.filter) || !CGSizeEqualToSize(st.box, box) || uikitContentMutated) {
    if (!style.filter.empty() && stages_need_uikit_ci(style.filter) && box.width > 0 && box.height > 0) {
      restore_uikit_originals(layer, applied);
      layer.filters = nil;
      if (layer.shadowOpacity != 0.0f) layer.shadowOpacity = 0.0f;
      const CGFloat baseScale = layer.contentsScale > 0.0 ? layer.contentsScale : 1.0;
      const CGFloat outset = std::ceil(static_cast<CGFloat>(nv::host::filter_paint_outset(style.filter)));
      const CGFloat logW = box.width + 2.0 * outset;
      const CGFloat logH = box.height + 2.0 * outset;
      const CGFloat scale = std::min(baseScale, std::min<CGFloat>(4096.0 / logW, 4096.0 / logH));
      const int pw = std::clamp(static_cast<int>(std::ceil(logW * scale)), 1, 4096);
      const int ph = std::clamp(static_cast<int>(std::ceil(logH * scale)), 1, 4096);
      CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
      const CGBitmapInfo bitmapInfo =
          static_cast<CGBitmapInfo>(kCGBitmapByteOrder32Little) |
          static_cast<CGBitmapInfo>(kCGImageAlphaPremultipliedFirst);
      CGContextRef cg = (scale >= 0.25)
          ? CGBitmapContextCreate(nullptr, pw, ph, 8, pw * 4, cs, bitmapInfo)
          : NULL;
      CGColorSpaceRelease(cs);
      if (cg != NULL) {
        const BOOL bdWasHidden = applied->backdropLayer != nil ? applied->backdropLayer.hidden : YES;
        if (applied->ciOverlayLayer != nil) applied->ciOverlayLayer.hidden = YES;
        if (applied->backdropLayer != nil) applied->backdropLayer.hidden = YES;
        CGContextTranslateCTM(cg, 0.0, static_cast<CGFloat>(ph));
        CGContextScaleCTM(cg, scale, -scale);
        CGContextTranslateCTM(cg, outset, outset);
        if (style.clips_children) CGContextClipToRect(cg, CGRectMake(0, 0, box.width, box.height));
        [layer renderInContext:cg];
        if (applied->backdropLayer != nil) applied->backdropLayer.hidden = bdWasHidden;
        CGImageRef snap = CGBitmapContextCreateImage(cg);
        CGContextRelease(cg);
        CGImageRef filtered = render_filter_stages_ci(snap, style.filter, scale, true, true);
        if (snap != NULL) CGImageRelease(snap);
        if (filtered != NULL) {
          if (applied->ciOverlayLayer == nil) {
            CALayer *ov = [CALayer layer];
            ov.name = @"nv.uikit_ci_filter";
            ov.actions = @{@"bounds": [NSNull null], @"position": [NSNull null], @"contents": [NSNull null]};
            applied->ciOverlayLayer = ov;
          }
          CALayer *ov = applied->ciOverlayLayer;
          ov.hidden = NO;
          ov.contentsScale = scale;
          ov.frame = CGRectInset(CGRectMake(0, 0, box.width, box.height), -outset, -outset);
          ov.contents = (__bridge id)filtered;
          if (ov.superlayer != layer) [layer addSublayer:ov];
          CGImageRelease(filtered);
          suppress_uikit_originals(layer, applied);
        }
      } else { if (applied->ciOverlayLayer != nil) applied->ciOverlayLayer.hidden = YES; restore_uikit_originals(layer, applied); }
    } else {
      restore_uikit_originals(layer, applied);
      [applied->ciOverlayLayer removeFromSuperlayer];
      applied->ciOverlayLayer = nil;
      layer.filters = style.filter.empty() ? nil : layer_filters(style.filter);
      apply_shadow(layer, style.filter);
    }
    st.content = style.filter;
    applied->uikitContentDirty = NO;
  }
#else
  if (!(st.content == style.filter) || !CGSizeEqualToSize(st.box, box)) {
    if (!(st.content == style.filter)) {
      layer.filters = style.filter.empty() ? nil : layer_filters(style.filter);
      apply_shadow(layer, style.filter);
    }
    st.content = style.filter;
  }
#endif
  const bool geometry = !CGSizeEqualToSize(st.box, box) || st.radius != style.border_radius;
  if (!(st.backdrop == style.backdrop_filter) || geometry) {
    if (style.backdrop_filter.empty()) {
      [applied->backdropLayer removeFromSuperlayer];
    } else if (CALayer *bd = backdrop_layer(applied)) {
      if (bd.superlayer != layer) [layer insertSublayer:bd atIndex:0];
      if (bd.zPosition != -3.0) bd.zPosition = -3.0;
      bd.frame = CGRectMake(0, 0, box.width, box.height);
      bd.cornerRadius = std::min<CGFloat>(style.border_radius, std::min(box.width, box.height) / 2);
      bd.masksToBounds = YES; bd.filters = ca_layer_filters(style.backdrop_filter);
    } else {
      [applied->backdropLayer removeFromSuperlayer];
    }
    st.backdrop = style.backdrop_filter;
    st.box = box;
    st.radius = style.border_radius;
  }
#if !TARGET_OS_OSX
  rehide_uikit_ci_originals(layer);
#endif
}

void rehide_uikit_ci_originals(CALayer *layer) {
#if !TARGET_OS_OSX
  NvAppliedFilters *a = layer != nil ? objc_getAssociatedObject(layer, &kNvFiltersKey) : nil;
  if (a == nil || !a->ciSuppressingOriginals) return;
  if (layer.backgroundColor != NULL) { if (a->savedBgColor) CGColorRelease(a->savedBgColor); a->savedBgColor = CGColorRetain(layer.backgroundColor); layer.backgroundColor = NULL; }
  if (layer.borderWidth != 0.0) { a->savedBorderWidth = layer.borderWidth; layer.borderWidth = 0.0; }
  if (layer.borderColor != NULL) { if (a->savedBorderColor) CGColorRelease(a->savedBorderColor); a->savedBorderColor = CGColorRetain(layer.borderColor); layer.borderColor = NULL; }
  if (layer.contents != nil) { a->savedContents = layer.contents; layer.contents = nil; }
  if (a->hiddenOriginals == nil) a->hiddenOriginals = [NSMutableArray array];
  for (CALayer *sub in layer.sublayers)
    if (sub != a->ciOverlayLayer && sub != a->backdropLayer && !sub.hidden) { sub.hidden = YES; [a->hiddenOriginals addObject:sub]; }
#else
  (void)layer;
#endif
}
void restore_uikit_ci_originals(CALayer *layer) {
#if !TARGET_OS_OSX
  NvAppliedFilters *a = layer != nil ? objc_getAssociatedObject(layer, &kNvFiltersKey) : nil;
  if (a == nil || !a->ciSuppressingOriginals) return;
  restore_uikit_originals(layer, a); a->uikitContentDirty = YES;
#else
  (void)layer;
#endif
}
void refresh_uikit_ci_overlay(CALayer *layer, CGSize box) {
#if !TARGET_OS_OSX
  NvAppliedFilters *a = layer != nil ? objc_getAssociatedObject(layer, &kNvFiltersKey) : nil;
  if (a == nil) return;
  if (!a->uikitContentDirty && !uikit_originals_visible(layer, a)) { rehide_uikit_ci_originals(layer); return; }
  NodeStyle style{};
  style.filter = a->state.content; style.backdrop_filter = a->state.backdrop;
  style.clips_children = a->clipsChildren; style.border_radius = a->state.radius;
  apply_layer_filters(layer, style, box.width > 0.0 && box.height > 0.0 ? box : a->state.box);
#else
  (void)layer; (void)box;
#endif
}

}  // namespace nv::apple
