#import "State.h"

#if !TARGET_OS_OSX
#import "IosInputField.h"
#endif

#include <algorithm>
#include <limits>

namespace nv::text_input::apple {

namespace {

#if TARGET_OS_OSX
NSTextView *editor_for(NSView *view) {
  id editor = [view isKindOfClass:NSTextField.class] ? ((NSTextField *)view).currentEditor : view;
  return [editor isKindOfClass:NSTextView.class] ? editor : nil;
}
#endif

// Capture integer offsets before a host write invalidates UIKit text positions.
NSRange selected_range(NvPlatformView *view) {
#if TARGET_OS_OSX
  if (NSTextView *editor = editor_for(view)) return editor.selectedRange;
#else
  if ([view isKindOfClass:UITextView.class]) return ((UITextView *)view).selectedRange;
  if ([view isKindOfClass:UITextField.class]) {
    UITextField *field = (UITextField *)view;
    if (UITextRange *range = field.selectedTextRange) {
      const auto offset = [&](UITextPosition *p) {
        const NSInteger index = [field offsetFromPosition:field.beginningOfDocument toPosition:p];
        return static_cast<NSUInteger>(std::max<NSInteger>(0, index));
      };
      const auto start = offset(range.start);
      return NSMakeRange(start, std::max(start, offset(range.end)) - start);
    }
  }
#endif
  return NSMakeRange(NSNotFound, 0);
}

bool set_range(NvPlatformView *view, NSRange range) {
#if TARGET_OS_OSX
  NSTextView *editor = editor_for(view);
  if (!editor) return false;
  editor.selectedRange = range;
#else
  if ([view isKindOfClass:UITextView.class]) {
    ((UITextView *)view).selectedRange = range;
  } else if ([view isKindOfClass:UITextField.class]) {
    UITextField *field = (UITextField *)view;
    UITextPosition *a = [field positionFromPosition:field.beginningOfDocument offset:range.location];
    UITextPosition *b = [field positionFromPosition:field.beginningOfDocument offset:NSMaxRange(range)];
    if (!a || !b) return false;
    field.selectedTextRange = [field textRangeFromPosition:a toPosition:b];
  } else return false;
#endif
  return true;
}

/// Clamps a caret/selection captured before a text write into the written `text` and snaps it
/// onto composed-character boundaries: a preserved offset never lands between a surrogate pair
/// (or inside a grapheme) when the new text is shorter or differently shaped. The start snaps
/// back to its character's start, a non-empty selection's end forward to its character's end.
NSRange clamp_range_to_composed_boundaries(NSString *text, NSRange range) {
  const NSUInteger len = text.length;
  NSUInteger start = std::min(range.location, len);
  NSUInteger end = range.length > len - start ? len : start + range.length;
  if (start < len) start = [text rangeOfComposedCharacterSequenceAtIndex:start].location;
  if (range.length == 0u) return NSMakeRange(start, 0u);
  if (end < len) {
    const NSRange around = [text rangeOfComposedCharacterSequenceAtIndex:end];
    if (around.location != end) end = NSMaxRange(around);
  }
  return NSMakeRange(start, std::max(end, start) - start);
}

}  // namespace

NSString *read_text_input_value(NvPlatformView *view) {
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSTextField *field = (NSTextField *)view;
    return field.currentEditor.string ?: field.stringValue ?: @"";
  }
  if ([view isKindOfClass:[NSTextView class]]) return ((NSTextView *)view).string ?: @"";
#else
  if ([view isKindOfClass:[UITextField class]]) return ((UITextField *)view).text ?: @"";
  if ([view isKindOfClass:[UITextView class]]) return ((UITextView *)view).text ?: @"";
#endif
  return @"";
}

BOOL is_text_input_composing_ime(NvPlatformView *view) {
#if TARGET_OS_OSX
  NSTextView *editor = editor_for(view);
  return editor.hasMarkedText || editor.markedRange.length > 0;
#else
  return [view conformsToProtocol:@protocol(UITextInput)] && ((UIView<UITextInput> *)view).markedTextRange != nil;
#endif
}

NSRange nsrange_from_utf8_selection(std::string_view utf8, nv::text_input::TextSelection sel) noexcept {
  const auto [start_u16, end_u16] = nv::text_input::text_selection_to_ordered_utf16(utf8, sel);
  return NSMakeRange(static_cast<NSUInteger>(start_u16), static_cast<NSUInteger>(end_u16 - start_u16));
}

std::optional<nv::text_input::TextSelection> utf8_selection_from_nsrange(std::string_view utf8,
                                                                         NSRange range) noexcept {
  if (range.location == NSNotFound) return std::nullopt;
  const size_t start_u16 = static_cast<size_t>(range.location);
  const size_t len_u16 = static_cast<size_t>(range.length);
  const size_t end_u16 = len_u16 > (std::numeric_limits<size_t>::max() - start_u16)
                             ? std::numeric_limits<size_t>::max()
                             : start_u16 + len_u16;
  return nv::text_input::utf16_range_to_text_selection(utf8, start_u16, end_u16);
}

std::optional<TextSelection> read_text_input_selection(NvPlatformView *view, std::string_view utf8) {
  return utf8_selection_from_nsrange(utf8, selected_range(view));
}

bool write_text_input_selection(NvPlatformView *view, std::string_view utf8, TextSelection sel) {
  if (!view || is_text_input_composing_ime(view)) return false;
  const NSRange range = nsrange_from_utf8_selection(utf8, sel);
  const NSUInteger length = read_text_input_value(view).length;
  const NSUInteger start = std::min(range.location, length);
  return set_range(view, NSMakeRange(start, std::min(range.length, length - start)));
}

void write_text_input_preserving_selection(NvPlatformView *view, NSString *text, std::optional<NSRange> projected,
                                           NSRange excess) {
  const NSRange range = projected ? *projected : selected_range(view);
#if TARGET_OS_OSX
  if (![view isKindOfClass:NSTextField.class]) return;
  NSTextView *editor = editor_for(view);
  if (editor && excess.length) [editor insertText:@"" replacementRange:excess];
  else ((NSTextField *)view).stringValue = text;
#else
  (void)excess;
  if ([view isKindOfClass:UITextField.class]) ((UITextField *)view).text = text;
  else if ([view isKindOfClass:UITextView.class]) ((UITextView *)view).text = text;
  else return;
  if ([view isKindOfClass:NvIosTextView.class]) [(NvIosTextView *)view updateNvPlaceholderVisibility];
#endif
  if (range.location != NSNotFound) set_range(view, clamp_range_to_composed_boundaries(read_text_input_value(view), range));
}

void apply_text_input_props(NvPlatformView *view, const TextInputProps &props, bool apply_text) {
  if (view == nil) return;
  NSString *placeholder_str = nv::apple::nsstring_or_nil_from_utf8(props.placeholder);
#if TARGET_OS_OSX
  if (![view isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = (NSTextField *)view;
  if (props.placeholder_color_rgba.has_value() && placeholder_str != nil) {
    NSMutableDictionary<NSAttributedStringKey, id> *attrs = [@{
      NSForegroundColorAttributeName: nv::apple::color_from_rgba(*props.placeholder_color_rgba),
    } mutableCopy];
    if (field.font != nil) attrs[NSFontAttributeName] = field.font;
    field.placeholderAttributedString = [[NSAttributedString alloc] initWithString:placeholder_str attributes:attrs];
  } else {
    field.placeholderAttributedString = nil;
    field.placeholderString = placeholder_str;
  }
  // Disabling aborts editing and discards the field editor's uncommitted value.
  if (props.disabled && field.currentEditor && ![field.window makeFirstResponder:nil]) [field validateEditing];
  field.enabled = !props.disabled;
  field.editable = !props.read_only && !props.disabled;
  field.selectable = !props.disabled;
  field.usesSingleLineMode = props.multiline ? NO : YES;
  field.lineBreakMode = props.multiline ? NSLineBreakByWordWrapping : NSLineBreakByClipping;
  if (field.cell != nil) {
    field.cell.wraps = props.multiline ? YES : NO;
    field.cell.scrollable = props.multiline ? NO : YES;
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    if (props.placeholder_color_rgba.has_value() && placeholder_str != nil) {
      field.attributedPlaceholder = [[NSAttributedString alloc]
          initWithString:placeholder_str
              attributes:@{NSForegroundColorAttributeName: nv::apple::color_from_rgba(*props.placeholder_color_rgba)}];
    } else {
      field.attributedPlaceholder = nil;
      field.placeholder = placeholder_str;
    }
    field.secureTextEntry = props.secure_text_entry ? YES : NO;
    field.enabled = !props.disabled;
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
#if !TARGET_OS_TV
    tv.editable = !props.read_only && !props.disabled;
#endif
    tv.selectable = !props.disabled;
  } else return;
#endif
  apply_text_input_hints(view, {props.input_kind, props.input_mode, props.autofill,
                                props.secure_text_entry, props.multiline});
  if (apply_text && !is_text_input_composing_ime(view)) {
    NSString *next = nv::apple::nsstring_from_utf8_or_empty(props.value);
    if (![read_text_input_value(view) isEqualToString:next]) write_text_input_preserving_selection(view, next);
  }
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
#else
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
  }
#endif
  if (!explicit_label && !props.placeholder.empty()) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(props.placeholder);
  }
}

}  // namespace nv::text_input::apple
