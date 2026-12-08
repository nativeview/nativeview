#import "State.h"

#if !TARGET_OS_OSX
#import "IosInputField.h"
#endif

#include <algorithm>

namespace nv::text_input::apple {

namespace {

TextInputHintsInput hints_input_from(const TextInputProps &p) noexcept {
  return TextInputHintsInput{p.input_kind, p.input_mode, p.autofill, p.secure_text_entry, p.multiline};
}

}  // namespace

BOOL is_text_input_composing_ime(NvPlatformView *view) {
  if (view == nil) return NO;
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSText *ed = ((NSTextField *)view).currentEditor;
    if ([ed isKindOfClass:[NSTextView class]]) {
      return ((NSTextView *)ed).hasMarkedText || ((NSTextView *)ed).markedRange.length > 0;
    }
  }
  return NO;
#else
  if ([view isKindOfClass:[UITextField class]]) return ((UITextField *)view).markedTextRange != nil;
  if ([view isKindOfClass:[UITextView class]]) return ((UITextView *)view).markedTextRange != nil;
  return NO;
#endif
}

void write_text_input_preserving_selection(NvPlatformView *view, NSString *text) {
  if (view == nil) return;
  NSString *safe = text ?: @"";
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSTextField *field = (NSTextField *)view;
    NSTextView *ed = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
    const NSRange prev = ed != nil ? ed.selectedRange : NSMakeRange(0u, 0u);
    field.stringValue = safe;
    if (ed != nil) {
      const NSUInteger len = safe.length;
      const NSUInteger loc = std::min(prev.location, len);
      ed.selectedRange = NSMakeRange(loc, std::min(prev.length, len - loc));
    }
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    // Capture integer selection offsets BEFORE mutating `field.text`, as mutation invalidates
    // `UITextPosition` instances from the previous document snapshot.
    UITextRange *prev = field.selectedTextRange;
    const BOOL has_prev_sel = (prev != nil);
    const NSInteger prev_s_off =
        has_prev_sel ? [field offsetFromPosition:field.beginningOfDocument toPosition:prev.start] : 0;
    const NSInteger prev_e_off =
        has_prev_sel ? [field offsetFromPosition:field.beginningOfDocument toPosition:prev.end] : 0;
    field.text = safe;
    if (has_prev_sel) {
      const NSInteger len = static_cast<NSInteger>(safe.length);
      const NSInteger s_off = std::clamp(prev_s_off, NSInteger{0}, len);
      const NSInteger e_off = std::clamp(prev_e_off, s_off, len);
      UITextPosition *s_pos = [field positionFromPosition:field.beginningOfDocument offset:s_off];
      UITextPosition *e_pos = [field positionFromPosition:field.beginningOfDocument offset:e_off];
      if (s_pos != nil && e_pos != nil) field.selectedTextRange = [field textRangeFromPosition:s_pos toPosition:e_pos];
    }
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    const NSRange prev = tv.selectedRange;
    tv.text = safe;
    const NSUInteger len = safe.length;
    const NSUInteger loc = std::min(prev.location, len);
    tv.selectedRange = NSMakeRange(loc, std::min(prev.length, len - loc));
  }
#endif
}

void apply_text_input_props(NvPlatformView *view, const TextInputProps &props, bool apply_text) {
  if (view == nil) return;
  NSString *next_text = nv::apple::nsstring_from_utf8_or_empty(props.value);
  NSString *placeholder_str = nv::apple::nsstring_or_nil_from_utf8(props.placeholder);
  const TextInputHintsInput hints = hints_input_from(props);
#if TARGET_OS_OSX
  if (![view isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = (NSTextField *)view;
  field.placeholderString = placeholder_str;
  field.enabled = !props.disabled;
  field.editable = !props.read_only && !props.disabled;
  field.selectable = !props.disabled;
  field.usesSingleLineMode = props.multiline ? NO : YES;
  field.lineBreakMode = props.multiline ? NSLineBreakByWordWrapping : NSLineBreakByClipping;
  if (field.cell != nil) {
    field.cell.wraps = props.multiline ? YES : NO;
    field.cell.scrollable = props.multiline ? NO : YES;
  }
  apply_text_input_hints(field, hints);
  if (apply_text && !is_text_input_composing_ime(field) && ![field.stringValue isEqualToString:next_text]) {
    write_text_input_preserving_selection(field, next_text);
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    field.placeholder = placeholder_str;
    field.secureTextEntry = props.secure_text_entry ? YES : NO;
    field.enabled = !props.disabled;
    apply_text_input_hints(field, hints);
    if (apply_text && field.markedTextRange == nil && ![(field.text ?: @"") isEqualToString:next_text]) {
      write_text_input_preserving_selection(field, next_text);
    }
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    tv.editable = !props.read_only && !props.disabled;
    tv.selectable = !props.disabled;
    apply_text_input_hints(tv, hints);
    if (apply_text && tv.markedTextRange == nil && ![(tv.text ?: @"") isEqualToString:next_text]) {
      write_text_input_preserving_selection(tv, next_text);
      if ([tv isKindOfClass:[NvIosTextView class]]) {
        [(NvIosTextView *)tv updateNvPlaceholderVisibility];
      }
    }
  }
#endif
}

void apply_text_input_accessibility(NvPlatformView *view, const nv::apple::NodeSemantics *sem,
                                    const TextInputProps &props) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::TextBox;
#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = props.multiline ? NSAccessibilityTextAreaRole : NSAccessibilityTextFieldRole;
  } else if (!hidden && sem != nullptr && sem->role == nv::apple::A11yRole::TextBox && props.multiline) {
    view.accessibilityRole = NSAccessibilityTextAreaRole;
  }
  if (!explicit_label && !props.placeholder.empty()) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(props.placeholder);
  }
#else
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
  }
  if (!explicit_label && !props.placeholder.empty()) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(props.placeholder);
  }
#endif
}

}  // namespace nv::text_input::apple
