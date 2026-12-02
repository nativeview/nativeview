#import "NveAppleSupport.h"
#import "NveAppleTextLayout.h"

#import <CoreText/CoreText.h>
#import <nve_apple_text_core.h>

#include <nve/host/runtime_session.hpp>
#include <nve/host/scene_nodes.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

namespace nve::apple {

namespace {

NveAppleTextSpec to_core_spec(const TextSpec &s) noexcept {
  return NveAppleTextSpec{
      s.font_family.data(), s.font_family.size(), s.font_size, s.letter_spacing,
      s.font_weight, s.italic, s.line_height_unit, NVE_BASE_DIR_AUTO, s.white_space,
      s.word_break, s.overflow_wrap, s.line_height, s.max_lines, s.text_align, s.text_decoration,
  };
}

const NveAppleTextParagraph *as_core_para(const NveTextParagraphView &p) noexcept {
  static_assert(sizeof(NveAppleTextParagraph) == sizeof(NveTextParagraphView));
  return reinterpret_cast<const NveAppleTextParagraph *>(&p);
}

}  // namespace

CGFloat backing_scale(NvePlatformView *_Nullable view) {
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
  return [[NveAppleTextLayout alloc] initWithText:text width:limit maxLines:max_lines].size;
}

NvePlatformFont *platform_font(float size, uint16_t weight, bool italic, std::string_view font_family) {
  const float clean_size = (size > 0.0f && std::isfinite(size)) ? size : 16.0f;
  CTFontRef ct = nve_apple_text_copy_font(clean_size, weight, italic, font_family.data(), font_family.size());
  if (ct != nullptr) return (__bridge_transfer NvePlatformFont *)ct;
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
  return nve_apple_text_ns_line_break_mode(spec.white_space, spec.word_break, spec.overflow_wrap, for_min_content);
}

NSDictionary<NSAttributedStringKey, id> *text_attributes(const TextSpec &spec, bool include_color, bool for_min_content) {
  const NveAppleTextSpec core = to_core_spec(spec);
  return nve_apple_text_ns_attributes(&core, spec.text_rgba, include_color, for_min_content);
}

NSAttributedString *attributed_text(std::string_view text, const TextSpec &spec) {
  return [[NSAttributedString alloc] initWithString:nsstring_from_utf8_or_empty(text) attributes:text_attributes(spec, true, false)];
}

NSAttributedString *attributed_string_for_paragraph(const NveTextParagraphView &para) {
  if (para.text.ptr == nullptr || para.text.len == 0u) return nil;
  NSMutableAttributedString *out = nve_apple_text_ns_paragraph(as_core_para(para), false, true, nullptr, nullptr);
  return out.length > 0u ? out : nil;
}

void native_paragraph_measure(void *ctx, const NveTextParagraphView *para, float max_width,
                              float *out_width, float *out_height) {
  (void)ctx;
  *out_width = 0.0f;
  *out_height = 0.0f;
  if (para == nullptr || para->text.ptr == nullptr || para->text.len == 0u) return;
  @autoreleasepool {
    const NveAppleTextWrap wrap = nve_apple_text_wrap_resolve(para->white_space, para->word_break, para->overflow_wrap);
    const bool is_min = max_width == 0.0f;
    const NveAppleTextWrap probe = is_min ? nve_apple_text_wrap_min_content(wrap) : wrap;
    NSMutableAttributedString *attr = nve_apple_text_ns_paragraph(as_core_para(*para), is_min, false, nullptr, nullptr);
    if (attr.length == 0u) return;
    CGFloat limit = CGFLOAT_MAX;
    if (probe != NVE_APPLE_TEXT_WRAP_NONE) {
      if (is_min) {
        limit = nve_apple_text_min_content_width(attr, probe, para->run_count <= 1u, ^CGFloat(NSAttributedString *sub) {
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

uint32_t native_paragraph_hit_test(void *ctx, const NveTextParagraphView *para, float box_width, float x, float y) {
  (void)ctx;
  if (para == nullptr || para->text.ptr == nullptr || para->text.len == 0u || para->runs == nullptr ||
      para->run_count == 0u || !std::isfinite(x) || !std::isfinite(y) || x < 0.0f || y < 0.0f) return 0u;
  @autoreleasepool {
    std::vector<NveAppleRunUtf16Range> ranges(para->run_count);
    size_t count = ranges.size();
    NSMutableAttributedString *attr = nve_apple_text_ns_paragraph(as_core_para(*para), false, false, ranges.data(), &count);
    if (attr.length == 0u || count == 0u) return 0u;
    const CGFloat width = std::isfinite(box_width) && box_width > 0.0f
                              ? static_cast<CGFloat>(box_width)
                              : std::ceil(attributed_text_size(attr, CGFLOAT_MAX, para->max_lines).width);
    NveAppleTextLayout *layout = [[NveAppleTextLayout alloc] initWithText:attr width:width maxLines:para->max_lines];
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

void apply_common_layer_style(CALayer *layer, const NodeStyle &style, CGSize box) {
  if (layer == nil) return;
  layer.backgroundColor = (style.background_rgba >> 24u) != 0u ? color_from_rgba(style.background_rgba).CGColor : nil;
  apply_corner_radius(layer, style.border_radius, box);
  layer.borderWidth = static_cast<CGFloat>(style.border_width);
  layer.borderColor = (style.border_rgba >> 24u) != 0u ? color_from_rgba(style.border_rgba).CGColor : nil;
  layer.opacity = style.visible ? style.opacity : 0.0f;
  layer.zPosition = static_cast<CGFloat>(style.z_index);
  layer.masksToBounds = style.clips_children;
}

#if TARGET_OS_OSX
static NSAccessibilityRole appkit_role_for(A11yRole role, bool multiline) {
  switch (role) {
    case A11yRole::Button: return NSAccessibilityButtonRole;
    case A11yRole::Text:
    case A11yRole::Header: return NSAccessibilityStaticTextRole;
    case A11yRole::TextBox: return multiline ? NSAccessibilityTextAreaRole : NSAccessibilityTextFieldRole;
    case A11yRole::ScrollArea: return NSAccessibilityScrollAreaRole;
    case A11yRole::Image: return NSAccessibilityImageRole;
    case A11yRole::List: return NSAccessibilityListRole;
    case A11yRole::CheckBox: return NSAccessibilityCheckBoxRole;
    case A11yRole::Link: return NSAccessibilityLinkRole;
    default: return NSAccessibilityGroupRole;
  }
}
#endif

void apply_node_accessibility(NvePlatformView *view, NodeKind kind, const NodeSemantics &sem) {
  if (view == nil) return;
  const BOOL isElement = !sem.hidden && sem.role != A11yRole::None &&
                         (sem.role != A11yRole::Group || sem.has_explicit_label || !sem.hint.empty() || sem.explicit_role);
  NSString *labelStr = nsstring_or_nil_from_utf8(sem.label);
  NSString *hintStr = nsstring_or_nil_from_utf8(sem.hint);
  NSString *valueStr = sem.has_explicit_value ? nsstring_or_nil_from_utf8(sem.value) : nil;
#if TARGET_OS_OSX
  view.accessibilityElement = isElement;
  view.accessibilityRole = appkit_role_for(sem.role, sem.multiline);
  view.accessibilityLabel = labelStr;
  view.accessibilityHelp = hintStr;
  view.accessibilityEnabled = !sem.disabled;
  if (sem.has_explicit_value) view.accessibilityValue = valueStr ?: @"";
  else if (![view isKindOfClass:[NSTextField class]]) view.accessibilityValue = nil;
  if (kind == NodeKind::TextInput && [view isKindOfClass:[NSControl class]]) ((NSControl *)view).enabled = !sem.disabled;
#else
  (void)kind;
  view.isAccessibilityElement = isElement;
  view.accessibilityElementsHidden = sem.hidden;
  view.accessibilityLabel = labelStr;
  view.accessibilityHint = hintStr;
  if (sem.has_explicit_value) view.accessibilityValue = valueStr ?: @"";
  else if (![view isKindOfClass:[UITextField class]]) view.accessibilityValue = nil;
  UIAccessibilityTraits traits = UIAccessibilityTraitNone;
  switch (sem.role) {
    case A11yRole::Button:
    case A11yRole::CheckBox: traits |= UIAccessibilityTraitButton; break;
    case A11yRole::Header: traits |= UIAccessibilityTraitHeader; break;
    case A11yRole::Text: traits |= UIAccessibilityTraitStaticText; break;
    case A11yRole::Image: traits |= UIAccessibilityTraitImage; break;
    case A11yRole::Link: traits |= UIAccessibilityTraitLink; break;
    default: break;
  }
  if (sem.disabled) traits |= UIAccessibilityTraitNotEnabled;
  view.accessibilityTraits = traits;
  if ([view isKindOfClass:[UIControl class]]) ((UIControl *)view).enabled = !sem.disabled;
#endif
}

BOOL is_text_input_composing_ime(NvePlatformView *view) {
  if (view == nil) return NO;
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSText *ed = ((NSTextField *)view).currentEditor;
    if ([ed isKindOfClass:[NSTextView class]]) return ((NSTextView *)ed).hasMarkedText || ((NSTextView *)ed).markedRange.length > 0;
  }
  return NO;
#else
  if ([view isKindOfClass:[UITextField class]]) return ((UITextField *)view).markedTextRange != nil;
  if ([view isKindOfClass:[UITextView class]]) return ((UITextView *)view).markedTextRange != nil;
  return NO;
#endif
}

void write_text_input_preserving_selection(NvePlatformView *view, NSString *text) {
  if (view == nil) return;
  NSString *safe = text ?: @"";
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSTextField *field = (NSTextField *)view;
    NSTextView *ed = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
    const NSRange prev = ed != nil ? ed.selectedRange : NSMakeRange(0u, 0u);
    field.stringValue = safe;
    if (ed != nil) {
      const NSUInteger len = safe.length, loc = std::min(prev.location, len);
      ed.selectedRange = NSMakeRange(loc, std::min(prev.length, len - loc));
    }
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    UITextRange *prev = field.selectedTextRange;
    field.text = safe;
    if (prev != nil) {
      const NSInteger len = static_cast<NSInteger>(safe.length);
      const NSInteger sOff = std::clamp([field offsetFromPosition:field.beginningOfDocument toPosition:prev.start], NSInteger{0}, len);
      const NSInteger eOff = std::clamp([field offsetFromPosition:field.beginningOfDocument toPosition:prev.end], sOff, len);
      UITextPosition *sPos = [field positionFromPosition:field.beginningOfDocument offset:sOff];
      UITextPosition *ePos = [field positionFromPosition:field.beginningOfDocument offset:eOff];
      if (sPos != nil && ePos != nil) field.selectedTextRange = [field textRangeFromPosition:sPos toPosition:ePos];
    }
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    const NSRange prev = tv.selectedRange;
    tv.text = safe;
    const NSUInteger len = safe.length, loc = std::min(prev.location, len);
    tv.selectedRange = NSMakeRange(loc, std::min(prev.length, len - loc));
  }
#endif
}

void apply_text_input_props(NvePlatformView *view, std::string_view text, const NodeSemantics &sem, bool apply_text) {
  if (view == nil) return;
  NSString *nextText = nsstring_from_utf8_or_empty(text);
  NSString *placeholderStr = nsstring_or_nil_from_utf8(sem.placeholder);
#if TARGET_OS_OSX
  if (![view isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = (NSTextField *)view;
  field.placeholderString = placeholderStr;
  field.enabled = !sem.disabled;
  field.editable = !sem.read_only && !sem.disabled;
  field.selectable = !sem.disabled;
  field.usesSingleLineMode = sem.multiline ? NO : YES;
  field.lineBreakMode = sem.multiline ? NSLineBreakByWordWrapping : NSLineBreakByClipping;
  if (field.cell != nil) { field.cell.wraps = sem.multiline ? YES : NO; field.cell.scrollable = sem.multiline ? NO : YES; }
  apply_text_input_hints(field, sem);
  if (apply_text && !is_text_input_composing_ime(field) && ![field.stringValue isEqualToString:nextText]) {
    write_text_input_preserving_selection(field, nextText);
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    field.placeholder = placeholderStr;
    field.secureTextEntry = sem.secure_text_entry ? YES : NO;
    field.enabled = !sem.disabled;
    apply_text_input_hints(field, sem);
    if (apply_text && field.markedTextRange == nil && ![(field.text ?: @"") isEqualToString:nextText]) {
      write_text_input_preserving_selection(field, nextText);
    }
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    tv.editable = !sem.read_only && !sem.disabled;
    tv.selectable = !sem.disabled;
    apply_text_input_hints(tv, sem);
    if (apply_text && tv.markedTextRange == nil && ![(tv.text ?: @"") isEqualToString:nextText]) {
      write_text_input_preserving_selection(tv, nextText);
    }
  }
#endif
}

}  // namespace nve::apple
