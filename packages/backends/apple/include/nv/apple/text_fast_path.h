#pragma once

#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <TargetConditionals.h>
#if !TARGET_OS_OSX && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#endif

#include <stdbool.h>
#include <stdint.h>

NS_ASSUME_NONNULL_BEGIN

/// A view that lays its content out in its node's CSS content box (border + padding) rather than
/// its frame (the border box).
@protocol NvContentBoxView
- (void)setNvContentBox:(CGRect)contentBox;
@end

/// Text views that support resetting mutable state before entering the same-frame recycle pool.
@protocol NvRecyclableTextView <NSObject>
- (void)nvResetForRecycle;
@end

/// Cached single-line CoreText shaping entry built with `kCTForegroundColorFromContextAttributeName`
/// so changing foreground color reuses the shaped `CTLineRef` without re-shaping.
@interface NvAppleSingleLineEntry : NSObject
@property (nonatomic, readonly) CTLineRef line;
@property (nonatomic, readonly) CGFloat visibleWidth;
@property (nonatomic, readonly) CGFloat ascent;
@property (nonatomic, readonly) CGFloat descent;
@property (nonatomic, readonly) CGFloat leading;
@property (nonatomic, readonly) CGFloat lineHeight;
@property (nonatomic, readonly) CGFloat baselineOffset;
@property (nonatomic, readonly) CGFloat flushFactor;
@property (nonatomic, readonly) BOOL hasColorGlyphs;
- (instancetype)initWithLine:(CTLineRef)line
                visibleWidth:(CGFloat)vw
                      ascent:(CGFloat)asc
                     descent:(CGFloat)desc
                     leading:(CGFloat)lead
                  lineHeight:(CGFloat)lh
              baselineOffset:(CGFloat)bo
                 flushFactor:(CGFloat)ff
              hasColorGlyphs:(BOOL)cg;
@end

/// Bounded thread-safe LRU cache of color-independent single-line `CTLineRef` entries.
@interface NvAppleSingleLineLineCache : NSObject

/// Returns a cached single-line CoreText entry if `text` is eligible for the single-line fast path
/// (no hard newlines, no inline background/custom decorations, no baseline-offset shifts, no
/// multi-color runs, no mixed-BiDi ambiguity, and fits inside `width` when finite). Returns `nil`
/// when full paragraph layout (`NvAppleTextLayout`) is required.
/// `outColorRgba` receives the canonical NV little-endian `[r, g, b, a]` packed `uint32_t`
/// (`R = rgba & 0xFF`, `G = (rgba >> 8) & 0xFF`, `B = (rgba >> 16) & 0xFF`, `A = (rgba >> 24) & 0xFF`).
+ (nullable NvAppleSingleLineEntry *)cachedEntryForText:(NSAttributedString *)text
                                                  width:(CGFloat)width
                                               maxLines:(uint32_t)maxLines
                                           outColorRgba:(nullable uint32_t *)outColorRgba;

+ (void)clearSharedCache;
+ (uint64_t)cacheGeneration;
+ (void)getCacheStatsHits:(nullable uint64_t *)hits
                   misses:(nullable uint64_t *)misses
                  entries:(nullable NSUInteger *)entries;
+ (void)resetCacheStats;

@end

/// Lightweight CoreText `CALayer` bypassing `UILabel` overhead and UIKit accessibility churn on
/// rapid updates. Draws cached color-independent single-line `CTLineRef`s directly (or 2-channel
/// 16-bit gray+alpha monochrome bitmaps when eligible) and falls back to `NvAppleTextLayout` for
/// wrapped/multi-line or rich-decorated paragraphs while dropping transient layout state after paint.
@interface NvAppleFastTextLayer : CALayer
@property (nonatomic, copy, nullable) NSAttributedString *nvAttributedText;
@property (nonatomic, assign) CGRect nvContentBox;
@property (nonatomic, assign) BOOL nvHasContentBox;
@property (nonatomic, assign) uint32_t nvMaxLines;
@property (nonatomic, assign) BOOL nvNoWrap;
@property (nonatomic, assign) BOOL nvOverline;
@property (nonatomic, assign) uint32_t nvOverlineRgba;
/// When `YES`, suppresses passive `display`/`drawInContext:` (used while a materialized `UITextView`
/// owns rendering so selectable text never double-paints).
@property (nonatomic, assign) BOOL nvSuppressPassiveDraw;
@property (nonatomic, readonly) BOOL nvUsedSingleLineFastPath;
@property (nonatomic, readonly) BOOL nvUsedMonochromeBacking;
- (void)nvReset;
@end

#if !TARGET_OS_OSX && !TARGET_OS_WATCH
/// Non-selectable text view backed directly by `NvAppleFastTextLayer`, bypassing `UILabel`
/// overhead and UIKit accessibility stalls on rapid updates.
@interface NvIosLabelView : UIView <NvRecyclableTextView, NvContentBoxView>
@property (nonatomic, copy, nullable) NSAttributedString *attributedText;
@property (nonatomic, copy, nullable) NSString *text;
@property (nonatomic, assign) uint32_t nvMaxLines;
@property (nonatomic, assign) BOOL nvNoWrap;
@property (nonatomic, assign) BOOL nvOverline;
@property (nonatomic, assign) uint32_t nvOverlineRgba;
@end

/// Selectable text view (`user-select: text | all`) painting passively via `NvAppleFastTextLayer`
/// and deferring `UITextView` TextKit stack allocation until first hit-test / selection, tearing
/// down the `UITextView` stack automatically when selection ends or the view becomes passive.
@interface NvIosSelectableTextView : UIView <NvRecyclableTextView, NvContentBoxView, UITextViewDelegate>
@property (nonatomic, copy, nullable) NSAttributedString *attributedText;
@property (nonatomic, assign) NSLineBreakMode nvLineBreakMode;
@property (nonatomic, assign) NSUInteger nvMaxLines;
@property (nonatomic, assign) BOOL nvNoWrap;
@property (nonatomic, readonly, nullable) UITextView *nvMaterializedTextView;
- (UITextView *)nvEnsureTextView;
/// Releases the materialized `UITextView` / TextKit stack when no active selection or first-responder
/// session is in progress, restoring passive `NvAppleFastTextLayer` painting with zero retained TextKit state.
- (void)nvTeardownTextViewIfPassive;
@end
#endif

#ifdef __cplusplus
extern "C" {
#endif

/// Returns `true` when `rgba` (canonical NV little-endian `[r, g, b, a]`: `R = rgba & 0xFF`,
/// `G = (rgba >> 8) & 0xFF`, `B = (rgba >> 16) & 0xFF`, `A = (rgba >> 24) & 0xFF`) is pure
/// grayscale (`R == G == B`) and `has_color_glyphs == false`, allowing a 2-channel 16-bit
/// gray+alpha (`kCGColorSpaceGenericGrayGamma2_2` + `kCGImageAlphaPremultipliedLast`) backing store.
bool nv_apple_text_is_monochrome_eligible(uint32_t rgba, bool has_color_glyphs);

/// Rasterizes a single-line CoreText entry into a 2-channel 16-bit gray+alpha `CGImageRef`
/// (8 bits/component, 16 bits/pixel, `kCGColorSpaceGenericGrayGamma2_2`). Caller owns the returned
/// `CGImageRef` via `CGImageRelease` (bridged as managed `CGImage?` in Swift).
CGImageRef _Nullable nv_apple_rasterize_monochrome_text(NvAppleSingleLineEntry *entry,
                                                        CGSize size,
                                                        CGFloat scale,
                                                        uint32_t rgba,
                                                        CGFloat draw_x,
                                                        CGFloat draw_baseline_y) CF_RETURNS_RETAINED;

/// Pure decision helper governing whether `NvIosSelectableTextView` may tear down its lazily
/// materialized `UITextView` after a cancellable debounce window. Returns `false` while first
/// responder, holding a non-empty selection, any touch is down (`active_touches > 0`), any
/// gesture recognizer is `Began`/`Changed`, or the scheduled generation token has been superseded.
bool nv_apple_selectable_text_should_teardown(bool is_first_responder,
                                              size_t selected_length,
                                              size_t active_touches,
                                              bool has_began_or_changed_gesture,
                                              uint64_t scheduled_generation,
                                              uint64_t current_generation);

/// Attempts to paint `text` into `ctx` inside `box` using the single-line `CTLine` fast path.
/// Returns `true` if painted (caller skips `NvAppleTextLayout`), or `false` to fall back.
bool nv_apple_draw_single_line_fast_path(CGContextRef ctx,
                                         NSAttributedString *text,
                                         CGRect box,
                                         uint32_t max_lines,
                                         bool no_wrap,
                                         bool overline,
                                         uint32_t overline_rgba);

#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
