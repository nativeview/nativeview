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

@interface NveAppleTextLayout () <NSLayoutManagerDelegate>
@end

@implementation NveAppleTextLayout {
  NSTextStorage *_storage;  // owns `_layout`, which only references it weakly
  NSLayoutManager *_layout;
  NSTextContainer *_container;
  BOOL _sawFirstLine;
}

- (instancetype)initWithText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  if ((self = [super init])) {
    _text = [text copy];
    _width = width;
    _maxLines = maxLines;
    _storage = [[NSTextStorage alloc] initWithAttributedString:_text];
    _layout = [[NSLayoutManager alloc] init];
    _layout.delegate = self;
    _container = [[NSTextContainer alloc] initWithSize:CGSizeMake(width, CGFLOAT_MAX)];
    _container.lineFragmentPadding = 0.0;
    if (maxLines > 0u) {
      _container.maximumNumberOfLines = static_cast<NSUInteger>(maxLines);
      _container.lineBreakMode = NSLineBreakByTruncatingTail;  // applies to the last line only
    }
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

#pragma mark - NSLayoutManagerDelegate

- (BOOL)layoutManager:(NSLayoutManager *)layoutManager
    shouldSetLineFragmentRect:(inout CGRect *)lineFragmentRect
         lineFragmentUsedRect:(inout CGRect *)lineFragmentUsedRect
               baselineOffset:(inout CGFloat *)baselineOffset
              inTextContainer:(NSTextContainer *)textContainer
                forGlyphRange:(NSRange)glyphRange {
  (void)lineFragmentRect;
  (void)lineFragmentUsedRect;
  (void)textContainer;
  const NSRange chars = [layoutManager characterRangeForGlyphRange:glyphRange actualGlyphRange:nullptr];
  if (chars.length == 0u) return NO;
  // TextKit lays the line out with the paragraph style at its first character.
  const CGFloat height =
      fixed_line_height([_storage attribute:NSParagraphStyleAttributeName atIndex:chars.location effectiveRange:nullptr]);
  if (height <= 0.0) return NO;
  // CSS: every inline box puts half its leading above its content area; the line's baseline sits
  // below the tallest such top (all of this line's runs share the line height).
  __block CGFloat baseline = 0.0;
  [_storage enumerateAttribute:NSFontAttributeName
                       inRange:chars
                       options:0
                    usingBlock:^(NvePlatformFont *font, NSRange, BOOL *) {
                      if (font == nil) return;
                      const CGFloat content = font.ascender - font.descender;
                      baseline = std::max(baseline, (height - content) * 0.5 + font.ascender);
                    }];
  if (baseline <= 0.0) return NO;
  if (!_sawFirstLine) {
    _sawFirstLine = YES;
    _firstLineLift = *baselineOffset - baseline;
  }
  *baselineOffset = baseline;
  return YES;
}

@end
