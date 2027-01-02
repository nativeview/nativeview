#ifndef NV_APPLE_TEXT_CORE_H
#define NV_APPLE_TEXT_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <CoreText/CoreText.h>
#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 0
#if defined(__clang__)
#if defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nv/generated/nv_abi.generated.h>)
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE
#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 1
#endif
#endif
#endif
#if NV_DETAIL_USE_CLANG_CNVABI_MODULE
#pragma clang module import CNvAbi
#else
#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#endif
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE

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

typedef enum NvAppleTextWrap {
  NV_APPLE_TEXT_WRAP_NONE = 0,
  NV_APPLE_TEXT_WRAP_WORD = 1,
  NV_APPLE_TEXT_WRAP_BREAK_WORD = 2,
  NV_APPLE_TEXT_WRAP_ANYWHERE = 3,
  NV_APPLE_TEXT_WRAP_BREAK_ALL = 4,
} NvAppleTextWrap;

/// OpenType axis coordinates and feature values of one font (both may be empty).
typedef struct NvAppleFontSettings {
  const NvFontSetting * _Nullable axes;
  size_t axis_count;
  const NvFontSetting * _Nullable features;
  size_t feature_count;
} NvAppleFontSettings;

/// The lines of one run of text, without padding, so that two values compare by their bytes.
typedef struct NvAppleTextDecoration {
  /// `NV_TEXT_DECORATION_*` bits, one `NV_TEXT_DECORATION_STYLE_*`, and the
  /// `NV_TEXT_DECORATION_SET_*` bits of the fields below that have a value.
  uint8_t lines, style, set, reserved;
  uint32_t rgba;
  /// Points. `offset` runs from the baseline down to the upper edge of the underline.
  float thickness, offset;
} NvAppleTextDecoration;

typedef struct NvAppleTextSpec {
  const char * _Nullable font_family;
  size_t font_family_len;
  CGFloat font_size, letter_spacing;
  uint16_t font_weight;
  bool italic;
  uint8_t line_height_unit, base_direction, white_space, word_break, overflow_wrap;
  float line_height;
  uint32_t max_lines, text_align;
  NvAppleTextDecoration decoration;
  NvAppleFontSettings font_settings;
  /// Core-resolved superscript / subscript baseline shift in points (positive raises).
  CGFloat baseline_shift;
} NvAppleTextSpec;

typedef struct NvAppleRunUtf16Range {
  size_t start, end;
  uint32_t node_id;
  bool hidden;
} NvAppleRunUtf16Range;

typedef bool (*NvAppleFontFamilyVisitFn)(const char * _Nonnull name, size_t name_len, bool quoted, void * _Nullable ctx);

void nv_apple_text_for_each_font_family(const char * _Nullable list, size_t list_len, NvAppleFontFamilyVisitFn _Nonnull visit, void * _Nullable ctx);
CGFloat nv_apple_text_weight_trait(uint16_t weight);
NvAppleTextWrap nv_apple_text_wrap_resolve(uint8_t white_space, uint8_t word_break, uint8_t overflow_wrap);
NvAppleTextWrap nv_apple_text_wrap_min_content(NvAppleTextWrap wrap);
CGFloat nv_apple_text_line_height_points(uint8_t unit, float value, CGFloat font_size);
CGFloat nv_apple_text_align_fraction(uint32_t align, uint8_t base_direction);

/// A packed sRGB color (`0xAABBGGRR`).
CGColorRef _Nullable nv_apple_cgcolor_from_rgba(uint32_t rgba) CF_RETURNS_RETAINED;
NvAppleTextDecoration nv_apple_text_run_decoration(const NvTextRun * _Nonnull run);
/// The lines that the caller draws itself rather than delegating to TextKit: wavy underlines,
/// overlines, every line with its own thickness or offset, and all lines for CoreText callers
/// (`system_lines == false`, so CoreText stays pixel-aligned with TextKit and preserves z-order).
uint8_t nv_apple_text_decoration_custom_lines(NvAppleTextDecoration decoration, bool system_lines);
/// Underlines and overlines lie behind the glyphs, a strike-through over them.
#define NV_APPLE_TEXT_LINES_BEHIND (NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_OVERLINE)
/// How far `lines` reach from the baseline: up to `above` points over it, `below` points under it.
void nv_apple_text_decoration_reach(CTFontRef _Nullable font, NvAppleTextDecoration decoration, uint8_t lines,
                                    CGFloat * _Nonnull above, CGFloat * _Nonnull below);
/// Draws `lines` from `x0` to `x1`. `down` is 1 where y grows downwards, and -1 where it grows upwards.
void nv_apple_text_draw_decoration(CGContextRef _Nonnull ctx, CTFontRef _Nullable font, NvAppleTextDecoration decoration,
                                   uint8_t lines, CGColorRef _Nullable text_color, CGFloat x0, CGFloat x1,
                                   CGFloat baseline, CGFloat down);
/// Exact visual horizontal bounds `[out_min_x, out_max_x]` of a CoreText glyph run (in line coordinates),
/// computed from glyph positions and advances so BiDi runs never land on neighboring glyphs.
bool nv_apple_ctrun_visual_x(CTRunRef _Nonnull run, CGFloat * _Nonnull out_min_x, CGFloat * _Nonnull out_max_x);

CTFontRef _Nullable nv_apple_text_copy_font(CGFloat size, uint16_t weight, bool italic, const char * _Nullable family, size_t family_len) CF_RETURNS_RETAINED;
/// The font for `family` at `size` / `weight` with `settings` applied (axes through
/// `kCTFontVariationAttribute`, features through `kCTFontFeatureSettingsAttribute` with
/// OpenType tags), cached by every input.
CTFontRef _Nullable nv_apple_text_copy_font_with_settings(
    CGFloat size, uint16_t weight, bool italic, const char * _Nullable family, size_t family_len,
    NvAppleFontSettings settings) CF_RETURNS_RETAINED;
/// `run`'s axes and features in `para.font_settings` (empty when out of bounds).
NvAppleFontSettings nv_apple_text_run_font_settings(const NvTextParagraphView * _Nonnull para, const NvTextRun * _Nonnull run);
CGColorRef _Nullable nv_apple_cgcolor_from_wide(uint8_t space, float r, float g, float b, float a) CF_RETURNS_RETAINED;
void nv_apple_text_clear_font_cache(void);
CTParagraphStyleRef _Nonnull nv_apple_text_create_paragraph_style(const NvAppleTextSpec * _Nonnull spec, bool for_min_content) CF_RETURNS_RETAINED;
CFAttributedStringRef _Nullable nv_apple_text_create_attributed_string(
    const char * _Nullable text, size_t text_len, const NvAppleTextSpec * _Nonnull spec,
    CGColorRef _Nullable color, bool for_min_content, CTFontRef _Nullable * _Nullable out_font) CF_RETURNS_RETAINED;

CGSize nv_apple_text_ct_suggest_size(CFAttributedStringRef _Nonnull attributed, CGFloat limit, uint32_t max_lines);
CGSize nv_apple_text_ct_measure_text(const char * _Nullable text, size_t text_len, const NvAppleTextSpec * _Nonnull spec, CGFloat max_width);
void nv_apple_text_ct_measure_paragraph(const NvTextParagraphView * _Nullable para, float max_width, float * _Nonnull out_width, float * _Nonnull out_height);

#ifdef __OBJC__
CGFloat nv_apple_text_min_content_width(
    NSAttributedString * _Nonnull attributed, NvAppleTextWrap probe, BOOL singleRun,
    CGFloat (^ _Nonnull measureWidth)(NSAttributedString * _Nonnull sub));

#if TARGET_OS_OSX || ((TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH)
/// Reads the `nv.text.deco` attribute; `false` when it is absent.
bool nv_apple_text_decoration_from_value(id _Nullable value, NvAppleTextDecoration * _Nonnull out);
NSValue * _Nonnull nv_apple_text_decoration_value(NvAppleTextDecoration decoration);
id _Nonnull nv_apple_text_ui_color(uint32_t rgba);
/// Adds the `nv.text.deco` attribute, and the attributes of the system for the lines it can draw.
void nv_apple_text_add_decoration(NSMutableDictionary<NSAttributedStringKey, id> * _Nonnull attributes, NvAppleTextDecoration decoration);
NSLineBreakMode nv_apple_text_ns_line_break_mode(uint8_t white_space, uint8_t word_break, uint8_t overflow_wrap, bool for_min_content);
NSDictionary<NSAttributedStringKey, id> * _Nonnull nv_apple_text_ns_attributes(
    const NvAppleTextSpec * _Nonnull spec, uint32_t text_rgba, bool include_color, bool for_min_content);
NSMutableAttributedString * _Nonnull nv_apple_text_ns_paragraph(
    const NvTextParagraphView * _Nonnull para, bool for_min_content, bool include_paint_attrs,
    NvAppleRunUtf16Range * _Nullable out_ranges, size_t * _Nullable io_range_count);
#endif
#endif

#ifdef __cplusplus
}
#endif

#endif /* NV_APPLE_TEXT_CORE_H */
