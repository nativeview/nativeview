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
  const NSUInteger li = [subs indexOfObjectIdenticalTo:layer], si = [subs indexOfObjectIdenticalTo:paintHostLayer];
  if (li != NSNotFound && si != NSNotFound && si + 1u != li) { [paintHostLayer removeFromSuperlayer]; [host insertSublayer:paintHostLayer below:layer]; }
}
#if TARGET_OS_OSX
- (void)layoutSublayersOfLayer:(CALayer *)sub {
  CALayer *owner = paintOwner;
  if (owner == nil) return;
  if (sub == paintHostLayer) { [self placePaintBelow:owner]; return; }
  if ([sub.name isEqualToString:@"nv.ring.sibling"]) nv::apple::place_sibling_ring_above(owner, sub);
  else if ([sub.name isEqualToString:@"nv.outline.sibling"]) nv::apple::place_sibling_outline_above(owner, sub);
}
- (void)clearPaintOwnerIfUnused {
  if ((paintHostLayer != nil && paintHostLayer.delegate == self) ||
      (siblingRingLayer != nil && siblingRingLayer.delegate == self) ||
      (siblingOutlineLayer != nil && siblingOutlineLayer.delegate == self)) {
    return;
  }
  paintOwner = nil;
}
#endif
- (void)removePaint {
#if TARGET_OS_OSX
  paintHostLayer.delegate = nil;
  [self clearPaintOwnerIfUnused];
#endif
  [paintHostLayer removeFromSuperlayer]; paintHostLayer = nil; conicGradientLayer = nil;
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
  return NvAppleTextSpec{s.font_family.data(), s.font_family.size(), s.font_size, s.letter_spacing,
      s.font_weight, s.italic, s.line_height_unit, NV_BASE_DIR_AUTO, s.white_space, s.word_break,
      s.overflow_wrap, s.text_decoration_style, s.line_height, s.max_lines, s.text_align,
      s.text_decoration, settings, 0.0};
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
  if (CTFontRef ct = nv_apple_text_copy_font(clean_size, weight, italic, font_family.data(), font_family.size()))
    return (__bridge_transfer NvPlatformFont *)ct;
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
  const NvAppleTextSpec core = to_core_spec(spec, NvAppleFontSettings{axes.data(), pack_settings(spec.font_variations, axes), features.data(), pack_settings(spec.font_features, features)});
  return nv_apple_text_ns_attributes(&core, spec.text_rgba, include_color, for_min_content);
}

NSAttributedString *attributed_text(std::string_view text, const TextSpec &spec) {
  return [[NSAttributedString alloc] initWithString:nsstring_from_utf8_or_empty(text) attributes:text_attributes(spec, true, false)];
}

NSAttributedString *attributed_string_for_paragraph(const NvTextParagraphView &para) {
  if (!para.text.ptr || para.text.len == 0u) return nil;
  NSMutableAttributedString *out = nv_apple_text_ns_paragraph(&para, false, true, nullptr, nullptr);
  return out.length > 0u ? out : nil;
}

static CGFloat resolve_paragraph_limit(const NvTextParagraphView *para, NSAttributedString *attr, float max_width) {
  const NvAppleTextWrap wrap = nv_apple_text_wrap_resolve(para->white_space, para->word_break, para->overflow_wrap);
  const bool is_min = max_width == 0.0f;
  const NvAppleTextWrap probe = is_min ? nv_apple_text_wrap_min_content(wrap) : wrap;
  if (probe == NV_APPLE_TEXT_WRAP_NONE) return CGFLOAT_MAX;
  if (is_min) {
    return nv_apple_text_min_content_width(attr, probe, para->run_count <= 1u, ^CGFloat(NSAttributedString *sub) {
      if (sub == nil || sub.length == 0u) return 0.0;
      CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)sub);
      if (line == nullptr) return 0.0;
      const double adv = CTLineGetTypographicBounds(line, nullptr, nullptr, nullptr);
      const double ws = CTLineGetTrailingWhitespaceWidth(line);
      CFRelease(line);
      return static_cast<CGFloat>(std::ceil(std::max(0.0, adv - ws)));
    });
  }
  return (max_width > 0.0f && std::isfinite(max_width)) ? static_cast<CGFloat>(max_width) : CGFLOAT_MAX;
}

void native_paragraph_measure(void *ctx, const NvTextParagraphView *para, float max_width,
                              float *out_width, float *out_height) {
  (void)ctx; *out_width = 0.0f; *out_height = 0.0f;
  if (!para || !para->text.ptr || para->text.len == 0u) return;
  @autoreleasepool {
    const bool is_min = max_width == 0.0f;
    NSMutableAttributedString *attr = nv_apple_text_ns_paragraph(para, is_min, !is_min, nullptr, nullptr);
    if (attr.length == 0u) return;
    const CGSize bounds = attributed_text_size(attr, resolve_paragraph_limit(para, attr, max_width), para->max_lines);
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

void native_paragraph_layout_placeholders(
    void *ctx, const NvTextParagraphView *para, float max_width,
    NvPlaceholderLayout *out_places, uint32_t out_cap,
    uint32_t *out_count, float *out_width, float *out_height) {
  (void)ctx;
  if (out_count) *out_count = 0u;
  if (out_width) *out_width = 0.0f;
  if (out_height) *out_height = 0.0f;
  if (!para || !para->text.ptr || para->text.len == 0u || !para->runs || para->run_count == 0u) return;
  @autoreleasepool {
    const bool is_min = max_width == 0.0f;
    std::vector<NvAppleRunUtf16Range> ranges(para->run_count);
    size_t count = ranges.size();
    NSMutableAttributedString *attr = nv_apple_text_ns_paragraph(para, is_min, !is_min, ranges.data(), &count);
    if (attr.length == 0u) return;
    const CGFloat limit = resolve_paragraph_limit(para, attr, max_width);
    NvAppleTextLayout *layout = [NvAppleTextLayout cachedLayoutForText:attr width:limit maxLines:para->max_lines];
    const CGSize sz = layout.size;
    if (out_width) *out_width = static_cast<float>(std::ceil(sz.width));
    if (out_height) *out_height = static_cast<float>(std::ceil(sz.height));
    uint32_t written = 0u;
    for (uint32_t ri = 0u, rangeIdx = 0u; ri < para->run_count && rangeIdx < count && written < out_cap && out_places; ++ri) {
      const NvTextRun &r = para->runs[ri];
      const bool isPh = (r.run_flags & (1u << 0u)) != 0u;
      if (!isPh && (r.text_len == 0u || static_cast<size_t>(r.text_off) + r.text_len > para->text.len)) continue;
      const NvAppleRunUtf16Range &rg = ranges[rangeIdx++];
      if (!isPh) continue;
      const CGRect box = [layout placeholderRectForCharacterIndex:rg.start];
      if (CGRectIsNull(box)) continue;
      const float pw = (std::isfinite(r.font_size) && r.font_size > 0.0f) ? r.font_size : 0.0f;
      const float ph = (std::isfinite(r.line_height) && r.line_height > 0.0f) ? r.line_height : 0.0f;
      out_places[written++] = NvPlaceholderLayout{r.node_id, static_cast<float>(box.origin.x), static_cast<float>(box.origin.y), pw, ph};
    }
    if (out_count) *out_count = written;
  }
}

void apply_corner_radius(CALayer *layer, float border_radius, CGSize box) {
#if !TARGET_OS_OSX
  if ([layer.delegate isKindOfClass:[UIVisualEffectView class]]) return;
#endif
  const CGFloat radius = std::fmax(0.0, std::fmin(static_cast<CGFloat>(border_radius), std::fmin(box.width, box.height) * 0.5));
  if (layer != nil && layer.cornerRadius != radius) layer.cornerRadius = radius;
}

static char kNvLayerStyleCacheKey;

NvAppliedLayerStyle *applied_layer_style(CALayer *layer) { return static_cast<NvAppliedLayerStyle *>(objc_getAssociatedObject(layer, &kNvLayerStyleCacheKey)); }

void remove_layer_style(CALayer *layer) {
  if (layer == nil) return;
  remove_outline_layer(layer); clear_layer_masks(layer);
  [applied_layer_style(layer) removePaint];
  if (objc_getAssociatedObject(layer, &kNvLayerStyleCacheKey) != nil) objc_setAssociatedObject(layer, &kNvLayerStyleCacheKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

bool prepare_view_for_recycle(NodeKind kind, NvPlatformView *_Nullable view) {
  if (view == nil || (kind != NodeKind::Container && kind != NodeKind::Text)) return false;
  if (kind == NodeKind::Container) { if (![view isMemberOfClass:[NvAppleContainerView class]]) return false; }
  else {
#if TARGET_OS_OSX
    if (![view isMemberOfClass:[NvAppleStaticTextView class]]) return false;
    [(NvAppleStaticTextView *)view nvEndTextSelection];
#else
    if ([view isKindOfClass:[UITextView class]] || ![view conformsToProtocol:@protocol(NvRecyclableTextView)]) return false;
#endif
  }
  if (view.gestureRecognizers.count > 0u) {
    for (id gr in [view.gestureRecognizers copy]) {
      if ([NSStringFromClass([gr class]) isEqualToString:@"NvAppleNodePressRecognizer"]) [view removeGestureRecognizer:gr];
      else return false;
    }
  }
  if (view.subviews.count > 0u) { for (NvPlatformView *sv in [view.subviews copy]) [sv removeFromSuperview]; }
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
    c.nvNodeId = 0u; c.nvFocusHost = nil; c.nvFocusable = NO; c.nvKeepFocusOnPress = NO;
    c.nvVisibilityHidden = NO; c.nvPointerEventsNone = NO; c.nvHasClipPath = NO; c.nvHasBoxShape = NO;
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

void apply_common_layer_style(CALayer *layer, const NodeStyle &style, CGSize box, bool paints_content) {
  if (layer == nil) return;
#if !TARGET_OS_OSX
  if ([layer.delegate isKindOfClass:[UIVisualEffectView class]]) {
    const float op = style.visible ? style.opacity : 0.0f; if (layer.opacity != op) layer.opacity = op;
    if (layer.zPosition != 0.0) layer.zPosition = 0.0;
    return;
  }
  restore_uikit_ci_originals(layer);
#endif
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
  const bool simpleUniformSolidBorder = !hasShape && !rb.has_dash && rb.is_uniform_border() &&
                                        rb.sides[0].style == NV_BORDER_STYLE_SOLID && rb.sides[0].visible();
  const float borderWidth = simpleUniformSolidBorder ? rb.sides[0].width : 0.0f;
  const auto effSide = [](const nv::host::ResolvedSideBorder &s) noexcept {
    return (s.style == NV_BORDER_STYLE_NONE || !std::isfinite(s.width) || !(s.width > 0.0f)) ? 0.0f : s.width;
  };
  const std::array<float, 4> shapeSideInsets = hasShape
      ? std::array<float, 4>{effSide(rb.sides[0]), effSide(rb.sides[1]), effSide(rb.sides[2]), effSide(rb.sides[3])}
      : std::array<float, 4>{0.0f, 0.0f, 0.0f, 0.0f};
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
  // Clip children to the padding shape (`border_shape` inset by per-side border widths) even when
  // `clip-path` is also active; shaped border/background paint lives in the sibling host layer
  // (masked by `clip-path`/`mask-image` only) so uniform and per-side borders stay crisp.
  if (boxChanged || shapeChanged || clipsChanged || borderChanged || clipPathChanged) {
    apply_box_shape_mask_insets(layer, style.border_shape_bytes, style.clips_children, shapeSideInsets, box);
  }
  // Sublayers cover a layer's own contents, including text and drawRect: output.
  const bool hasOuterShadows = std::any_of(
      style.box_shadows.begin(), style.box_shadows.end(),
      [](const nv::host::BoxShadow &s) { return !s.inset && (s.color >> 24u) != 0u; });
  const bool paintAsSibling = paints_content ||
                              (hasShape && style.clips_children) ||
                              (!hasShape && hasOuterShadows && style.clips_children);
  const bool hostChanged = !init || cached->paintAsSibling != paintAsSibling;

  // A shaped/shadow paint group and a rectangular gradient are mutually exclusive.
  if (cached->borderShapeBytes.empty() != style.border_shape_bytes.empty() ||
      cached->boxShadows.empty() != style.box_shadows.empty()) {
    [cached removePaint];
  }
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
    const bool filterSpills = !style.filter.empty() && nv::host::filter_paint_outset(style.filter) > 0.0f;
    const BOOL wantMask = (style.clips_children && !filterSpills) ? YES : NO;
    if (clipsChanged || shapeChanged || layer.masksToBounds != wantMask) layer.masksToBounds = wantMask;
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
  apply_layer_blend_mode(layer, style.mix_blend_mode);
  // Managed node views stack via subview order (`stack_views`); keep `zPosition == 0.0`.
  const bool zChanged = layer.zPosition != 0.0;
  if (zChanged) layer.zPosition = 0.0;

  cached->box = box;
  const bool borderRadiusChanged = !init || cached->borderRadius != style.border_radius;
  cached->borderRadius = style.border_radius;
  const bool hasShadows = !cached->boxShadows.empty();
  const bool paintChanged = hasShape
      ? (boxChanged || borderChanged || shadowsChanged)
      : (shadowsChanged ||
         (hasShadows && (boxChanged || radiusChanged || curveChanged || borderChanged)) ||
         (cached->paintHostLayer != nil && (radiusChanged || curveChanged)));
  if (bgChanged || shapeChanged || paintChanged || hostChanged ||
      (paintAsSibling && (clipPathChanged || maskImageChanged))) {
    apply_box_paint(layer, cached, gradientChanged || shapeChanged);
  }

  const bool ringDirty = boxChanged || clipsChanged || curveChanged || shapeChanged || clipPathChanged
      || maskImageChanged || hostChanged || borderRadiusChanged || bordersChanged;
  if (ringDirty) {
    apply_focus_ring_layer(layer, style, box);
  }
  const bool outlineDirty = boxChanged || clipsChanged || curveChanged || shapeChanged || clipPathChanged
      || maskImageChanged || hostChanged
      || borderRadiusChanged
      || cached->outlineRgba != style.outline_rgba
      || cached->outlineWidth != style.outline_width
      || cached->outlineOffset != style.outline_offset
      || cached->outlineStyle != style.outline_style;

  if (!outlineDirty) {
    if (opacityChanged || zChanged) sync_outline_layer_host(layer);
    apply_layer_filters(layer, style, box);
    return;
  }

  cached->outlineRgba = style.outline_rgba;
  cached->outlineWidth = style.outline_width;
  cached->outlineOffset = style.outline_offset;
  cached->outlineStyle = style.outline_style;

  apply_outline_layer(layer, style, box, hasShape);
  apply_layer_filters(layer, style, box);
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
