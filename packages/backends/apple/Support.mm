#import <nv/apple/support.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/text_layout.h>

#import <CoreText/CoreText.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/text_core.h>
#import <objc/runtime.h>

#include <nv/host/runtime_session.hpp>
#include <nv/host/scene_nodes.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

@interface NvAppliedLayerStyle : NSObject {
 @public
  uint32_t backgroundRgba;
  uint32_t borderRgba;
  uint32_t outlineRgba;
  float borderWidth;
  float borderRadius;
  float outlineWidth;
  float outlineOffset;
  CGSize box;
  bool clipsChildren;
  bool initialized;
}
@end

@implementation NvAppliedLayerStyle
@end

namespace nv::apple {

namespace {

NvAppleTextSpec to_core_spec(const TextSpec &s) noexcept {
  return NvAppleTextSpec{
      s.font_family.data(), s.font_family.size(), s.font_size, s.letter_spacing,
      s.font_weight, s.italic, s.line_height_unit, NV_BASE_DIR_AUTO, s.white_space,
      s.word_break, s.overflow_wrap, s.line_height, s.max_lines, s.text_align, s.text_decoration,
  };
}

const NvAppleTextParagraph *as_core_para(const NvTextParagraphView &p) noexcept {
  static_assert(sizeof(NvAppleTextParagraph) == sizeof(NvTextParagraphView));
  return reinterpret_cast<const NvAppleTextParagraph *>(&p);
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
  return [[NvAppleTextLayout alloc] initWithText:text width:limit maxLines:max_lines].size;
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
                  s.overflow_wrap, s.text_rgba};
}

NSLineBreakMode line_break_mode_for(const TextSpec &spec, bool for_min_content) noexcept {
  return nv_apple_text_ns_line_break_mode(spec.white_space, spec.word_break, spec.overflow_wrap, for_min_content);
}

NSDictionary<NSAttributedStringKey, id> *text_attributes(const TextSpec &spec, bool include_color, bool for_min_content) {
  const NvAppleTextSpec core = to_core_spec(spec);
  return nv_apple_text_ns_attributes(&core, spec.text_rgba, include_color, for_min_content);
}

NSAttributedString *attributed_text(std::string_view text, const TextSpec &spec) {
  return [[NSAttributedString alloc] initWithString:nsstring_from_utf8_or_empty(text) attributes:text_attributes(spec, true, false)];
}

NSAttributedString *attributed_string_for_paragraph(const NvTextParagraphView &para) {
  if (para.text.ptr == nullptr || para.text.len == 0u) return nil;
  NSMutableAttributedString *out = nv_apple_text_ns_paragraph(as_core_para(para), false, true, nullptr, nullptr);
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
    NSMutableAttributedString *attr = nv_apple_text_ns_paragraph(as_core_para(*para), is_min, false, nullptr, nullptr);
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
    NSMutableAttributedString *attr = nv_apple_text_ns_paragraph(as_core_para(*para), false, false, ranges.data(), &count);
    if (attr.length == 0u || count == 0u) return 0u;
    const CGFloat width = std::isfinite(box_width) && box_width > 0.0f
                              ? static_cast<CGFloat>(box_width)
                              : std::ceil(attributed_text_size(attr, CGFLOAT_MAX, para->max_lines).width);
    NvAppleTextLayout *layout = [[NvAppleTextLayout alloc] initWithText:attr width:width maxLines:para->max_lines];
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

static NSDictionary<NSString *, id<CAAction>> *nv_outline_no_actions() {
  static NSDictionary<NSString *, id<CAAction>> *actions = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    id<CAAction> none = static_cast<id<CAAction>>(NSNull.null);
    actions = @{
      @"path": none,
      @"strokeColor": none,
      @"lineWidth": none,
      @"position": none,
      @"bounds": none,
      @"frame": none,
      @"hidden": none,
      @"opacity": none,
      @"zPosition": none,
      @"transform": none,
      @"sublayers": none,
    };
  });
  return actions;
}

void sync_outline_layer_host(CALayer *layer) {
  if (layer == nil) return;
  CAShapeLayer *outline = static_cast<CAShapeLayer *>(objc_getAssociatedObject(layer, &kNvOutlineLayerKey));
  if (outline == nil) return;
  const BOOL wantSibling = [outline.name isEqualToString:kNvOutlineSiblingName] && layer.superlayer != nil;
  if (wantSibling) {
    CALayer *host = layer.superlayer;
    if (outline.superlayer != host) {
      [outline removeFromSuperlayer];
      [host insertSublayer:outline above:layer];
    }
    if (!CGRectEqualToRect(outline.frame, layer.frame)) outline.frame = layer.frame;
    if (outline.opacity != layer.opacity) outline.opacity = layer.opacity;
    if (outline.hidden != layer.hidden) outline.hidden = layer.hidden;
    if (outline.zPosition != layer.zPosition) outline.zPosition = layer.zPosition;
    if (!CATransform3DEqualToTransform(outline.transform, layer.transform)) outline.transform = layer.transform;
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
  NvAppliedLayerStyle *cached =
      static_cast<NvAppliedLayerStyle *>(objc_getAssociatedObject(layer, &kNvLayerStyleCacheKey));
  if (cached != nil) {
    cached->outlineRgba = 0u;
    cached->outlineWidth = 0.0f;
  }
}

void apply_common_layer_style(CALayer *layer, const NodeStyle &style, CGSize box) {
  if (layer == nil) return;
  NvAppliedLayerStyle *cached =
      static_cast<NvAppliedLayerStyle *>(objc_getAssociatedObject(layer, &kNvLayerStyleCacheKey));
  if (cached == nil) {
    cached = [[NvAppliedLayerStyle alloc] init];
    objc_setAssociatedObject(layer, &kNvLayerStyleCacheKey, cached, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  const bool init = cached->initialized;
  const bool boxChanged = !init || cached->box.width != box.width || cached->box.height != box.height;

  // Skip CALayer geometry/color mutations when only opacity or z-index changed (RN #59170).
  if (!init || cached->backgroundRgba != style.background_rgba) {
    layer.backgroundColor = (style.background_rgba >> 24u) != 0u ? color_from_rgba(style.background_rgba).CGColor : nil;
    cached->backgroundRgba = style.background_rgba;
  }
  if (boxChanged || cached->borderRadius != style.border_radius) {
    apply_corner_radius(layer, style.border_radius, box);
  }
  if (!init || cached->borderWidth != style.border_width) {
    layer.borderWidth = static_cast<CGFloat>(style.border_width);
    cached->borderWidth = style.border_width;
  }
  if (!init || cached->borderRgba != style.border_rgba) {
    layer.borderColor = (style.border_rgba >> 24u) != 0u ? color_from_rgba(style.border_rgba).CGColor : nil;
    cached->borderRgba = style.border_rgba;
  }
  const float nextOpacity = style.visible ? style.opacity : 0.0f;
  const bool opacityChanged = layer.opacity != nextOpacity;
  if (opacityChanged) layer.opacity = nextOpacity;
  const CGFloat nextZ = static_cast<CGFloat>(style.z_index);
  const bool zChanged = layer.zPosition != nextZ;
  if (zChanged) layer.zPosition = nextZ;
  const bool clipsChanged = !init || cached->clipsChildren != style.clips_children;
  if (clipsChanged) {
    layer.masksToBounds = style.clips_children;
    cached->clipsChildren = style.clips_children;
  }

  const bool outlineDirty = boxChanged || clipsChanged
      || cached->borderRadius != style.border_radius
      || cached->outlineRgba != style.outline_rgba
      || cached->outlineWidth != style.outline_width
      || cached->outlineOffset != style.outline_offset;
  cached->borderRadius = style.border_radius;
  cached->box = box;
  cached->initialized = true;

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
  const auto shape = nv::host::outline_stroke_shape(
      0.0f, 0.0f, static_cast<float>(box.width), static_cast<float>(box.height),
      style.border_radius, style.outline_width, style.outline_offset);
  if ((style.outline_rgba >> 24u) != 0u && !shape.empty()) {
    if (outline == nil) {
      outline = [CAShapeLayer layer];
      outline.fillColor = nil;
      outline.masksToBounds = NO;
      outline.actions = nv_outline_no_actions();
      objc_setAssociatedObject(layer, &kNvOutlineLayerKey, outline, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    const bool protrudes = (style.outline_offset + style.outline_width) > 0.0f;
    outline.name = (style.clips_children && protrudes) ? kNvOutlineSiblingName : kNvOutlineSublayerName;
    const CGRect r = CGRectMake(shape.x, shape.y, shape.width, shape.height);
    CGPathRef p = shape.radius > 0.0f
                      ? CGPathCreateWithRoundedRect(r, shape.radius, shape.radius, nullptr)
                      : CGPathCreateWithRect(r, nullptr);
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
    case A11yRole::CheckBox:
    case A11yRole::Switch: return NSAccessibilityCheckBoxRole;
    case A11yRole::Radio: return NSAccessibilityRadioButtonRole;
    case A11yRole::Link: return NSAccessibilityLinkRole;
    default: return NSAccessibilityGroupRole;
  }
}
#endif

void apply_node_accessibility(NvPlatformView *view, NodeKind kind, const NodeSemantics &sem) {
  (void)kind;
  if (view == nil) return;
  if ([view isKindOfClass:[NvAppleContainerView class]]) ((NvAppleContainerView *)view).nvFocusable = sem.focusable;
  const BOOL isElement = !sem.hidden && sem.role != A11yRole::None &&
      (sem.role != A11yRole::Group || sem.has_explicit_label || !sem.hint.empty() || sem.explicit_role || sem.current.has_value() || sem.selected.has_value());
  const bool isSelected = (sem.selected.has_value() && *sem.selected == NV_ARIA_TRI_STATE_TRUE) || sem.current.has_value();
  NSString *labelStr = nsstring_or_nil_from_utf8(sem.label);
#if TARGET_OS_OSX
  view.accessibilityElement = isElement;
  view.accessibilityRole = appkit_role_for(sem.role);
  view.accessibilitySubrole = sem.role == A11yRole::Switch ? NSAccessibilitySwitchSubrole : nil;
  view.accessibilityLabel = labelStr;
  view.accessibilityHelp = nsstring_or_nil_from_utf8(sem.hint);
  view.accessibilityEnabled = !sem.disabled;
  view.accessibilitySelected = isSelected ? YES : NO;
  if (sem.has_explicit_value) view.accessibilityValue = nsstring_or_nil_from_utf8(sem.value) ?: @"";
  else if (![view isKindOfClass:[NSTextField class]]) view.accessibilityValue = nil;
#else
  view.isAccessibilityElement = isElement;
  view.accessibilityElementsHidden = sem.hidden;
  view.accessibilityLabel = labelStr;
  view.accessibilityHint = nsstring_or_nil_from_utf8(sem.hint);
  if (sem.has_explicit_value) view.accessibilityValue = nsstring_or_nil_from_utf8(sem.value) ?: @"";
  else if (![view isKindOfClass:[UIControl class]]) view.accessibilityValue = nil;
  UIAccessibilityTraits traits = UIAccessibilityTraitNone;
  switch (sem.role) {
    case A11yRole::Button:
    case A11yRole::CheckBox:
    case A11yRole::Switch:
    case A11yRole::Radio: traits |= UIAccessibilityTraitButton; break;
    case A11yRole::Header: traits |= UIAccessibilityTraitHeader; break;
    case A11yRole::Text: traits |= UIAccessibilityTraitStaticText; break;
    case A11yRole::Image: traits |= UIAccessibilityTraitImage; break;
    case A11yRole::Link: traits |= UIAccessibilityTraitLink; break;
    default: break;
  }
  if (sem.disabled) traits |= UIAccessibilityTraitNotEnabled;
  if (isSelected) traits |= UIAccessibilityTraitSelected;
  view.accessibilityTraits = traits;
  if ([view isKindOfClass:[UIControl class]]) ((UIControl *)view).enabled = !sem.disabled;
#endif
}

}  // namespace nv::apple
