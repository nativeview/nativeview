#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/support.h>

#include <algorithm>
#include <cmath>

namespace nv::apple {

inline NSRect sanitize_editor_box(NSRect r) noexcept {
  const CGFloat x = std::isfinite(r.origin.x) ? r.origin.x : 0.0;
  const CGFloat y = std::isfinite(r.origin.y) ? r.origin.y : 0.0;
  const CGFloat w = (std::isfinite(r.size.width) && r.size.width > 0.0) ? r.size.width : 0.0;
  const CGFloat h = (std::isfinite(r.size.height) && r.size.height > 0.0) ? r.size.height : 0.0;
  return NSMakeRect(x, y, w, h);
}

inline NSRange clamp_composed_range(NSString *str, NSRange r) {
  const NSUInteger len = str.length;
  if (len == 0u) return NSMakeRange(0, 0);
  NSUInteger loc = std::min(r.location, len);
  if (loc < len) {
    const NSRange cluster = [str rangeOfComposedCharacterSequenceAtIndex:loc];
    if (cluster.location < loc) loc = cluster.location;
  }
  const NSUInteger rawLen = std::min(r.length, len - loc);
  if (rawLen == 0u) return NSMakeRange(loc, 0);
  return [str rangeOfComposedCharacterSequencesForRange:NSMakeRange(loc, rawLen)];
}

inline bool is_left_anchored_selectable_text(NSAttributedString *text) {
  if (text.length == 0u) return true;
  NSString *str = text.string;
  for (NSUInteger i = 0u, len = str.length; i < len; ++i) {
    const unichar ch = [str characterAtIndex:i];
    if ((ch >= 0x0590u && ch <= 0x08FFu) || ch == 0x200Fu ||
        (ch >= 0xFB1Du && ch <= 0xFDFFu) || (ch >= 0xFE70u && ch <= 0xFEFFu)) {
      return false;
    }
  }
  __block bool ok = true;
  [text enumerateAttribute:NSParagraphStyleAttributeName
                   inRange:NSMakeRange(0u, text.length)
                   options:0
                usingBlock:^(NSParagraphStyle *ps, NSRange, BOOL *stop) {
                  if (ps == nil) return;
                  if (ps.alignment == NSTextAlignmentCenter || ps.alignment == NSTextAlignmentRight ||
                      ps.alignment == NSTextAlignmentJustified ||
                      (ps.alignment == NSTextAlignmentNatural &&
                       ps.baseWritingDirection == NSWritingDirectionRightToLeft)) {
                    ok = false;
                    *stop = YES;
                  }
                }];
  return ok;
}

inline void draw_custom_deco_for_layout_manager(NSLayoutManager *lm, NSRange glyphsToShow, NSPoint origin) {
  NSTextStorage *storage = lm.textStorage;
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
  if (storage == nil || ctx == nullptr || glyphsToShow.length == 0u) return;
  const NSRange chars = [lm characterRangeForGlyphRange:glyphsToShow actualGlyphRange:nullptr];
  if (chars.length == 0u || NSMaxRange(chars) > storage.length) return;
  CGContextSaveGState(ctx);
  [storage enumerateAttribute:@"nv.text.deco"
                      inRange:chars
                      options:0
                   usingBlock:^(NSNumber *packed, NSRange r, BOOL *) {
                     if (packed == nil) return;
                     const uint32_t raw = packed.unsignedIntValue;
                     const uint8_t deco = static_cast<uint8_t>((raw >> 8u) & 0xFFu);
                     const uint8_t dstyle = static_cast<uint8_t>(raw & 0xFFu);
                     const bool drawWavy = (deco & NV_TEXT_DECORATION_UNDERLINE) != 0u &&
                                           dstyle == NV_TEXT_DECORATION_STYLE_WAVY;
                     const bool drawOver = (deco & NV_TEXT_DECORATION_OVERLINE) != 0u;
                     if (!drawWavy && !drawOver) return;
                     NSFont *f = [storage attribute:NSFontAttributeName atIndex:r.location effectiveRange:nullptr];
                     NSColor *fg = [storage attribute:NSForegroundColorAttributeName atIndex:r.location effectiveRange:nullptr];
                     const CGFloat asc = f != nil ? f.ascender : 12.0;
                     const CGFloat uPos = f != nil ? f.underlinePosition : -2.0;
                     const CGFloat thick = f != nil ? std::max<CGFloat>(1.0, f.underlineThickness) : 1.0;
                     CGContextSetStrokeColorWithColor(ctx, (fg ?: NSColor.labelColor).CGColor);
                     const NSRange gr = [lm glyphRangeForCharacterRange:r actualCharacterRange:nullptr];
                     [lm enumerateLineFragmentsForGlyphRange:gr
                                                  usingBlock:^(NSRect, NSRect, NSTextContainer *tc, NSRange lgr, BOOL *) {
                                                    const NSRange seg = NSIntersectionRange(gr, lgr);
                                                    if (seg.length == 0u) return;
                                                    const NSRect b = [lm boundingRectForGlyphRange:seg inTextContainer:tc];
                                                    const CGFloat lo = origin.x + b.origin.x, hi = lo + b.size.width;
                                                    const CGFloat baseY = origin.y + b.origin.y +
                                                                          [lm.typesetter baselineOffsetInLayoutManager:lm glyphIndex:seg.location];
                                                    if (drawWavy) draw_styled_text_rule(ctx, lo, hi, baseY - uPos, dstyle, thick);
                                                    if (drawOver) draw_styled_text_rule(ctx, lo, hi, baseY - asc + thick * 0.5, dstyle, thick);
                                                  }];
                   }];
  CGContextRestoreGState(ctx);
}

}  // namespace nv::apple
