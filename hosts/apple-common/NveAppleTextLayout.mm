#import "NveAppleTextLayout.h"

#include <algorithm>
#include <cmath>

namespace {

/// The fixed line height of `para` (`minimumLineHeight == maximumLineHeight`), or `0` (auto).
CGFloat fixed_line_height(NSParagraphStyle *para) {
  return para != nil && para.maximumLineHeight > 0.0 && para.minimumLineHeight == para.maximumLineHeight
             ? para.maximumLineHeight
             : 0.0;
}

}  // namespace

namespace nve::apple {

void configure_css_text_container(NSTextContainer *container, uint32_t max_lines) {
  container.lineFragmentPadding = 0.0;
  container.maximumNumberOfLines = static_cast<NSUInteger>(max_lines);
  // Truncation applies to the last line only; without a cap, lines wrap as their paragraph says.
  container.lineBreakMode = max_lines > 0u ? NSLineBreakByTruncatingTail : NSLineBreakByWordWrapping;
}

}  // namespace nve::apple

@implementation NveAppleTextLayout {
  NSTextStorage *_storage;  // owns `_layout`, which only references it weakly
  NSLayoutManager *_layout;
  NSTextContainer *_container;
  NveCssLineBaselines *_baselines;  // `_layout`'s (weak) delegate
}

- (instancetype)initWithText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  if ((self = [super init])) {
    _text = [text copy];
    _width = width;
    _maxLines = maxLines;
    _storage = [[NSTextStorage alloc] initWithAttributedString:_text];
    _layout = [[NSLayoutManager alloc] init];
    _baselines = [[NveCssLineBaselines alloc] init];
    _layout.delegate = _baselines;
    _container = [[NSTextContainer alloc] initWithSize:CGSizeMake(width, CGFLOAT_MAX)];
    nve::apple::configure_css_text_container(_container, maxLines);
    [_layout addTextContainer:_container];
    [_storage addLayoutManager:_layout];
    [_layout ensureLayoutForTextContainer:_container];
  }
  return self;
}

- (CGSize)size {
  return [_layout usedRectForTextContainer:_container].size;
}

- (BOOL)isLayoutOfText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  return width == _width && maxLines == _maxLines && (text == _text || [text isEqualToAttributedString:_text]);
}

- (void)drawAtPoint:(CGPoint)origin {
  const NSRange glyphs = [_layout glyphRangeForTextContainer:_container];
  [_layout drawBackgroundForGlyphRange:glyphs atPoint:origin];
  [_layout drawGlyphsForGlyphRange:glyphs atPoint:origin];
}

- (NSUInteger)characterIndexAtPoint:(CGPoint)point {
  const NSRange laidOut = [_layout glyphRangeForTextContainer:_container];
  if (laidOut.length == 0u) return NSNotFound;
  const NSUInteger glyph = [_layout glyphIndexForPoint:point inTextContainer:_container fractionOfDistanceThroughGlyph:nullptr];
  if (!NSLocationInRange(glyph, laidOut)) return NSNotFound;
  // Horizontally inside the glyph's box (visual order, so BiDi lines hit the glyph under `point`).
  const CGRect box = [_layout boundingRectForGlyphRange:NSMakeRange(glyph, 1u) inTextContainer:_container];
  if (point.x < CGRectGetMinX(box) || point.x >= CGRectGetMaxX(box)) return NSNotFound;
  const NSUInteger index = [_layout characterIndexForGlyphAtIndex:glyph];
  if (index >= _storage.length) return NSNotFound;
  const unichar ch = [_storage.string characterAtIndex:index];
  if ([NSCharacterSet.whitespaceAndNewlineCharacterSet characterIsMember:ch]) return NSNotFound;
  // Vertically inside the font's content area around its baseline, like a CSS inline box (the
  // half-leading above and below belongs to the line, not the text).
  NvePlatformFont *font = [_storage attribute:NSFontAttributeName atIndex:index effectiveRange:nullptr];
  if (font == nil) return NSNotFound;
  const CGRect line = [_layout lineFragmentRectForGlyphAtIndex:glyph effectiveRange:nullptr];
  const CGFloat baseline = CGRectGetMinY(line) + [_layout locationForGlyphAtIndex:glyph].y;
  if (point.y < baseline - font.ascender || point.y >= baseline - font.descender) return NSNotFound;
  return index;
}

@end

@implementation NveCssLineBaselines

- (BOOL)layoutManager:(NSLayoutManager *)layoutManager
    shouldSetLineFragmentRect:(inout CGRect *)lineFragmentRect
         lineFragmentUsedRect:(inout CGRect *)lineFragmentUsedRect
               baselineOffset:(inout CGFloat *)baselineOffset
              inTextContainer:(NSTextContainer *)textContainer
                forGlyphRange:(NSRange)glyphRange {
  (void)lineFragmentRect;
  (void)lineFragmentUsedRect;
  (void)textContainer;
  NSTextStorage *storage = layoutManager.textStorage;
  const NSRange chars = [layoutManager characterRangeForGlyphRange:glyphRange actualGlyphRange:nullptr];
  if (storage == nil || chars.length == 0u || NSMaxRange(chars) > storage.length) return NO;
  // TextKit lays the line out with the paragraph style at its first character.
  const CGFloat height =
      fixed_line_height([storage attribute:NSParagraphStyleAttributeName atIndex:chars.location effectiveRange:nullptr]);
  if (height <= 0.0) return NO;
  // CSS: every inline box puts half its leading above its content area; the line's baseline sits
  // below the tallest such top (all of this line's runs share the line height).
  __block CGFloat baseline = 0.0;
  [storage enumerateAttribute:NSFontAttributeName
                       inRange:chars
                       options:0
                    usingBlock:^(NvePlatformFont *font, NSRange, BOOL *) {
                      if (font == nil) return;
                      const CGFloat content = font.ascender - font.descender;
                      baseline = std::max(baseline, (height - content) * 0.5 + font.ascender);
                    }];
  if (baseline <= 0.0) return NO;
  *baselineOffset = baseline;
  return YES;
}

@end
