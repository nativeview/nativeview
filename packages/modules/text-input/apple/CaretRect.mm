// Apple (AppKit `NSTextField` + UIKit `UITextField`/`UITextView`) caret & selection bounding-rect
// geometry in host-surface logical points for `TextInputEvent::SelectionRect`.
#import "State.h"
#import <nv/apple/component_host.h>

#include <nv/text_input/offsets.hpp>
#include <nv/text_input/rect.hpp>

#include <algorithm>
#include <cmath>
#include <optional>
#include <string>

namespace nv::text_input::apple {

namespace {

#if TARGET_OS_OSX
/// Measures `[lo16, hi16]` inside an unfocused `NSTextField` via offscreen TextKit layout so
/// explicit `rect_query_gen` queries work even before a field editor attaches (password fields
/// measure bullet glyphs so raw secrets never enter temporary text storage).
NSRect mac_caret_or_range_in_layout(NSLayoutManager *lm, NSTextContainer *tc, NSUInteger len, NSUInteger a,
                                    NSUInteger b, CGFloat line_h, bool rtl) {
  if (len == 0u) return NSMakeRect(0.0, 0.0, 2.0, line_h);
  if (a < b) {
    const NSRange gr = [lm glyphRangeForCharacterRange:NSMakeRange(a, b - a) actualCharacterRange:nullptr];
    return [lm boundingRectForGlyphRange:gr inTextContainer:tc];
  }
  if (a < len) {
    const NSUInteger gi = [lm glyphIndexForCharacterAtIndex:a];
    const NSRect lineFrag = [lm lineFragmentRectForGlyphAtIndex:gi effectiveRange:nullptr];
    const NSPoint loc = [lm locationForGlyphAtIndex:gi];
    return NSMakeRect(NSMinX(lineFrag) + loc.x, NSMinY(lineFrag), 2.0, MAX(line_h, NSHeight(lineFrag)));
  }
  const NSRect extra = lm.extraLineFragmentUsedRect;
  if (!NSIsEmptyRect(extra)) {
    return NSMakeRect(NSMinX(extra), NSMinY(extra), 2.0, MAX(line_h, NSHeight(extra)));
  }
  const NSUInteger gi = [lm glyphIndexForCharacterAtIndex:len - 1u];
  const NSRect usedFrag = [lm lineFragmentUsedRectForGlyphAtIndex:gi effectiveRange:nullptr];
  const CGFloat endX = rtl ? NSMinX(usedFrag) : NSMaxX(usedFrag);
  return NSMakeRect(endX, NSMinY(usedFrag), 2.0, MAX(line_h, NSHeight(usedFrag)));
}

CGRect measure_unfocused_mac_field(NSTextField *field, NSString *raw, NSUInteger lo16, NSUInteger hi16,
                                   bool secure, bool is_range, bool rtl) {
  NSString *shown = raw ?: @"";
  if (secure && shown.length > 0u) {
    NSMutableString *masked = [NSMutableString stringWithCapacity:shown.length];
    for (NSUInteger i = 0u; i < shown.length; ++i) [masked appendString:@"\u2022"];
    shown = masked;
  }
  const NSRect draw = [field.cell drawingRectForBounds:field.bounds];
  NSTextStorage *storage = [[NSTextStorage alloc] initWithString:shown];
  NSFont *font = field.font ?: [NSFont systemFontOfSize:NSFont.systemFontSize];
  if (shown.length > 0u) [storage addAttribute:NSFontAttributeName value:font range:NSMakeRange(0u, shown.length)];
  NSLayoutManager *lm = [[NSLayoutManager alloc] init];
  const CGFloat wrap_w = field.usesSingleLineMode ? CGFLOAT_MAX : MAX(1.0, NSWidth(draw));
  NSTextContainer *tc = [[NSTextContainer alloc] initWithContainerSize:NSMakeSize(wrap_w, CGFLOAT_MAX)];
  tc.lineFragmentPadding = 2.0;
  [lm addTextContainer:tc];
  [storage addLayoutManager:lm];
  [lm ensureLayoutForTextContainer:tc];

  const NSUInteger len = shown.length;
  const NSUInteger a = MIN(lo16, len);
  const NSUInteger b = MIN(hi16, len);
  const CGFloat line_h = MAX(1.0, [lm defaultLineHeightForFont:font]);
  const NSRect local = mac_caret_or_range_in_layout(lm, tc, len, a, is_range ? b : a, line_h, rtl);
  return CGRectMake(NSMinX(draw) + NSMinX(local), NSMinY(draw) + NSMinY(local),
                    MAX(is_range ? 0.0 : 2.0, NSWidth(local)), MAX(1.0, NSHeight(local)));
}
#endif

}  // namespace

std::optional<nv::text_input::TextSelectionRect> measure_apple_selection_rect(
    NvAppleComponentHost *host, NvPlatformView *view, uint32_t query_start, uint32_t query_end, bool secure,
    bool composing, uint32_t query_gen, uint64_t style_rev, AppleRectInputCache *live_cache) {
  if (host == nil || view == nil || view.window == nil) return std::nullopt;
  NvPlatformView *root = [host contentContainerView];
  if (root == nil) return std::nullopt;

  const CGRect field_box = [root convertRect:view.bounds fromView:view];
  const float fx = static_cast<float>(CGRectGetMinX(field_box));
  const float fy = static_cast<float>(CGRectGetMinY(field_box));
  const float fw = static_cast<float>(CGRectGetWidth(field_box));
  const float fh = static_cast<float>(CGRectGetHeight(field_box));

#if TARGET_OS_OSX
  if (![view isKindOfClass:[NSTextField class]]) return std::nullopt;
  NSTextField *field = (NSTextField *)view;
  const bool rtl = field.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft;
  NSTextView *editor = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
  NSString *raw = editor != nil ? (editor.string ?: @"") : (field.stringValue ?: @"");
  const NSRange live_ns = editor != nil ? editor.selectedRange : NSMakeRange(0u, 0u);
  if (live_cache != nullptr && query_gen == 0u) {
    const NSRect vis = editor != nil ? editor.visibleRect : field.visibleRect;
    const AppleRectInputCache key{true, fx, fy, fw, fh, static_cast<float>(vis.origin.x),
                                  static_cast<float>(vis.origin.y), static_cast<size_t>(raw.length),
                                  static_cast<size_t>(raw.hash), static_cast<size_t>(live_ns.location),
                                  static_cast<size_t>(live_ns.length), style_rev, rtl, secure, composing};
    if (*live_cache == key) return std::nullopt;
    *live_cache = key;
  }
  const std::string utf8 = raw.UTF8String ?: "";
  const auto live_sel = editor != nil
                            ? utf8_selection_from_nsrange(utf8, live_ns).value_or(TextSelection{0u, 0u})
                            : TextSelection{0u, 0u};
  const auto q = resolve_rect_query(utf8, query_start, query_end, query_gen, live_sel);
  const NSUInteger lo16 = static_cast<NSUInteger>(utf8_byte_to_utf16_offset(utf8, q.lo));
  const NSUInteger hi16 = static_cast<NSUInteger>(utf8_byte_to_utf16_offset(utf8, q.hi));
  bool is_range = q.lo < q.hi;

  CGRect raw_in_root = CGRectZero;
  if (editor != nil && editor.layoutManager != nil && editor.textContainer != nil) {
    NSLayoutManager *lm = editor.layoutManager;
    NSTextContainer *tc = editor.textContainer;
    [lm ensureLayoutForTextContainer:tc];
    const NSUInteger len = raw.length;
    NSUInteger a = MIN(lo16, len);
    NSUInteger b = MIN(hi16, len);
    if (q.is_live && (editor.hasMarkedText || editor.markedRange.length > 0u)) {
      const NSRange sel = editor.selectedRange;
      if (sel.location != NSNotFound) {
        a = MIN(sel.location, len);
        b = MIN(sel.location + sel.length, len);
        is_range = (a < b);
      }
    }
    const NSPoint tc_origin = editor.textContainerOrigin;
    const CGFloat line_h = MAX(1.0, [lm defaultLineHeightForFont:(editor.font ?: field.font)]);
    NSRect r = mac_caret_or_range_in_layout(lm, tc, len, a, b, line_h, rtl);
    r.origin.x += tc_origin.x;
    r.origin.y += tc_origin.y;
    raw_in_root = [root convertRect:r fromView:editor];
  } else {
    const CGRect local = measure_unfocused_mac_field(field, raw, lo16, hi16, secure, is_range, rtl);
    raw_in_root = [root convertRect:local fromView:field];
  }
  return finalize_selection_rect(static_cast<float>(CGRectGetMinX(raw_in_root)),
                                 static_cast<float>(CGRectGetMinY(raw_in_root)),
                                 static_cast<float>(CGRectGetWidth(raw_in_root)),
                                 static_cast<float>(CGRectGetHeight(raw_in_root)), fx, fy, fw, fh, is_range, rtl,
                                 composing, query_gen);
#else
  (void)secure;
  if (![view conformsToProtocol:@protocol(UITextInput)]) return std::nullopt;
  UIView<UITextInput> *input = (UIView<UITextInput> *)view;
  const bool rtl = view.effectiveUserInterfaceLayoutDirection == UIUserInterfaceLayoutDirectionRightToLeft;
  NSString *raw = [view isKindOfClass:[UITextField class]] ? (((UITextField *)view).text ?: @"")
                : [view isKindOfClass:[UITextView class]]  ? (((UITextView *)view).text ?: @"")
                                                           : @"";
  if (live_cache != nullptr && query_gen == 0u) {
    const CGPoint sc = [view isKindOfClass:[UIScrollView class]] ? ((UIScrollView *)view).contentOffset : CGPointZero;
    UITextRange *sel_r = input.selectedTextRange;
    const size_t s0 = sel_r != nil ? static_cast<size_t>(std::max<NSInteger>(
                                         0, [input offsetFromPosition:input.beginningOfDocument toPosition:sel_r.start]))
                                   : 0u;
    const size_t s1 = sel_r != nil ? static_cast<size_t>(std::max<NSInteger>(
                                         0, [input offsetFromPosition:input.beginningOfDocument toPosition:sel_r.end]))
                                   : 0u;
    const AppleRectInputCache key{true, fx, fy, fw, fh, static_cast<float>(sc.x), static_cast<float>(sc.y),
                                  static_cast<size_t>(raw.length), static_cast<size_t>(raw.hash), s0,
                                  s1 >= s0 ? (s1 - s0) : 0u, style_rev, rtl, secure, composing};
    if (*live_cache == key) return std::nullopt;
    *live_cache = key;
  }
  const std::string utf8 = raw.UTF8String ?: "";
  const auto live_sel = read_text_input_selection(view, utf8).value_or(TextSelection{0u, 0u});
  const auto q = resolve_rect_query(utf8, query_start, query_end, query_gen, live_sel);
  const NSInteger lo16 = static_cast<NSInteger>(utf8_byte_to_utf16_offset(utf8, q.lo));
  const NSInteger hi16 = static_cast<NSInteger>(utf8_byte_to_utf16_offset(utf8, q.hi));
  const bool is_range = q.lo < q.hi;

  UITextPosition *p0 = [input positionFromPosition:input.beginningOfDocument offset:lo16];
  UITextPosition *p1 = is_range ? [input positionFromPosition:input.beginningOfDocument offset:hi16] : p0;
  CGRect local = CGRectNull;
  if (is_range && p0 != nil && p1 != nil) {
    UITextRange *range = [input textRangeFromPosition:p0 toPosition:p1];
    if (range != nil) {
      for (UITextSelectionRect *sr in [input selectionRectsForRange:range]) {
        if (!CGRectIsEmpty(sr.rect)) local = CGRectIsNull(local) ? sr.rect : CGRectUnion(local, sr.rect);
      }
    }
  }
  if (CGRectIsNull(local) && p0 != nil) {
    local = [input caretRectForPosition:p0];
  }
  if (CGRectIsNull(local) || CGRectIsEmpty(local)) {
    local = CGRectMake(0.0, 0.0, 2.0, MAX(1.0, CGRectGetHeight(view.bounds)));
  }
  const CGRect raw_in_root = [root convertRect:local fromView:view];
  return finalize_selection_rect(static_cast<float>(CGRectGetMinX(raw_in_root)),
                                 static_cast<float>(CGRectGetMinY(raw_in_root)),
                                 static_cast<float>(CGRectGetWidth(raw_in_root)),
                                 static_cast<float>(CGRectGetHeight(raw_in_root)), fx, fy, fw, fh, is_range, rtl,
                                 composing, query_gen);
#endif
}

}  // namespace nv::text_input::apple
