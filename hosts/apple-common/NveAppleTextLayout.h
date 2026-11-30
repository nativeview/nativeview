#pragma once

#import "NveAppleSupport.h"

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// One zero-inset TextKit layout of an attributed string at a box width: the single geometry Apple
/// hosts draw, hit-test, and place the field editor with (`native_paragraph_measure` sizes the box
/// with the same TextKit line breaking). Each fixed-height line (`minimumLineHeight ==
/// maximumLineHeight`) gets its baseline where CSS puts it (CSS 2.1 §10.8.1 half-leading, from the
/// fonts TextKit actually set on that line, fallbacks included) instead of TextKit's bottom-anchored
/// one; line rects, and so the measured size, are unchanged. `max_lines > 0` caps the lines and
/// ends the last one with an ellipsis, as `-webkit-line-clamp` does.
@interface NveAppleTextLayout : NSObject

- (instancetype)initWithText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines;
- (instancetype)init NS_UNAVAILABLE;

@property (nonatomic, readonly) NSAttributedString *text;
@property (nonatomic, readonly) CGFloat width;
@property (nonatomic, readonly) uint32_t maxLines;

/// The laid-out text's used size (unrounded; `native_paragraph_measure` reports its ceiling).
@property (nonatomic, readonly) CGSize size;

/// `YES` when this layout already is `text` at `width` / `maxLines` (callers cache one per view).
- (BOOL)isLayoutOfText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines;

/// Draws every laid-out glyph (and run backgrounds) with the layout's top-left at `origin`.
- (void)drawAtPoint:(CGPoint)origin;

/// UTF-16 index of the character whose glyph box holds `point` (layout coordinates, top-left
/// origin), or `NSNotFound` outside every glyph (between lines, past a line's end, trailing spaces).
- (NSUInteger)characterIndexAtPoint:(CGPoint)point;

/// How far this layout lifts its first line's glyphs above TextKit's default placement (what a
/// plain TextKit view, e.g. the field editor, would draw), in points.
@property (nonatomic, readonly) CGFloat firstLineLift;

@end

NS_ASSUME_NONNULL_END
