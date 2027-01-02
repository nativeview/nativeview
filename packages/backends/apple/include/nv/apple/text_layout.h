#pragma once

#import <nv/apple/support.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// `NSLayoutManagerDelegate` putting each fixed-height line's (`minimumLineHeight ==
/// maximumLineHeight`) baseline where CSS does (CSS 2.1 §10.8.1 half-leading, from the fonts
/// TextKit actually set on that line, fallbacks included) instead of TextKit's bottom-anchored one;
/// line rects are unchanged. Layout managers hold delegates weakly: the owner keeps it alive.
@interface NvCssLineBaselines : NSObject <NSLayoutManagerDelegate>
@end

/// TextKit layout manager that also draws the lines no text attribute of the system describes
/// (see `nv_apple_text_decoration_custom_lines`), for the text views that hold a selection.
@interface NvAppleTextLayoutManager : NSLayoutManager
@end

namespace nv::apple {

/// Zero `lineFragmentPadding` (CSS text starts at the content edge) and, for `max_lines > 0`, at
/// most that many lines, the last one ending in an ellipsis as `-webkit-line-clamp` does.
void configure_css_text_container(NSTextContainer *container, uint32_t max_lines);

/// The line height of `para` when it is fixed (`minimumLineHeight == maximumLineHeight`), else `0`.
CGFloat fixed_line_height(NSParagraphStyle *_Nullable para);

/// Returns `true` when every paragraph in `text` is left-anchored (explicit left alignment, or
/// natural alignment with non-RTL base direction and no strong RTL characters).
bool text_is_left_anchored(NSAttributedString *_Nullable text);

/// Idempotently prewarms CoreText system font descriptors and `CTFramesetter` on a
/// user-initiated-QoS background queue without touching main-thread-only AppKit/UIKit objects.
void prewarm_text_stack_async() noexcept;

/// Returns `true` once `prewarm_text_stack_async()` has finished warming the CoreText stack.
bool is_text_stack_prewarmed() noexcept;

}  // namespace nv::apple

/// One immutable zero-inset CoreText layout of an attributed string at a box width: the single
/// thread-safe geometry Apple hosts measure (`native_paragraph_measure`), draw, and hit-test with.
@interface NvAppleTextLayout : NSObject

- (instancetype)initWithText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines;
- (instancetype)init NS_UNAVAILABLE;

/// Thread-safe bounded LRU handoff cache shared between off-main-thread measurement, first draw,
/// and paragraph hit-testing (never caches sensitive/password text or oversized strings).
+ (NvAppleTextLayout *)cachedLayoutForText:(NSAttributedString *)text
                                     width:(CGFloat)width
                                  maxLines:(uint32_t)maxLines;

/// Clears the shared layout handoff cache and bumps `cacheGeneration` (memory pressure / Dynamic Type).
+ (void)clearSharedCache;
+ (uint64_t)cacheGeneration;
+ (void)getCacheStatsHits:(nullable uint64_t *)hits
                   misses:(nullable uint64_t *)misses
                  entries:(nullable NSUInteger *)entries;
+ (void)resetCacheStats;

@property (nonatomic, readonly) NSAttributedString *text;
@property (nonatomic, readonly) CGFloat width;
@property (nonatomic, readonly) uint32_t maxLines;

/// The laid-out text's used size (unrounded; `native_paragraph_measure` reports its ceiling).
@property (nonatomic, readonly) CGSize size;

/// How far the lines of `text-decoration` reach over the edges of a box of `height`, when the
/// layout starts `top` below its upper edge. `0` when they stay inside.
- (CGFloat)overflowInHeight:(CGFloat)height from:(CGFloat)top;

/// `YES` when this layout already is `text` at `width` / `maxLines`.
- (BOOL)isLayoutOfText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines;

/// `YES` when this layout matches `text` and `maxLines` (paired with a caller's cached draw width).
- (BOOL)matchesText:(NSAttributedString *)text maxLines:(uint32_t)maxLines;

/// Draws every laid-out glyph (and run backgrounds) with the layout's top-left at `origin`.
- (void)drawAtPoint:(CGPoint)origin;

/// UTF-16 index of the character whose glyph box holds `point` (layout coordinates, top-left
/// origin), or `NSNotFound` outside every glyph (between lines, past a line's end, trailing spaces).
- (NSUInteger)characterIndexAtPoint:(CGPoint)point;

/// Zero-based laid-out line index containing UTF-16 `index` (clamped to last line).
- (NSInteger)lineIndexForCharacterIndex:(NSUInteger)index;
/// UTF-16 character range of `lineIndex`, or `{NSNotFound, 0}` if out of bounds.
- (NSRange)characterRangeForLineIndex:(NSInteger)lineIndex;
/// Bounding rect (layout coordinates, top-left origin) covering UTF-16 `range`, or `CGRectZero`.
- (CGRect)boundingRectForCharacterRange:(NSRange)range;
/// Exact CoreText placeholder box (layout coordinates, top-left origin) for the `U+FFFC`
/// character at UTF-16 `index`, or `CGRectNull` when not placed on a visible line.
- (CGRect)placeholderRectForCharacterIndex:(NSUInteger)index;

@end

NS_ASSUME_NONNULL_END
