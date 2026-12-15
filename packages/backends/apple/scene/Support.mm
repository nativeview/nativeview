#import "LayerStyle.h"
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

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
}
- (BOOL)needsGradientLayer {
  return backgroundGradient && backgroundGradient->stops.size() > 1u &&
         (backgroundGradient->kind != nv::host::BackgroundFill::Kind::Radial || backgroundGradient->radius > 0.0f);
}
@end

namespace nv::apple {

namespace {

size_t pack_variation_axes(std::span<const nv::host::FontVariationAxis> src,
                           std::array<NvFontVariationAxis, nv::host::kMaxFontVariationAxes> &dst) noexcept {
  const size_t n = std::min(src.size(), dst.size());
  for (size_t i = 0u; i < n; ++i) {
    dst[i] = NvFontVariationAxis{src[i].tag_be_u32, src[i].value};
  }
  return n;
}

NvAppleTextSpec to_core_spec(const TextSpec &s, const NvFontVariationAxis *axes, size_t axis_count) noexcept {
  return NvAppleTextSpec{
      s.font_family.data(), s.font_family.size(), s.font_size, s.letter_spacing,
      s.font_weight, s.italic, s.line_height_unit, NV_BASE_DIR_AUTO, s.white_space,
      s.word_break, s.overflow_wrap, s.line_height, s.max_lines, s.text_align, s.text_decoration,
      axis_count > 0u ? axes : nullptr, axis_count,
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
                  s.line_height, s.max_lines, s.text_align, s.text_decoration, s.white_space, s.word_break,
                  s.overflow_wrap, s.text_rgba, s.font_variations};
}

NSLineBreakMode line_break_mode_for(const TextSpec &spec, bool for_min_content) noexcept {
  return nv_apple_text_ns_line_break_mode(spec.white_space, spec.word_break, spec.overflow_wrap, for_min_content);
}

NSDictionary<NSAttributedStringKey, id> *text_attributes(const TextSpec &spec, bool include_color, bool for_min_content) {
  std::array<NvFontVariationAxis, nv::host::kMaxFontVariationAxes> axes{};
  const size_t axis_count = pack_variation_axes(spec.font_variations, axes);
  const NvAppleTextSpec core = to_core_spec(spec, axes.data(), axis_count);
  return nv_apple_text_ns_attributes(&core, spec.text_rgba, include_color, for_min_content);
}

NSAttributedString *attributed_text(std::string_view text, const TextSpec &spec) {
  return [[NSAttributedString alloc] initWithString:nsstring_from_utf8_or_empty(text) attributes:text_attributes(spec, true, false)];
}

NSAttributedString *attributed_string_for_paragraph(
    const NvTextParagraphView &para, std::span<const nv::host::FontVariationAxis> variations) {
  if (para.text.ptr == nullptr || para.text.len == 0u) return nil;
  std::array<NvFontVariationAxis, nv::host::kMaxFontVariationAxes> axes{};
  const size_t axis_count = pack_variation_axes(variations, axes);
  NSMutableAttributedString *out = nv_apple_text_ns_paragraph_with_variations(
      &para, false, true, axis_count > 0u ? axes.data() : nullptr, axis_count, nullptr, nullptr);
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
        limit = nv_apple_text_min_content_width(attr, probe, para->run_count <= 1u, ^CGFloat(NSAttributedString *sub) {
          return std::ceil(attributed_text_size(sub, CGFLOAT_MAX, 0u).width);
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
  [applied_layer_style(layer) removePaint];
  objc_setAssociatedObject(layer, &kNvLayerStyleCacheKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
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
  } else {
    if (outline.superlayer != layer) {
      [outline removeFromSuperlayer];
      [layer addSublayer:outline];
    }
    if (!CGRectEqualToRect(outline.frame, CGRectZero)) outline.frame = CGRectZero;
    if (outline.opacity != 1.0f) outline.opacity = 1.0f;
    if (outline.hidden != NO) outline.hidden = NO;
    if (outline.zPosition != 10000.0) outline.zPosition = 10000.0;
    if (!CATransform3DEqualToTransform(outline.transform, CATransform3DIdentity)) {
      outline.transform = CATransform3DIdentity;
    }
  }
}

void remove_outline_layer(CALayer *layer) {
  if (layer == nil) return;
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
  const bool shapeChanged = !init || cached->borderShapeBytes != style.border_shape_bytes;
  const bool radiusChanged = boxChanged || shapeChanged || cached->borderRadius != style.border_radius;
  const bool shadowsChanged = !init || cached->boxShadows != style.box_shadows;
  const bool gradientChanged = !init || cached->backgroundGradient != style.background_gradient;
  const bool bgChanged = gradientChanged || cached->backgroundRgba != style.background_rgba ||
                         cached->backgroundWideColor != style.background_wide_color;
  const bool borderVisible = (style.border_rgba >> 24u) != 0u;
  const float borderWidth = borderVisible ? style.border_width : 0.0f;
  const bool borderChanged = !init || cached->borderWidth != borderWidth || cached->borderRgba != style.border_rgba;
  const bool clipsChanged = !init || cached->clipsChildren != style.clips_children;

  const bool clipPathChanged = !init || cached->clipPathBytes != style.clip_path_bytes;
  if (boxChanged || clipPathChanged) apply_clip_path_mask(layer, style.clip_path_bytes, box);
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
      if (borderVisible) layer.borderColor = color_from_rgba(style.border_rgba).CGColor;
    }
    if (clipsChanged || shapeChanged) layer.masksToBounds = style.clips_children;
  }
  if (clipPathChanged) cached->clipPathBytes = style.clip_path_bytes;
  cached->backgroundRgba = style.background_rgba;
  cached->backgroundWideColor = style.background_wide_color;
  if (gradientChanged) cached->backgroundGradient = style.background_gradient;
  cached->borderWidth = borderWidth;
  cached->borderRgba = style.border_rgba;
  cached->clipsChildren = style.clips_children;
  cached->paintAsSibling = paintAsSibling;
  if (shapeChanged) cached->borderShapeBytes = style.border_shape_bytes;
  if (shadowsChanged) cached->boxShadows = style.box_shadows;

  const bool curveChanged = !init || cached->cornerCurve != style.corner_curve;
  if (curveChanged) {
    if (@available(macOS 10.15, iOS 13.0, *)) {
      layer.cornerCurve = style.corner_curve == NV_CORNER_CURVE_CONTINUOUS ? kCACornerCurveContinuous : kCACornerCurveCircular;
    }
    cached->cornerCurve = style.corner_curve;
  }
  const float nextOpacity = style.visible ? style.opacity : 0.0f;
  const bool opacityChanged = layer.opacity != nextOpacity;
  if (opacityChanged) layer.opacity = nextOpacity;
  const CGFloat nextZ = static_cast<CGFloat>(style.z_index);
  const bool zChanged = layer.zPosition != nextZ;
  if (zChanged) layer.zPosition = nextZ;

  cached->box = box;
  const bool paintChanged = hasShape ? boxChanged || borderChanged || shadowsChanged
                                     : cached->paintHostLayer != nil && (radiusChanged || curveChanged);
  if (bgChanged || shapeChanged || paintChanged || hostChanged || (paintAsSibling && clipPathChanged)) {
    apply_box_paint(layer, cached, gradientChanged || shapeChanged);
  }

  const bool outlineDirty = boxChanged || clipsChanged || curveChanged || shapeChanged || clipPathChanged || hostChanged
      || cached->borderRadius != style.border_radius
      || cached->outlineRgba != style.outline_rgba
      || cached->outlineWidth != style.outline_width
      || cached->outlineOffset != style.outline_offset;
  cached->borderRadius = style.border_radius;

  if (!outlineDirty) {
    if (opacityChanged || zChanged) sync_outline_layer_host(layer);
    return;
  }

  cached->outlineRgba = style.outline_rgba;
  cached->outlineWidth = style.outline_width;
  cached->outlineOffset = style.outline_offset;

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
  if (hasShape && (style.outline_rgba >> 24u) != 0u && style.outline_width > 0.0f) {
    ensure_outline();
    if (configure_box_shape_outline_layer(outline, style, box)) sync_outline_layer_host(layer);
    else remove_outline_layer(layer);
    return;
  }
  const auto shape = nv::host::outline_stroke_shape(
      0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height),
      style.border_radius, style.outline_width, style.outline_offset);
  if ((style.outline_rgba >> 24u) != 0u && !shape.empty()) {
    ensure_outline();
    outline.fillColor = nil;
    CGPathRef p = create_rrect_path(CGRectMake(shape.x, shape.y, shape.width, shape.height), shape.radius, style.corner_curve);
    outline.path = p;
    CGPathRelease(p);
    outline.strokeColor = color_from_rgba(style.outline_rgba).CGColor;
    outline.lineWidth = static_cast<CGFloat>(shape.stroke_width);
    sync_outline_layer_host(layer);
  } else if (outline != nil) {
    remove_outline_layer(layer);
  }
}

#if TARGET_OS_OSX
static NSAccessibilityRole appkit_role_for(A11yRole role) {
  switch (role) {
    case A11yRole::Button: return NSAccessibilityButtonRole;
    case A11yRole::Text: return NSAccessibilityStaticTextRole;
    // AppKit defines no constant; `AXHeading` matches WebKit and VoiceOver's heading rotor.
    case A11yRole::Header: return @"AXHeading";
    case A11yRole::TextBox: return NSAccessibilityTextFieldRole;
    case A11yRole::ScrollArea: return NSAccessibilityScrollAreaRole;
    case A11yRole::Image: return NSAccessibilityImageRole;
    case A11yRole::List: return NSAccessibilityListRole;
    case A11yRole::Tree: return NSAccessibilityOutlineRole;
    case A11yRole::TreeItem: return NSAccessibilityRowRole;
    case A11yRole::CheckBox:
    case A11yRole::Switch: return NSAccessibilityCheckBoxRole;
    case A11yRole::Radio: return NSAccessibilityRadioButtonRole;
    case A11yRole::Link: return NSAccessibilityLinkRole;
    case A11yRole::Slider: return NSAccessibilitySliderRole;
    case A11yRole::ProgressBar: return NSAccessibilityProgressIndicatorRole;
    default: return NSAccessibilityGroupRole;
  }
}
#else
static bool uikit_has_interactive_descendant(UIView *view) {
  UIAccessibilityTraits kInteractiveTraits =
      UIAccessibilityTraitButton | UIAccessibilityTraitLink | UIAccessibilityTraitAdjustable;
  if (@available(iOS 17.0, tvOS 17.0, *)) kInteractiveTraits |= UIAccessibilityTraitToggleButton;
  for (UIView *child in view.subviews) {
    if (child.hidden || child.accessibilityElementsHidden) continue;
    if ([child isKindOfClass:[UIControl class]] ||
#if !TARGET_OS_TV
        ([child isKindOfClass:[UITextView class]] && ((UITextView *)child).editable) ||
#endif
        (child.isAccessibilityElement && (child.accessibilityTraits & kInteractiveTraits) != 0u)) {
      return true;
    }
    if (uikit_has_interactive_descendant(child)) return true;
  }
  return false;
}
#endif

void apply_node_accessibility(NvPlatformView *view, NodeKind kind, const NodeSemantics &sem) {
  (void)kind;
  if (view == nil) return;
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)view).nvFocusable = sem.focusable;
    ((NvAppleContainerView *)view).nvKeepFocusOnPress = sem.keep_focus_on_press;
  }
  const bool hasLive = sem.live.has_value() && *sem.live != NV_ARIA_LIVE_OFF;
  const BOOL isElement = !sem.hidden && sem.role != A11yRole::None &&
      (sem.role != A11yRole::Group || sem.has_explicit_label || !sem.hint.empty() || sem.explicit_role ||
       sem.current.has_value() || sem.selected.has_value() || sem.expanded.has_value() || hasLive);
  const bool isSelected = isElement && ((sem.selected.has_value() && *sem.selected == NV_ARIA_TRI_STATE_TRUE) || sem.current.has_value());
  NSString *hintStr = isElement ? nsstring_or_nil_from_utf8(sem.hint) : nil;
  NSString *expStr = (isElement && sem.expanded.has_value())
                         ? (*sem.expanded != NV_ARIA_TRI_STATE_FALSE ? @"expanded" : @"collapsed") : nil;
  NSString *combinedVal = (isElement && sem.has_explicit_value)
                              ? (expStr != nil ? [NSString stringWithFormat:@"%@, %@", nsstring_or_nil_from_utf8(sem.value) ?: @"", expStr]
                                               : (nsstring_or_nil_from_utf8(sem.value) ?: @""))
                              : expStr;
#if TARGET_OS_OSX
  NSString *labelStr = isElement ? nsstring_or_nil_from_utf8(sem.label) : nil;
  view.accessibilityElement = isElement;
  view.accessibilityRole = appkit_role_for(sem.role);
  if (sem.role == A11yRole::Switch) { view.accessibilitySubrole = NSAccessibilitySwitchSubrole; }
  else if ([view.accessibilitySubrole isEqualToString:NSAccessibilitySwitchSubrole]) { view.accessibilitySubrole = nil; }
  view.accessibilityLabel = labelStr;
  view.accessibilityHelp = hintStr;
  view.accessibilityEnabled = !sem.disabled;
  view.accessibilitySelected = isSelected ? YES : NO;
  view.accessibilityDisclosed = (isElement && sem.expanded.has_value() && *sem.expanded != NV_ARIA_TRI_STATE_FALSE) ? YES : NO;
  view.accessibilityRequired = (isElement && sem.required) ? YES : NO;
  view.accessibilityMinValue = (isElement && sem.value_min.has_value()) ? @(*sem.value_min) : nil;
  view.accessibilityMaxValue = (isElement && sem.value_max.has_value()) ? @(*sem.value_max) : nil;
  if (isElement && (sem.role == A11yRole::Slider || sem.role == A11yRole::ProgressBar) && sem.value_now.has_value() && !sem.has_explicit_value) {
    view.accessibilityValue = @(*sem.value_now);
  } else if (isElement && sem.checked.has_value() && !sem.has_explicit_value &&
             (sem.role == A11yRole::CheckBox || sem.role == A11yRole::Switch || sem.role == A11yRole::Radio)) {
    view.accessibilityValue = @(*sem.checked == NV_ARIA_TRI_STATE_TRUE ? 1 : *sem.checked == NV_ARIA_TRI_STATE_MIXED ? 2 : 0);
  } else if (combinedVal != nil) {
    view.accessibilityValue = combinedVal;
  } else if (![view isKindOfClass:[NSTextField class]]) view.accessibilityValue = nil;
#else
  const bool hasLeafSemantics = sem.has_explicit_label || !sem.hint.empty() || sem.focusable || isSelected || sem.expanded.has_value() || hasLive;
  const bool hasSubviews = view.subviews.count > 0u;
  const BOOL isAlwaysContainer =
      (kind == NodeKind::Scroll) || sem.role == A11yRole::None || sem.role == A11yRole::ScrollArea ||
      sem.role == A11yRole::List || sem.role == A11yRole::Tree || [view isKindOfClass:[UIScrollView class]];
  const BOOL isSemanticLeafGroup =
      sem.role == A11yRole::Group && !hasSubviews && hasLeafSemantics;
  const BOOL isLeafOrInteractiveListItem =
      sem.role == A11yRole::ListItem &&
      ((!hasSubviews && hasLeafSemantics) || (sem.focusable && !uikit_has_interactive_descendant(view)));
  const BOOL isContainerRole =
      isAlwaysContainer ||
      (sem.role == A11yRole::Group && !isSemanticLeafGroup) ||
      (sem.role == A11yRole::ListItem && !isLeafOrInteractiveListItem);
  const BOOL isUiKitElement = !sem.hidden && !isContainerRole;
  view.isAccessibilityElement = isUiKitElement;
  if (!isUiKitElement && !sem.hidden) {
    if (sem.role == A11yRole::List || sem.role == A11yRole::Tree) view.accessibilityContainerType = UIAccessibilityContainerTypeList;
    else if (sem.has_explicit_label) view.accessibilityContainerType = UIAccessibilityContainerTypeSemanticGroup;
    else view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
  } else {
    view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
  }
  view.accessibilityElementsHidden = sem.hidden;
  view.accessibilityLabel = (!sem.hidden && (isUiKitElement || sem.has_explicit_label)) ? nsstring_or_nil_from_utf8(sem.label) : nil;
  view.accessibilityHint = isUiKitElement ? hintStr : nil;
  if (isUiKitElement && sem.role == A11yRole::ProgressBar && sem.value_now.has_value() && !sem.has_explicit_value) {
    view.accessibilityValue = [NSString stringWithFormat:@"%g", *sem.value_now];
  } else if (isUiKitElement && sem.checked.has_value() && !sem.has_explicit_value &&
             (sem.role == A11yRole::CheckBox || sem.role == A11yRole::Switch || sem.role == A11yRole::Radio)) {
    view.accessibilityValue = *sem.checked == NV_ARIA_TRI_STATE_TRUE ? @"1" : @"0";
  } else if (isUiKitElement && combinedVal != nil) {
    view.accessibilityValue = combinedVal;
  } else if (![view isKindOfClass:[UIControl class]]) view.accessibilityValue = nil;
  UIAccessibilityTraits traits = UIAccessibilityTraitNone;
  switch (sem.role) {
    case A11yRole::Button:
    case A11yRole::Radio: traits |= UIAccessibilityTraitButton; break;
    case A11yRole::CheckBox:
    case A11yRole::Switch:
      if (@available(iOS 17.0, tvOS 17.0, *)) traits |= UIAccessibilityTraitToggleButton;
      else traits |= UIAccessibilityTraitButton;
      break;
    case A11yRole::Header: traits |= UIAccessibilityTraitHeader; break;
    case A11yRole::Text: traits |= UIAccessibilityTraitStaticText; break;
    case A11yRole::Image: traits |= UIAccessibilityTraitImage; break;
    case A11yRole::Link: traits |= UIAccessibilityTraitLink; break;
    case A11yRole::Slider: traits |= UIAccessibilityTraitAdjustable; break;
    default: break;
  }
  if (sem.disabled) traits |= UIAccessibilityTraitNotEnabled;
  if (isSelected || (sem.role == A11yRole::Radio && sem.checked.has_value() && *sem.checked == NV_ARIA_TRI_STATE_TRUE)) {
    traits |= UIAccessibilityTraitSelected;
  }
  view.accessibilityTraits = traits;
  if ([view isKindOfClass:[UIControl class]]) ((UIControl *)view).enabled = !sem.disabled;
#endif
  update_live_region_announcement(view, sem);
}

static bool dispatch_a11y_key(NvAppleComponentHost *host, uint32_t nodeId, std::string_view key,
                              std::string_view code) {
  if (host == nil || nodeId == 0u) return false;
  nv::host::OwnedEvents evs;
  const uint64_t ts = nv::host::EventFactory::now_us();
  if (!evs.push_key(host.surfaceId, nodeId, ts, NV_INTERACTION_EVENT_KEY_DOWN, key, code, 0u, 0u) ||
      !evs.push_key(host.surfaceId, nodeId, ts, NV_INTERACTION_EVENT_KEY_UP, key, code, 0u, 0u)) {
    return false;
  }
  [host dispatchOwnedEvents:std::move(evs)];
  return true;
}

}  // namespace nv::apple

@implementation NvAppleContainerView (NvAccessibilityActions)
#if TARGET_OS_OSX
- (BOOL)accessibilityPerformPress {
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || self.nvNodeId == 0u || !self.accessibilityEnabled) return NO;
  [host dispatchPressOnNodeId:self.nvNodeId
                            x:static_cast<float>(NSMidX(self.bounds))
                            y:static_cast<float>(NSMidY(self.bounds))];
  return YES;
}

- (BOOL)accessibilityPerformShowMenu {
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || self.nvNodeId == 0u || !self.accessibilityEnabled) return NO;
  nv::host::OwnedEvents evs;
  if (!evs.push_context_menu(host.surfaceId, self.nvNodeId, nv::host::EventFactory::now_us(),
                             static_cast<float>(NSMidX(self.bounds)),
                             static_cast<float>(NSMidY(self.bounds)))) {
    return NO;
  }
  [host dispatchOwnedEvents:std::move(evs)];
  return YES;
}

- (BOOL)accessibilityPerformIncrement {
  if (!self.accessibilityEnabled) return NO;
  return nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowRight", "ArrowRight") ? YES : NO;
}

- (BOOL)accessibilityPerformDecrement {
  if (!self.accessibilityEnabled) return NO;
  return nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowLeft", "ArrowLeft") ? YES : NO;
}

- (void)setAccessibilityValue:(id)value {
  [super setAccessibilityValue:value];
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || host.isReconciling || self.nvNodeId == 0u || !self.accessibilityEnabled) return;
  if (![self.accessibilityRole isEqualToString:NSAccessibilitySliderRole]) return;
  if (![value isKindOfClass:[NSNumber class]]) return;
  const double v = [(NSNumber *)value doubleValue];
  if (!std::isfinite(v)) return;
  uint8_t bytes[8];
  std::memcpy(bytes, &v, sizeof(bytes));
  NSData *payload = [NSData dataWithBytes:bytes length:sizeof(bytes)];
  [host dispatchCustomEvent:@"setnumericvalue"
               payloadBytes:payload
                   onNodeId:self.nvNodeId
                      flags:NV_EVENT_FLAG_NO_BUBBLE];
}
#else
- (BOOL)accessibilityActivate {
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || self.nvNodeId == 0u || (self.accessibilityTraits & UIAccessibilityTraitNotEnabled) != 0u) {
    return NO;
  }
  [host dispatchPressOnNodeId:self.nvNodeId
                            x:static_cast<float>(CGRectGetMidX(self.bounds))
                            y:static_cast<float>(CGRectGetMidY(self.bounds))];
  return YES;
}

- (void)accessibilityIncrement {
  if ((self.accessibilityTraits & UIAccessibilityTraitNotEnabled) != 0u) return;
  (void)nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowRight", "ArrowRight");
}

- (void)accessibilityDecrement {
  if ((self.accessibilityTraits & UIAccessibilityTraitNotEnabled) != 0u) return;
  (void)nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowLeft", "ArrowLeft");
}
#endif
@end
