#import "LayerStyle.h"
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#if TARGET_OS_OSX
#import <nv/apple/mac_label_field.h>
#endif

#include <cstring>
#import <nv/apple/text_layout.h>

#import <CoreText/CoreText.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/text_core.h>
#import <objc/runtime.h>

#include <nv/host/runtime_session.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/session.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <vector>

@implementation NvAppliedLayerStyle
- (void)placePaintBelow:(CALayer *)layer {
  CALayer *host = layer.superlayer;
  if (host == nil || host != paintHostLayer.superlayer) return;
  NSArray<CALayer *> *subs = host.sublayers;
  const NSUInteger li = [subs indexOfObjectIdenticalTo:layer];
  const NSUInteger si = [subs indexOfObjectIdenticalTo:paintHostLayer];
  if (li != NSNotFound && si != NSNotFound && si + 1u != li) {
    [paintHostLayer removeFromSuperlayer];
    [host insertSublayer:paintHostLayer below:layer];
  }
}
#if TARGET_OS_OSX
// AppKit attaches and restacks backing layers after the NSView hierarchy changes.
// Finish ordering in that same display pass, once the owner has its final position.
- (void)layoutSublayersOfLayer:(CALayer *)paint {
  if (paint == paintHostLayer) [self placePaintBelow:paintOwner];
}
#endif
- (void)removePaint {
#if TARGET_OS_OSX
  paintHostLayer.delegate = nil;
  paintOwner = nil;
#endif
  [paintHostLayer removeFromSuperlayer];
  paintHostLayer = nil;
  conicGradientLayer = nil;
}
- (BOOL)needsGradientLayer {
  return backgroundGradient && backgroundGradient->stops.size() > 1u &&
         (backgroundGradient->kind != nv::host::BackgroundFill::Kind::Radial || backgroundGradient->radius > 0.0f);
}
@end

namespace nv::apple {

namespace {

using SettingsBuf = std::array<NvFontSetting, nv::host::kMaxFontSettings>;

size_t pack_settings(std::span<const nv::host::FontSetting> src, SettingsBuf &dst) noexcept {
  const size_t n = std::min(src.size(), dst.size());
  for (size_t i = 0u; i < n; ++i) dst[i] = NvFontSetting{src[i].tag_be_u32, src[i].value};
  return n;
}

NvAppleTextSpec to_core_spec(const TextSpec &s, NvAppleFontSettings settings) noexcept {
  return NvAppleTextSpec{
      s.font_family.data(), s.font_family.size(), s.font_size, s.letter_spacing,
      s.font_weight, s.italic, s.line_height_unit, NV_BASE_DIR_AUTO, s.white_space,
      s.word_break, s.overflow_wrap, s.text_decoration_style, s.line_height, s.max_lines,
      s.text_align, s.text_decoration, settings, 0.0,
  };
}

}  // namespace

CGFloat backing_scale(NvPlatformView *_Nullable view) {
#if TARGET_OS_OSX
  const CGFloat window = view.window != nil ? view.window.backingScaleFactor : 0.0;
  const CGFloat screen = NSScreen.mainScreen != nil ? NSScreen.mainScreen.backingScaleFactor : 0.0;
  return window > 0.0 ? window : (screen > 0.0 ? screen : 2.0);
#else
  const CGFloat scale = view != nil ? view.traitCollection.displayScale : 0.0;
  return scale > 0.0 ? scale : 2.0;
#endif
}

void apply_layout_direction(NvPlatformView *_Nullable view, bool is_rtl) {
  if (view == nil) return;
#if TARGET_OS_OSX
  const NSUserInterfaceLayoutDirection dir =
      is_rtl ? NSUserInterfaceLayoutDirectionRightToLeft : NSUserInterfaceLayoutDirectionLeftToRight;
  if (view.userInterfaceLayoutDirection != dir) view.userInterfaceLayoutDirection = dir;
#else
  const UISemanticContentAttribute attr =
      is_rtl ? UISemanticContentAttributeForceRightToLeft : UISemanticContentAttributeForceLeftToRight;
  if (view.semanticContentAttribute != attr) {
    view.semanticContentAttribute = attr;
    if (@available(iOS 17.0, tvOS 17.0, *)) {
      if (is_rtl) {
        view.traitOverrides.layoutDirection = UITraitEnvironmentLayoutDirectionRightToLeft;
      } else if ([view.traitOverrides containsTrait:[UITraitLayoutDirection class]]) {
        [view.traitOverrides removeTrait:[UITraitLayoutDirection class]];
      }
    }
  }
#endif
}

CGSize attributed_text_size(NSAttributedString *text, CGFloat limit, uint32_t max_lines) {
  return [NvAppleTextLayout cachedLayoutForText:text width:limit maxLines:max_lines].size;
}

NvPlatformFont *platform_font(float size, uint16_t weight, bool italic, std::string_view font_family) {
  const float clean_size = (size > 0.0f && std::isfinite(size)) ? size : 16.0f;
  CTFontRef ct = nv_apple_text_copy_font(clean_size, weight, italic, font_family.data(), font_family.size());
  if (ct != nullptr) return (__bridge_transfer NvPlatformFont *)ct;
#if TARGET_OS_OSX
  return [NSFont systemFontOfSize:clean_size];
#else
  return [UIFont systemFontOfSize:clean_size];
#endif
}

TextSpec text_spec_from_style(const NodeStyle &s) noexcept {
  return TextSpec{s.font_family, s.font_size, s.font_weight, s.italic, s.letter_spacing, s.line_height_unit,
                  s.line_height, s.max_lines, s.text_align, s.text_decoration, s.text_decoration_style,
                  s.white_space, s.word_break, s.overflow_wrap, s.text_rgba, s.font_variations, s.font_features};
}

NSLineBreakMode line_break_mode_for(const TextSpec &spec, bool for_min_content) noexcept {
  return nv_apple_text_ns_line_break_mode(spec.white_space, spec.word_break, spec.overflow_wrap, for_min_content);
}

NSDictionary<NSAttributedStringKey, id> *text_attributes(const TextSpec &spec, bool include_color, bool for_min_content) {
  SettingsBuf axes{}, features{};
  const size_t axis_count = pack_settings(spec.font_variations, axes);
  const size_t feature_count = pack_settings(spec.font_features, features);
  const NvAppleTextSpec core = to_core_spec(spec, NvAppleFontSettings{axes.data(), axis_count, features.data(), feature_count});
  return nv_apple_text_ns_attributes(&core, spec.text_rgba, include_color, for_min_content);
}

NSAttributedString *attributed_text(std::string_view text, const TextSpec &spec) {
  return [[NSAttributedString alloc] initWithString:nsstring_from_utf8_or_empty(text) attributes:text_attributes(spec, true, false)];
}

NSAttributedString *attributed_string_for_paragraph(const NvTextParagraphView &para) {
  if (para.text.ptr == nullptr || para.text.len == 0u) return nil;
  NSMutableAttributedString *out = nv_apple_text_ns_paragraph(&para, false, true, nullptr, nullptr);
  return out.length > 0u ? out : nil;
}

void native_paragraph_measure(void *ctx, const NvTextParagraphView *para, float max_width,
                              float *out_width, float *out_height) {
  (void)ctx;
  *out_width = 0.0f;
  *out_height = 0.0f;
  if (para == nullptr || para->text.ptr == nullptr || para->text.len == 0u) return;
  @autoreleasepool {
    const NvAppleTextWrap wrap = nv_apple_text_wrap_resolve(para->white_space, para->word_break, para->overflow_wrap);
    const bool is_min = max_width == 0.0f;
    const NvAppleTextWrap probe = is_min ? nv_apple_text_wrap_min_content(wrap) : wrap;
    // Include paint attributes on non-min-content layouts so the cached `NvAppleTextLayout` hands
    // off directly to first draw (`NvLabelCell` / `NvIosLabelView`) without re-shaping.
    NSMutableAttributedString *attr = nv_apple_text_ns_paragraph(para, is_min, !is_min, nullptr, nullptr);
    if (attr.length == 0u) return;
    CGFloat limit = CGFLOAT_MAX;
    if (probe != NV_APPLE_TEXT_WRAP_NONE) {
      if (is_min) {
        // Measure single-word / cluster min-content widths directly via CoreText without inserting
        // transient word fragments into `SharedLayoutCache` (which would evict full paragraphs).
        limit = nv_apple_text_min_content_width(attr, probe, para->run_count <= 1u, ^CGFloat(NSAttributedString *sub) {
          if (sub == nil || sub.length == 0u) return 0.0;
          CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)sub);
          if (line == nullptr) return 0.0;
          const double adv = CTLineGetTypographicBounds(line, nullptr, nullptr, nullptr);
          const double ws = CTLineGetTrailingWhitespaceWidth(line);
          CFRelease(line);
          return static_cast<CGFloat>(std::ceil(std::max(0.0, adv - ws)));
        });
      } else if (max_width > 0.0f && std::isfinite(max_width)) {
        limit = static_cast<CGFloat>(max_width);
      }
    }
    const CGSize bounds = attributed_text_size(attr, limit, para->max_lines);
    *out_width = static_cast<float>(std::ceil(bounds.width));
    *out_height = static_cast<float>(std::ceil(bounds.height));
  }
}

uint32_t native_paragraph_hit_test(void *ctx, const NvTextParagraphView *para, float box_width, float x, float y) {
  (void)ctx;
  if (para == nullptr || para->text.ptr == nullptr || para->text.len == 0u || para->runs == nullptr ||
      para->run_count == 0u || !std::isfinite(x) || !std::isfinite(y) || x < 0.0f || y < 0.0f) return 0u;
  @autoreleasepool {
    std::vector<NvAppleRunUtf16Range> ranges(para->run_count);
    size_t count = ranges.size();
    NSMutableAttributedString *attr = nv_apple_text_ns_paragraph(para, false, true, ranges.data(), &count);
    if (attr.length == 0u || count == 0u) return 0u;
    const CGFloat width = std::isfinite(box_width) && box_width > 0.0f
                              ? static_cast<CGFloat>(box_width)
                              : std::ceil(attributed_text_size(attr, CGFLOAT_MAX, para->max_lines).width);
    NvAppleTextLayout *layout = [NvAppleTextLayout cachedLayoutForText:attr width:width maxLines:para->max_lines];
    const NSUInteger u16 = [layout characterIndexAtPoint:CGPointMake(x, y)];
    if (u16 == NSNotFound) return 0u;
    for (size_t i = 0u; i < count; ++i) {
      if (u16 >= ranges[i].start && u16 < ranges[i].end) return ranges[i].hidden ? 0u : ranges[i].node_id;
    }
    return 0u;
  }
}

void apply_corner_radius(CALayer *layer, float border_radius, CGSize box) {
  const CGFloat radius = std::fmax(0.0, std::fmin(static_cast<CGFloat>(border_radius), std::fmin(box.width, box.height) * 0.5));
  if (layer != nil && layer.cornerRadius != radius) layer.cornerRadius = radius;
}

static char kNvOutlineLayerKey;
static char kNvLayerStyleCacheKey;
static NSString *const kNvOutlineSublayerName = @"nv.outline";
static NSString *const kNvOutlineSiblingName = @"nv.outline.sibling";

NvAppliedLayerStyle *applied_layer_style(CALayer *layer) {
  return static_cast<NvAppliedLayerStyle *>(objc_getAssociatedObject(layer, &kNvLayerStyleCacheKey));
}

void remove_layer_style(CALayer *layer) {
  if (layer == nil) return;
  remove_outline_layer(layer);
  clear_layer_masks(layer);
  [applied_layer_style(layer) removePaint];
  if (objc_getAssociatedObject(layer, &kNvLayerStyleCacheKey) != nil) {
    objc_setAssociatedObject(layer, &kNvLayerStyleCacheKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
}

bool prepare_view_for_recycle(NodeKind kind, NvPlatformView *_Nullable view) {
  if (view == nil || (kind != NodeKind::Container && kind != NodeKind::Text)) return false;
  if (kind == NodeKind::Container) {
    if (![view isMemberOfClass:[NvAppleContainerView class]]) return false;
  } else {
#if TARGET_OS_OSX
    if (![view isMemberOfClass:[NvAppleStaticTextView class]]) return false;
    [(NvAppleStaticTextView *)view nvEndTextSelection];
#else
    if ([view isKindOfClass:[UITextView class]] || ![view conformsToProtocol:@protocol(NvRecyclableTextView)]) {
      return false;
    }
#endif
  }
  if (view.gestureRecognizers.count > 0u) {
    NSArray *recognizers = [view.gestureRecognizers copy];
    for (id gr in recognizers) {
      if ([NSStringFromClass([gr class]) isEqualToString:@"NvAppleNodePressRecognizer"]) {
        [view removeGestureRecognizer:gr];
      } else {
        return false;
      }
    }
  }
  if (view.subviews.count > 0u) {
    NSArray<NvPlatformView *> *subs = [view.subviews copy];
    for (NvPlatformView *sv in subs) [sv removeFromSuperview];
  }
  CALayer *layer = view.layer;
  if (layer != nil && layer.sublayers.count > 0u) return false;
  if (layer != nil) {
    if (layer.animationKeys.count > 0u) [layer removeAllAnimations];
    if (layer.backgroundColor != nil) layer.backgroundColor = nil;
    if (layer.borderColor != nil) layer.borderColor = nil;
    if (layer.borderWidth != 0.0) layer.borderWidth = 0.0;
    if (layer.cornerRadius != 0.0) layer.cornerRadius = 0.0;
    if (@available(macOS 10.15, iOS 13.0, *)) {
      if (layer.cornerCurve != kCACornerCurveCircular) layer.cornerCurve = kCACornerCurveCircular;
    }
    if (layer.masksToBounds) layer.masksToBounds = NO;
    if (layer.opacity != 1.0f) layer.opacity = 1.0f;
    if (layer.zPosition != 0.0) layer.zPosition = 0.0;
    clear_layer_masks(layer);
    reset_layer_filters_for_recycle(layer);
    if (layer.shadowOpacity != 0.0f) layer.shadowOpacity = 0.0f;
    if (layer.shadowPath != nil) layer.shadowPath = nil;
  }
  set_view_transform(view, nv::host::Transform2D{});
  if (!CGRectIsEmpty(view.frame)) view.frame = CGRectZero;
  if (view.hidden) view.hidden = NO;
#if !TARGET_OS_OSX
  if (!view.userInteractionEnabled) view.userInteractionEnabled = YES;
  if (view.alpha != 1.0) view.alpha = 1.0;
  if (view.accessibilityViewIsModal) view.accessibilityViewIsModal = NO;
  if (view.accessibilityElementsHidden) view.accessibilityElementsHidden = NO;
  if ([view isFirstResponder]) [view resignFirstResponder];
#endif
  if (kind == NodeKind::Container) {
    NvAppleContainerView *c = (NvAppleContainerView *)view;
    c.nvNodeId = 0u;
    c.nvFocusHost = nil;
    c.nvFocusable = NO;
    c.nvKeepFocusOnPress = NO;
    c.nvVisibilityHidden = NO;
    c.nvPointerEventsNone = NO;
    c.nvHasClipPath = NO;
    c.nvHasBoxShape = NO;
  } else if ([view conformsToProtocol:@protocol(NvRecyclableTextView)]) {
    [(id<NvRecyclableTextView>)view nvResetForRecycle];
  }
  reset_node_accessibility_for_recycle(view);
  return true;
}

CALayer *sibling_host(CALayer *layer) {
#if TARGET_OS_OSX
  // The view hierarchy changes immediately. Its backing layers can still belong to
  // the previous parent until AppKit displays the next frame.
  if ([layer.delegate isKindOfClass:[NSView class]]) {
    NSView *parent = ((NSView *)layer.delegate).superview;
    if (parent != nil && parent.layer == nil) parent.wantsLayer = YES;
    return parent.layer;
  }
#endif
  return layer.superlayer;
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
      if (layer.superlayer == host) [host insertSublayer:outline above:layer];
      else [host addSublayer:outline];
    } else if (layer.superlayer == host) {
      NSArray<CALayer *> *subs = host.sublayers;
      const NSUInteger li = [subs indexOfObjectIdenticalTo:layer];
      const NSUInteger oi = [subs indexOfObjectIdenticalTo:outline];
      if (li != NSNotFound && oi != NSNotFound && oi < li) {
        [outline removeFromSuperlayer];
        [host insertSublayer:outline above:layer];
      }
    }
    mirror_layer_geometry(outline, layer);
    sync_y_down_geometry(outline, host);
  } else {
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
    [outline removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvOutlineLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  NvAppliedLayerStyle *cached = applied_layer_style(layer);
  if (cached != nil) {
    cached->outlineRgba = 0u;
    cached->outlineWidth = 0.0f;
  }
}

void apply_common_layer_style(CALayer *layer, const NodeStyle &style, CGSize box, bool paints_content) {
  if (layer == nil) return;
  NvAppliedLayerStyle *cached = applied_layer_style(layer);
  const bool init = cached != nil;
  if (!init) {
    cached = [[NvAppliedLayerStyle alloc] init];
    objc_setAssociatedObject(layer, &kNvLayerStyleCacheKey, cached, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  const bool boxChanged = !init || !CGSizeEqualToSize(cached->box, box);
  const bool hasShape = !style.border_shape_bytes.empty();
  const bool shapeResUnchanged = init && style.scene_epoch != 0u && cached->sceneEpoch == style.scene_epoch &&
                                 cached->borderShapeRes == style.border_shape_res && !style.border_shape_dirty;
  const bool shapeChanged = !shapeResUnchanged &&
                            (!init || !std::ranges::equal(cached->borderShapeBytes, style.border_shape_bytes));
  const bool radiusChanged = boxChanged || shapeChanged || cached->borderRadius != style.border_radius;
  const bool shadowsChanged = !init || cached->boxShadows != style.box_shadows;
  const bool gradientChanged = !init || cached->backgroundGradient != style.background_gradient;
  const bool bgChanged = gradientChanged || cached->backgroundRgba != style.background_rgba ||
                         cached->backgroundWideColor != style.background_wide_color;
  const auto &rb = style.resolved_borders;
  const bool simpleUniformSolidBorder = !hasShape && rb.is_uniform_border() &&
                                        rb.sides[0].style == NV_BORDER_STYLE_SOLID && rb.sides[0].visible();
  const float borderWidth = simpleUniformSolidBorder ? rb.sides[0].width : 0.0f;
  const bool bordersChanged = !init || cached->resolvedBorders != rb || cached->borderStyle != style.border_style;
  const bool borderChanged = bordersChanged || cached->borderWidth != borderWidth || cached->borderRgba != style.border_rgba;
  const bool clipsChanged = !init || cached->clipsChildren != style.clips_children;

  const bool clipResUnchanged = init && style.scene_epoch != 0u && cached->sceneEpoch == style.scene_epoch &&
                                cached->clipPathRes == style.clip_path_res && !style.clip_path_dirty;
  const bool clipPathChanged = !clipResUnchanged &&
                               (!init || !std::ranges::equal(cached->clipPathBytes, style.clip_path_bytes));
  if (boxChanged || clipPathChanged) apply_clip_path_mask(layer, style.clip_path_bytes, box);
  const bool maskResUnchanged = init && style.scene_epoch != 0u && cached->sceneEpoch == style.scene_epoch &&
                                cached->maskImageRes == style.mask_image_res && !style.mask_image_dirty;
  const bool maskImageChanged = !maskResUnchanged &&
                                (!init || !std::ranges::equal(cached->maskImageBytes, style.mask_image_bytes));
  if (boxChanged || maskImageChanged) apply_mask_image_mask(layer, style.mask_image_bytes, box);
  // Without a clip path the shaped background can sit outside the padding-box mask.
  const bool hasClipPath = !style.clip_path_bytes.empty();  // `Nodes.mm` keeps only active shapes
  if (boxChanged || shapeChanged || clipsChanged || borderChanged || clipPathChanged) {
    apply_box_shape_mask(layer, style.border_shape_bytes, style.clips_children, hasClipPath ? 0.0f : borderWidth, box);
  }
  // Sublayers cover a layer's own contents, including text and drawRect: output.
  const bool paintAsSibling = paints_content || (hasShape && layer.mask != nil && !hasClipPath);
  const bool hostChanged = !init || cached->paintAsSibling != paintAsSibling;

  // A shaped paint group and a rectangular gradient are mutually exclusive.
  if (cached->borderShapeBytes.empty() != style.border_shape_bytes.empty()) [cached removePaint];
  // Skip CALayer geometry/color mutations when only opacity or z-index changed (RN #59170).
  if (hasShape) {
    if (shapeChanged) {
      layer.backgroundColor = nil;
      layer.cornerRadius = 0.0;
      layer.borderWidth = 0.0;
      layer.masksToBounds = NO;
    }
  } else {
    if (radiusChanged) apply_corner_radius(layer, style.border_radius, box);
    if (borderChanged || shapeChanged) {
      layer.borderWidth = static_cast<CGFloat>(borderWidth);
      if (simpleUniformSolidBorder) layer.borderColor = color_from_rgba(rb.sides[0].color).CGColor;
    }
    if (clipsChanged || shapeChanged) layer.masksToBounds = style.clips_children;
  }
  if (clipPathChanged) cached->clipPathBytes.assign(style.clip_path_bytes.begin(), style.clip_path_bytes.end());
  if (maskImageChanged) cached->maskImageBytes.assign(style.mask_image_bytes.begin(), style.mask_image_bytes.end());
  cached->sceneEpoch = style.scene_epoch;
  cached->clipPathRes = style.clip_path_res;
  cached->borderShapeRes = style.border_shape_res;
  cached->maskImageRes = style.mask_image_res;
  cached->backgroundRgba = style.background_rgba;
  cached->backgroundWideColor = style.background_wide_color;
  if (gradientChanged) cached->backgroundGradient = style.background_gradient;
  cached->borderWidth = borderWidth;
  cached->borderStyle = style.border_style;
  cached->borderRgba = style.border_rgba;
  cached->resolvedBorders = rb;
  cached->clipsChildren = style.clips_children;
  cached->paintAsSibling = paintAsSibling;
  if (shapeChanged) cached->borderShapeBytes.assign(style.border_shape_bytes.begin(), style.border_shape_bytes.end());
  if (shadowsChanged) cached->boxShadows = style.box_shadows;

  const bool curveChanged = !init || cached->cornerCurve != style.corner_curve;
  if (curveChanged) {
    if (@available(macOS 10.15, iOS 13.0, *)) {
      layer.cornerCurve = style.corner_curve == NV_CORNER_CURVE_CONTINUOUS ? kCACornerCurveContinuous : kCACornerCurveCircular;
    }
    cached->cornerCurve = style.corner_curve;
  }
  if (boxChanged || bordersChanged || shapeChanged || radiusChanged || curveChanged) {
    apply_custom_borders_layer(layer, style, box);
  }
  const float nextOpacity = style.visible ? style.opacity : 0.0f;
  const bool opacityChanged = layer.opacity != nextOpacity;
  if (opacityChanged) layer.opacity = nextOpacity;
  apply_layer_filters(layer, style, box);
  apply_layer_blend_mode(layer, style.mix_blend_mode);
  const CGFloat nextZ = static_cast<CGFloat>(style.z_index);
  const bool zChanged = layer.zPosition != nextZ;
  if (zChanged) layer.zPosition = nextZ;

  cached->box = box;
  const bool paintChanged = hasShape ? boxChanged || borderChanged || shadowsChanged
                                     : cached->paintHostLayer != nil && (radiusChanged || curveChanged);
  if (bgChanged || shapeChanged || paintChanged || hostChanged || (paintAsSibling && clipPathChanged)) {
    apply_box_paint(layer, cached, gradientChanged || shapeChanged);
  }

  const bool ringDirty = boxChanged || clipsChanged || curveChanged || shapeChanged || clipPathChanged || hostChanged
      || cached->borderRadius != style.border_radius || bordersChanged;
  if (ringDirty) {
    apply_focus_ring_layer(layer, style, box);
  }
  const bool outlineDirty = boxChanged || clipsChanged || curveChanged || shapeChanged || clipPathChanged || hostChanged
      || cached->borderRadius != style.border_radius
      || cached->outlineRgba != style.outline_rgba
      || cached->outlineWidth != style.outline_width
      || cached->outlineOffset != style.outline_offset
      || cached->outlineStyle != style.outline_style;
  cached->borderRadius = style.border_radius;

  if (!outlineDirty) {
    if (opacityChanged || zChanged) sync_outline_layer_host(layer);
    return;
  }

  cached->outlineRgba = style.outline_rgba;
  cached->outlineWidth = style.outline_width;
  cached->outlineOffset = style.outline_offset;
  cached->outlineStyle = style.outline_style;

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
  const auto ensure_outline = [&]() {
    if (outline == nil) {
      outline = [CAShapeLayer layer];
      outline.masksToBounds = NO;
      outline.actions = paint_layer_actions();
      objc_setAssociatedObject(layer, &kNvOutlineLayerKey, outline, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    const bool protrudes = (style.outline_offset + style.outline_width) > 0.0f;
    outline.name = ((style.clips_children || layer.mask != nil) && protrudes) ? kNvOutlineSiblingName : kNvOutlineSublayerName;
  };
  const bool outlineEnabled = style.outline_style != NV_BORDER_STYLE_NONE && (style.outline_rgba >> 24u) != 0u && style.outline_width > 0.0f;
  if (hasShape && outlineEnabled) {
    ensure_outline();
    if (configure_box_shape_outline_layer(outline, style, box)) sync_outline_layer_host(layer);
    else {
      [outline removeFromSuperlayer];
      objc_setAssociatedObject(layer, &kNvOutlineLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    return;
  }
  const auto shape = nv::host::outline_stroke_shape(
      0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height),
      style.border_radius, style.outline_width, style.outline_offset);
  if (outlineEnabled && !shape.empty()) {
    ensure_outline();
    outline.fillColor = nil;
    if (style.outline_style == NV_BORDER_STYLE_DOUBLE && shape.stroke_width >= nv::host::kBorderDoubleMinWidth) {
      const float bw = shape.stroke_width / 3.0f;
      CGMutablePathRef dp = CGPathCreateMutable();
      for (float off : {style.outline_offset, style.outline_offset + style.outline_width - bw}) {
        const auto s2 = nv::host::outline_stroke_shape(0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height), style.border_radius, bw, off);
        if (!s2.empty()) {
          CGPathRef sub = create_rrect_path(CGRectMake(s2.x, s2.y, s2.width, s2.height), s2.radius, style.corner_curve);
          CGPathAddPath(dp, nullptr, sub);
          CGPathRelease(sub);
        }
      }
      outline.path = dp;
      CGPathRelease(dp);
      outline.lineWidth = static_cast<CGFloat>(bw);
      outline.lineDashPattern = nil;
    } else {
      CGPathRef p = create_rrect_path(CGRectMake(shape.x, shape.y, shape.width, shape.height), shape.radius, style.corner_curve);
      outline.path = p;
      CGPathRelease(p);
      outline.lineWidth = static_cast<CGFloat>(shape.stroke_width);
      apply_border_dash_pattern(outline, style.outline_style, shape.stroke_width);
    }
    outline.strokeColor = color_from_rgba(style.outline_rgba).CGColor;
    sync_outline_layer_host(layer);
  } else if (outline != nil) {
    [outline removeFromSuperlayer];
    objc_setAssociatedObject(layer, &kNvOutlineLayerKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
}

void draw_styled_text_rule(CGContextRef ctx, CGFloat x0, CGFloat x1, CGFloat y, uint8_t style, CGFloat thickness) {
  if (x1 <= x0) return;
  CGContextSaveGState(ctx);
  CGContextSetLineWidth(ctx, thickness);
  if (style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
    const CGFloat off = std::max<CGFloat>(1.5, thickness * 1.4) * 0.5;
    CGContextMoveToPoint(ctx, x0, y - off); CGContextAddLineToPoint(ctx, x1, y - off);
    CGContextMoveToPoint(ctx, x0, y + off); CGContextAddLineToPoint(ctx, x1, y + off);
  } else if (style == NV_TEXT_DECORATION_STYLE_DOTTED || style == NV_TEXT_DECORATION_STYLE_DASHED) {
    const CGFloat pat[2] = {style == NV_TEXT_DECORATION_STYLE_DOTTED ? thickness : thickness * 4.0,
                            style == NV_TEXT_DECORATION_STYLE_DOTTED ? thickness * 1.6 : thickness * 2.0};
    CGContextSetLineDash(ctx, 0.0, pat, 2);
    CGContextMoveToPoint(ctx, x0, y); CGContextAddLineToPoint(ctx, x1, y);
  } else if (style == NV_TEXT_DECORATION_STYLE_WAVY) {
    const CGFloat amp = std::max<CGFloat>(1.5, thickness * 1.25), half = std::max<CGFloat>(3.0, thickness * 2.5);
    CGContextMoveToPoint(ctx, x0, y);
    for (CGFloat x = x0, sgn = 1.0; x < x1; sgn = -sgn) {
      const CGFloat nx = std::min(x + half, x1);
      CGContextAddQuadCurveToPoint(ctx, (x + nx) * 0.5, y + sgn * amp, nx, y);
      x = nx;
    }
  } else {
    // Snap a straight rule to whole device rows, so it stays crisp at every backing scale.
    const CGAffineTransform ctm = CGContextGetUserSpaceToDeviceSpaceTransform(ctx);
    if (ctm.b == 0.0 && ctm.c == 0.0 && ctm.d != 0.0) {
      CGRect dev = CGContextConvertRectToDeviceSpace(ctx, CGRectMake(x0, y - thickness * 0.5, x1 - x0, thickness));
      dev.origin.y = std::round(dev.origin.y);
      dev.size.height = std::max<CGFloat>(1.0, std::round(dev.size.height));
      const CGRect user = CGContextConvertRectToUserSpace(ctx, dev);
      y = CGRectGetMidY(user);
      CGContextSetLineWidth(ctx, CGRectGetHeight(user));
    }
    CGContextMoveToPoint(ctx, x0, y); CGContextAddLineToPoint(ctx, x1, y);
  }
  CGContextStrokePath(ctx);
  CGContextRestoreGState(ctx);
}

}  // namespace nv::apple
