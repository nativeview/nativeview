#ifndef NVE_APPLE_TEXT_CORE_H
#define NVE_APPLE_TEXT_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <CoreText/CoreText.h>
#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif (TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef enum NveAppleTextWrap {
  NVE_APPLE_TEXT_WRAP_NONE = 0,
  NVE_APPLE_TEXT_WRAP_WORD = 1,
  NVE_APPLE_TEXT_WRAP_BREAK_WORD = 2,
  NVE_APPLE_TEXT_WRAP_ANYWHERE = 3,
  NVE_APPLE_TEXT_WRAP_BREAK_ALL = 4,
} NveAppleTextWrap;

typedef struct NveAppleTextSpec {
  const char * _Nullable font_family;
  size_t font_family_len;
  CGFloat font_size, letter_spacing;
  uint16_t font_weight;
  bool italic;
  uint8_t line_height_unit, base_direction, white_space, word_break, overflow_wrap;
  float line_height;
  uint32_t max_lines, text_align, text_decoration;
} NveAppleTextSpec;

typedef struct NveAppleStrSlice { const uint8_t * _Nullable ptr; size_t len; } NveAppleStrSlice;

typedef struct NveAppleTextRun {
  uint32_t text_off, text_len, node_id, color, background;
  float font_size, letter_spacing, line_height;
  uint32_t font_family_off, font_family_len;
  uint16_t font_weight;
  uint8_t line_height_unit, font_style, text_decoration, vertical_align, run_flags, _reserved;
} NveAppleTextRun;

typedef struct NveAppleTextParagraph {
  uint32_t max_lines, run_count;
  uint8_t text_align, white_space, word_break, overflow_wrap, base_direction, flags;
  uint16_t _reserved;
  NveAppleStrSlice text, font_families_slab;
  const NveAppleTextRun * _Nullable runs;
} NveAppleTextParagraph;

typedef struct NveAppleRunUtf16Range {
  size_t start, end;
  uint32_t node_id;
  bool hidden;
} NveAppleRunUtf16Range;

typedef bool (*NveAppleFontFamilyVisitFn)(const char * _Nonnull name, size_t name_len, bool quoted, void * _Nullable ctx);

void nve_apple_text_for_each_font_family(const char * _Nullable list, size_t list_len, NveAppleFontFamilyVisitFn _Nonnull visit, void * _Nullable ctx);
CGFloat nve_apple_text_weight_trait(uint16_t weight);
NveAppleTextWrap nve_apple_text_wrap_resolve(uint8_t white_space, uint8_t word_break, uint8_t overflow_wrap);
NveAppleTextWrap nve_apple_text_wrap_min_content(NveAppleTextWrap wrap);
CGFloat nve_apple_text_line_height_points(uint8_t unit, float value, CGFloat font_size);
CGFloat nve_apple_text_align_fraction(uint32_t align, uint8_t base_direction);

CTFontRef _Nullable nve_apple_text_copy_font(CGFloat size, uint16_t weight, bool italic, const char * _Nullable family, size_t family_len) CF_RETURNS_RETAINED;
CTParagraphStyleRef _Nonnull nve_apple_text_create_paragraph_style(const NveAppleTextSpec * _Nonnull spec, bool for_min_content) CF_RETURNS_RETAINED;
CFAttributedStringRef _Nullable nve_apple_text_create_attributed_string(
    const char * _Nullable text, size_t text_len, const NveAppleTextSpec * _Nonnull spec,
    CGColorRef _Nullable color, bool for_min_content, CTFontRef _Nullable * _Nullable out_font) CF_RETURNS_RETAINED;

CGSize nve_apple_text_ct_suggest_size(CFAttributedStringRef _Nonnull attributed, CGFloat limit, uint32_t max_lines);
CGSize nve_apple_text_ct_measure_text(const char * _Nullable text, size_t text_len, const NveAppleTextSpec * _Nonnull spec, CGFloat max_width);
void nve_apple_text_ct_measure_paragraph(const NveAppleTextParagraph * _Nullable para, float max_width, float * _Nonnull out_width, float * _Nonnull out_height);

#ifdef __OBJC__
CGFloat nve_apple_text_min_content_width(
    NSAttributedString * _Nonnull attributed, NveAppleTextWrap probe, BOOL singleRun,
    CGFloat (^ _Nonnull measureWidth)(NSAttributedString * _Nonnull sub));

#if TARGET_OS_OSX || ((TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH)
NSLineBreakMode nve_apple_text_ns_line_break_mode(uint8_t white_space, uint8_t word_break, uint8_t overflow_wrap, bool for_min_content);
NSDictionary<NSAttributedStringKey, id> * _Nonnull nve_apple_text_ns_attributes(
    const NveAppleTextSpec * _Nonnull spec, uint32_t text_rgba, bool include_color, bool for_min_content);
NSMutableAttributedString * _Nonnull nve_apple_text_ns_paragraph(
    const NveAppleTextParagraph * _Nonnull para, bool for_min_content, bool include_paint_attrs,
    NveAppleRunUtf16Range * _Nullable out_ranges, size_t * _Nullable io_range_count);
#endif
#endif

#ifdef __cplusplus
}
#endif

#endif /* NVE_APPLE_TEXT_CORE_H */
