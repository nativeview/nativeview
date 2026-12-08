#import "Spans.h"
#import "State.h"

#include <nv/text_input/nv_text_input_tables.generated.h>

#include <algorithm>
#include <span>

namespace nv::text_input::apple {

namespace {

NSDictionary<NSAttributedStringKey, id> *base_attributes_for_style(const nv::apple::NodeStyle &style) {
  auto *font = nv::apple::platform_font(style.font_size, style.font_weight, style.italic, style.font_family);
  auto *color = nv::apple::color_from_rgba(style.text_rgba);
  NSMutableDictionary<NSAttributedStringKey, id> *attrs = [NSMutableDictionary dictionaryWithCapacity:2];
  if (font != nil) attrs[NSFontAttributeName] = font;
  if (color != nil) attrs[NSForegroundColorAttributeName] = color;
  return attrs;
}

NSDictionary<NSAttributedStringKey, id> *span_attributes_for(const nv::text_input::TextInputSpan &span,
                                                             const nv::apple::NodeStyle &style) {
  NSMutableDictionary<NSAttributedStringKey, id> *attrs = [NSMutableDictionary dictionaryWithCapacity:5];
  if (span.has_color()) {
    if (auto *fg = nv::apple::color_from_rgba(span.color_rgba)) {
      attrs[NSForegroundColorAttributeName] = fg;
    }
  }
  if (span.has_background()) {
    if (auto *bg = nv::apple::color_from_rgba(span.background_rgba)) {
      attrs[NSBackgroundColorAttributeName] = bg;
    }
  }
  const bool mono = span.monospace();
  const bool ital = span.italic();
  if (span.font_weight != 0u || ital || mono) {
    const uint16_t eff_weight = span.font_weight != 0u ? span.font_weight : style.font_weight;
    const bool eff_italic = ital || style.italic;
    const std::string_view eff_family = mono ? std::string_view("monospace") : std::string_view(style.font_family);
    if (auto *font = nv::apple::platform_font(style.font_size, eff_weight, eff_italic, eff_family)) {
      attrs[NSFontAttributeName] = font;
    }
  }
  if (span.underline()) {
    attrs[NSUnderlineStyleAttributeName] = @(NSUnderlineStyleSingle);
  }
  if (span.strikethrough()) {
    attrs[NSStrikethroughStyleAttributeName] = @(NSUnderlineStyleSingle);
  }
  return attrs;
}

void apply_mapped_spans(NSMutableAttributedString *target, std::string_view utf8,
                        const nv::apple::NodeStyle &style,
                        const nv::text_input::DecodedTextInputSpans &spans) {
  const NSUInteger total_len = target.length;
  const auto mapped = nv::text_input::map_spans_to_utf16(utf8, spans.spans);
  for (const nv::text_input::Utf16SpanRange &entry : mapped) {
    const NSRange r = NSMakeRange(entry.start_u16, entry.end_u16 - entry.start_u16);
    if (r.length == 0u || r.location + r.length > total_len) continue;
    NSDictionary<NSAttributedStringKey, id> *span_attrs = span_attributes_for(entry.style, style);
    if (span_attrs.count > 0u) {
      [target addAttributes:span_attrs range:r];
    }
  }
}

NSAttributedString *build_attributed_string(NSString *text, std::string_view utf8,
                                            const nv::apple::NodeStyle &style,
                                            const nv::text_input::DecodedTextInputSpans &spans) {
  NSDictionary<NSAttributedStringKey, id> *base = base_attributes_for_style(style);
  NSMutableAttributedString *out = [[NSMutableAttributedString alloc] initWithString:text attributes:base];
  apply_mapped_spans(out, utf8, style, spans);
  return out;
}

}  // namespace

NSRange clamp_utf8_span_to_nsrange(std::string_view utf8, uint32_t start_byte, uint32_t end_byte) noexcept {
  const auto clamped = nv::text_input::clamp_span_to_utf16(utf8, start_byte, end_byte);
  if (!clamped) return NSMakeRange(0u, 0u);
  return NSMakeRange(clamped->first, clamped->second - clamped->first);
}

std::optional<nv::text_input::DecodedTextInputSpans> decode_apple_spans_resource(
    NvAppleResourceProvider resources, uint32_t spans_res, bool secure) {
  if (secure || spans_res == 0u || resources == nil) return std::nullopt;
  NSData *data = resources(spans_res, NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND);
  if (data == nil || data.length == 0u || data.bytes == nullptr) return std::nullopt;
  const std::span<const uint8_t> bytes{static_cast<const uint8_t *>(data.bytes), static_cast<size_t>(data.length)};
  auto decoded = nv::text_input::decode_text_input_spans(bytes);
  if (!decoded || decoded->spans.empty()) return std::nullopt;
  return decoded;
}

void apply_text_input_spans(NvPlatformView *view, const nv::apple::NodeStyle &style,
                            const nv::text_input::DecodedTextInputSpans *spans, bool secure,
                            AppleSpansCacheKey &cache_key) {
  if (view == nil || is_text_input_composing_ime(view)) return;
  const nv::text_input::DecodedTextInputSpans *eff = (!secure && spans != nullptr && !spans->spans.empty())
                                                         ? spans
                                                         : nullptr;

#if TARGET_OS_OSX
  if (![view isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = (NSTextField *)view;
  NSString *shown = field.stringValue ?: @"";
#else
  NSString *shown = @"";
  if ([view isKindOfClass:[UITextField class]]) {
    shown = ((UITextField *)view).text ?: @"";
  } else if ([view isKindOfClass:[UITextView class]]) {
    shown = ((UITextView *)view).text ?: @"";
  } else {
    return;
  }
#endif

  const char *cstr = shown.UTF8String;
  const std::string utf8_str = cstr != nullptr ? std::string(cstr) : std::string();
  AppleSpansCacheKey next_key{};
  next_key.initialized = true;
  next_key.has_spans = (eff != nullptr);
  next_key.spans_hash = eff != nullptr ? eff->content_hash : 0u;
  next_key.text = utf8_str;
  next_key.base_rgba = style.text_rgba;
  next_key.font_size = style.font_size;
  next_key.font_weight = style.font_weight;
  next_key.italic = style.italic;
  next_key.font_family = style.font_family;

  if (cache_key.initialized && cache_key == next_key) return;
  if (eff == nullptr && !cache_key.has_spans) {
    cache_key = std::move(next_key);
    return;
  }

  NSDictionary<NSAttributedStringKey, id> *base_attrs = base_attributes_for_style(style);

#if TARGET_OS_OSX
  NSTextView *editor =
      [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
  if (editor != nil && editor.textStorage != nil) {
    const NSUInteger total_len = editor.string.length;
    const NSRange prev_sel = editor.selectedRange;
    if (total_len > 0u) {
      [editor.textStorage beginEditing];
      [editor.textStorage setAttributes:base_attrs range:NSMakeRange(0u, total_len)];
      if (eff != nullptr) {
        const char *ed_cstr = editor.string.UTF8String;
        const std::string_view ed_utf8 = ed_cstr != nullptr ? std::string_view(ed_cstr) : std::string_view();
        apply_mapped_spans(editor.textStorage, ed_utf8, style, *eff);
      }
      [editor.textStorage endEditing];
      const NSUInteger loc = std::min(prev_sel.location, total_len);
      editor.selectedRange = NSMakeRange(loc, std::min(prev_sel.length, total_len - loc));
    }
    editor.typingAttributes = base_attrs;
  } else if (eff != nullptr) {
    field.attributedStringValue = build_attributed_string(shown, utf8_str, style, *eff);
  } else {
    field.stringValue = shown;
    field.textColor = nv::apple::color_from_rgba(style.text_rgba);
    field.font = nv::apple::platform_font(style.font_size, style.font_weight, style.italic, style.font_family);
  }
#else
  if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    const NSUInteger total_len = shown.length;
    const NSRange prev_sel = tv.selectedRange;
    if (total_len > 0u) {
      [tv.textStorage beginEditing];
      [tv.textStorage setAttributes:base_attrs range:NSMakeRange(0u, total_len)];
      if (eff != nullptr) apply_mapped_spans(tv.textStorage, utf8_str, style, *eff);
      [tv.textStorage endEditing];
      const NSUInteger loc = std::min(prev_sel.location, total_len);
      tv.selectedRange = NSMakeRange(loc, std::min(prev_sel.length, total_len - loc));
    }
    tv.typingAttributes = base_attrs;
  } else if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    // Read integer UTF-16 offsets BEFORE mutating `attributedText`/`text`, since mutating
    // invalidates `UITextPosition` objects tied to the previous document snapshot.
    UITextRange *prev = field.selectedTextRange;
    const BOOL has_prev_sel = (prev != nil);
    const NSInteger prev_s_off =
        has_prev_sel ? [field offsetFromPosition:field.beginningOfDocument toPosition:prev.start] : 0;
    const NSInteger prev_e_off =
        has_prev_sel ? [field offsetFromPosition:field.beginningOfDocument toPosition:prev.end] : 0;
    if (eff != nullptr) {
      field.attributedText = build_attributed_string(shown, utf8_str, style, *eff);
    } else {
      field.text = shown;
      field.textColor = nv::apple::color_from_rgba(style.text_rgba);
      field.font = nv::apple::platform_font(style.font_size, style.font_weight, style.italic, style.font_family);
    }
    if (has_prev_sel) {
      const NSInteger len = static_cast<NSInteger>(shown.length);
      const NSInteger s_off = std::clamp(prev_s_off, NSInteger{0}, len);
      const NSInteger e_off = std::clamp(prev_e_off, s_off, len);
      UITextPosition *s_pos = [field positionFromPosition:field.beginningOfDocument offset:s_off];
      UITextPosition *e_pos = [field positionFromPosition:field.beginningOfDocument offset:e_off];
      if (s_pos != nil && e_pos != nil) field.selectedTextRange = [field textRangeFromPosition:s_pos toPosition:e_pos];
    }
  }
#endif

  cache_key = std::move(next_key);
}

}  // namespace nv::text_input::apple
