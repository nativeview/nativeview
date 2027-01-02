#import <nv/apple/text_core.h>
#import <nv/apple/text_layout.h>

#include <algorithm>
#include <vector>

namespace nv::apple {

CGFloat fixed_line_height(NSParagraphStyle *para) {
  return para != nil && para.maximumLineHeight > 0.0 && para.minimumLineHeight == para.maximumLineHeight
             ? para.maximumLineHeight : 0.0;
}

void configure_css_text_container(NSTextContainer *container, uint32_t max_lines) {
  container.lineFragmentPadding = 0.0;
  container.maximumNumberOfLines = static_cast<NSUInteger>(max_lines);
  container.lineBreakMode = max_lines > 0u ? NSLineBreakByTruncatingTail : NSLineBreakByWordWrapping;
}

}  // namespace nv::apple

using nv::apple::fixed_line_height;

@implementation NvCssLineBaselines

- (BOOL)layoutManager:(NSLayoutManager *)layoutManager shouldSetLineFragmentRect:(inout CGRect *)lineFragmentRect
 lineFragmentUsedRect:(inout CGRect *)lineFragmentUsedRect baselineOffset:(inout CGFloat *)baselineOffset
      inTextContainer:(NSTextContainer *)textContainer forGlyphRange:(NSRange)glyphRange {
  (void)textContainer;
  NSTextStorage *storage = layoutManager.textStorage;
  const NSRange chars = [layoutManager characterRangeForGlyphRange:glyphRange actualGlyphRange:nullptr];
  if (storage == nil || chars.length == 0u || NSMaxRange(chars) > storage.length) return NO;
  const CGFloat height = fixed_line_height([storage attribute:NSParagraphStyleAttributeName atIndex:chars.location effectiveRange:nullptr]);
  __block CGFloat baseline = 0.0, maxAsc = 0.0, maxDesc = 0.0, maxLead = 0.0;
  [storage enumerateAttribute:NSFontAttributeName inRange:chars options:0
                   usingBlock:^(NvPlatformFont *font, NSRange, BOOL *) {
                     if (font == nil) return;
                     if (height > 0.0) baseline = std::max(baseline, (height - (font.ascender - font.descender)) * 0.5 + font.ascender);
                     else { maxAsc = std::max(maxAsc, font.ascender); maxDesc = std::max(maxDesc, -font.descender); maxLead = std::max(maxLead, std::max<CGFloat>(0.0, font.leading)); }
                   }];
  if (height > 0.0) { if (baseline <= 0.0) return NO; *baselineOffset = baseline; return YES; }
  if (maxAsc <= 0.0) return NO;
  const CGFloat lh = std::max<CGFloat>(maxAsc + maxDesc + maxLead, 1.0);
  lineFragmentRect->size.height = lh; lineFragmentUsedRect->size.height = lh; *baselineOffset = maxAsc;
  return YES;
}

@end

@implementation NvAppleTextLayoutManager

- (void)drawGlyphsForGlyphRange:(NSRange)glyphsToShow atPoint:(CGPoint)origin {
  [self drawLines:NV_APPLE_TEXT_LINES_BEHIND forGlyphRange:glyphsToShow atPoint:origin];
  [super drawGlyphsForGlyphRange:glyphsToShow atPoint:origin];
  [self drawLines:NV_TEXT_DECORATION_LINE_THROUGH forGlyphRange:glyphsToShow atPoint:origin];
}

- (void)drawLines:(uint8_t)which forGlyphRange:(NSRange)glyphsToShow atPoint:(CGPoint)origin {
  NSTextStorage *storage = self.textStorage;
#if TARGET_OS_OSX
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
  NSColor *fallback = NSColor.labelColor;
#else
  CGContextRef ctx = UIGraphicsGetCurrentContext();
  UIColor *fallback = UIColor.labelColor;
#endif
  const NSRange chars = [self characterRangeForGlyphRange:glyphsToShow actualGlyphRange:nullptr];
  if (ctx == nullptr || chars.length == 0u || NSMaxRange(chars) > storage.length) return;
  [storage enumerateAttribute:@"nv.text.deco" inRange:chars options:0 usingBlock:^(id value, NSRange range, BOOL *) {
    NvAppleTextDecoration deco{};
    if (!nv_apple_text_decoration_from_value(value, &deco)) return;
    const uint8_t lines = nv_apple_text_decoration_custom_lines(deco, true) & which;
    if (lines == 0u) return;
    // One value may span runs of different fonts or colors.
    [storage enumerateAttributesInRange:range options:0 usingBlock:^(NSDictionary<NSAttributedStringKey, id> *attrs, NSRange run, BOOL *) {
      CTFontRef font = (__bridge CTFontRef)attrs[NSFontAttributeName];
      CGColorRef color = [(attrs[NSForegroundColorAttributeName] ?: fallback) CGColor];
      NSNumber *shiftNum = attrs[NSBaselineOffsetAttributeName];
      const CGFloat shift = shiftNum != nil ? static_cast<CGFloat>(shiftNum.doubleValue) : 0.0;
      const NSRange glyphs = [self glyphRangeForCharacterRange:run actualCharacterRange:nullptr];
      [self enumerateLineFragmentsForGlyphRange:glyphs usingBlock:^(CGRect fragment, CGRect usedRect, NSTextContainer *, NSRange inLine, BOOL *) {
        if (inLine.length == 0u) return;
        struct VisualGlyph { CGFloat x; NSUInteger charIdx; NSUInteger glyphIdx; };
        std::vector<VisualGlyph> visual;
        visual.reserve(inLine.length);
        for (NSUInteger gi = inLine.location, end = NSMaxRange(inLine); gi < end; ++gi) {
          const NSGlyphProperty prop = [self propertyForGlyphAtIndex:gi];
          if ((prop & (NSGlyphPropertyNull | NSGlyphPropertyControlCharacter)) != 0) continue;
          const NSUInteger ci = [self characterIndexForGlyphAtIndex:gi];
          const CGFloat gx = fragment.origin.x + [self locationForGlyphAtIndex:gi].x;
          visual.push_back({gx, ci, gi});
        }
        if (visual.empty()) return;
        std::stable_sort(visual.begin(), visual.end(), [](const VisualGlyph &a, const VisualGlyph &b) { return a.x < b.x; });
        const CGFloat lineRight = CGRectGetMaxX(usedRect);
        bool open = false;
        CGFloat segLo = 0.0, segHi = 0.0, baseline = 0.0;
        const auto flush = [&]() {
          if (open && segHi > segLo) {
            nv_apple_text_draw_decoration(ctx, font, deco, lines, color, origin.x + segLo, origin.x + segHi, baseline, 1.0);
          }
          open = false;
        };
        for (size_t i = 0; i < visual.size(); ++i) {
          const VisualGlyph &g = visual[i];
          if (!NSLocationInRange(g.charIdx, run)) { flush(); continue; }
          size_t next = i + 1;
          while (next < visual.size() && visual[next].x <= g.x + 0.01) ++next;
          const CGFloat gLo = g.x;
          const CGFloat gHi = next < visual.size() ? visual[next].x : lineRight;
          if (!(gHi > gLo)) continue;
          if (open && gLo <= segHi + 0.5) {
            segHi = std::max(segHi, gHi);
          } else {
            flush();
            open = true;
            segLo = gLo;
            segHi = gHi;
            baseline = origin.y + fragment.origin.y + [self locationForGlyphAtIndex:g.glyphIdx].y - shift;
          }
        }
        flush();
      }];
    }];
  }];
}

@end
