#import "NveAppleSupport.h"

#import <CoreText/CoreText.h>

#include <nve/host/ascii.hpp>
#include <nve/host/font_family.hpp>
#include <nve/host/runtime_session.hpp>
#include <nve/host/scene_nodes.hpp>

#include <algorithm>
#include <bit>
#include <chrono>
#include <cmath>
#include <mutex>
#include <unordered_map>
#include <vector>

namespace nve::apple {

namespace {

struct FontCacheKey {
  std::string family;
  uint32_t size_bits = 0u;
  uint16_t weight = 400u;
  bool italic = false;

  bool operator==(const FontCacheKey &o) const noexcept = default;
};

struct FontCacheKeyHash {
  size_t operator()(const FontCacheKey &k) const noexcept {
    size_t h = std::hash<std::string>{}(k.family);
    h ^= static_cast<size_t>(k.size_bits) + 0x9e3779b9u + (h << 6u) + (h >> 2u);
    h ^= ((static_cast<size_t>(k.weight) << 1u) | static_cast<size_t>(k.italic)) + 0x9e3779b9u + (h << 6u) +
         (h >> 2u);
    return h;
  }
};

constexpr size_t kMaxFontCacheEntries = 256u;

CGFloat weight_trait_for(uint16_t weight) noexcept {
  if (weight < 150u) return -0.8;
  if (weight < 250u) return -0.6;
  if (weight < 350u) return -0.4;
  if (weight < 450u) return 0.0;
  if (weight < 550u) return 0.23;
  if (weight < 650u) return 0.3;
  if (weight < 750u) return 0.4;
  if (weight < 850u) return 0.56;
  return 0.62;
}

NvePlatformFont *apply_italic(NvePlatformFont *font, CGFloat pt, bool italic) {
  if (!italic || font == nil) return font;
#if TARGET_OS_OSX
  (void)pt;
  return [[NSFontManager sharedFontManager] convertFont:font toHaveTrait:NSItalicFontMask] ?: font;
#else
  const UIFontDescriptorSymbolicTraits existing = font.fontDescriptor.symbolicTraits;
  UIFontDescriptor *d =
      [font.fontDescriptor fontDescriptorWithSymbolicTraits:(existing | UIFontDescriptorTraitItalic)];
  return d != nil ? [UIFont fontWithDescriptor:d size:pt] : font;
#endif
}

NvePlatformFont *system_font_with_weight(CGFloat pt, CGFloat w, bool italic) {
#if TARGET_OS_OSX
  return apply_italic([NSFont systemFontOfSize:pt weight:w], pt, italic);
#else
  return apply_italic([UIFont systemFontOfSize:pt weight:w], pt, italic);
#endif
}

NvePlatformFont *named_family_font(std::string_view name, CGFloat pt, uint16_t weight, CGFloat w, bool italic) {
  NSString *nsName = nsstring_from_sv(name);
  if (nsName.length == 0u) return nil;
  NSMutableDictionary *traits =
      [NSMutableDictionary dictionaryWithObject:@(w) forKey:(__bridge NSString *)kCTFontWeightTrait];
  CTFontSymbolicTraits symbolic = 0;
  if (weight >= 600u) symbolic |= kCTFontTraitBold;
  if (italic) symbolic |= kCTFontTraitItalic;
  if (symbolic != 0) traits[(__bridge NSString *)kCTFontSymbolicTrait] = @(symbolic);

  NSDictionary *attrs = @{
    (__bridge NSString *)kCTFontFamilyNameAttribute : nsName,
    (__bridge NSString *)kCTFontTraitsAttribute : traits,
  };
  CTFontDescriptorRef baseDesc = CTFontDescriptorCreateWithAttributes((__bridge CFDictionaryRef)attrs);
  if (baseDesc == nullptr) return nil;
  NSSet *mandatory = [NSSet setWithObject:(__bridge NSString *)kCTFontFamilyNameAttribute];
  CTFontDescriptorRef matched = CTFontDescriptorCreateMatchingFontDescriptor(baseDesc, (__bridge CFSetRef)mandatory);
  CFRelease(baseDesc);
  if (matched == nullptr) return nil;

  CTFontRef ctFont = CTFontCreateWithFontDescriptor(matched, pt, nullptr);
  CFRelease(matched);
  if (ctFont == nullptr) return nil;
  if (weight >= 600u && (CTFontGetSymbolicTraits(ctFont) & kCTFontTraitBold) == 0) {
    CTFontRef bold = CTFontCreateCopyWithSymbolicTraits(ctFont, pt, nullptr, kCTFontTraitBold, kCTFontTraitBold);
    if (bold != nullptr) {
      CFRelease(ctFont);
      ctFont = bold;
    }
  }
  NvePlatformFont *out = (__bridge_transfer NvePlatformFont *)ctFont;
  return apply_italic(out, pt, italic);
}

NvePlatformFont *generic_family_font(
    host::GenericFamily generic, CGFloat pt, uint16_t weight, CGFloat w, bool italic) {
  switch (generic) {
    case host::GenericFamily::SystemUi:
    case host::GenericFamily::SansSerif:
      return system_font_with_weight(pt, w, italic);
    case host::GenericFamily::Monospace: {
#if TARGET_OS_OSX
      NSFont *mono = [NSFont monospacedSystemFontOfSize:pt weight:w];
#else
      UIFont *mono = [UIFont monospacedSystemFontOfSize:pt weight:w];
#endif
      return apply_italic(mono, pt, italic);
    }
    case host::GenericFamily::Serif: {
#if TARGET_OS_OSX
      NSFontDescriptor *desc =
          [[NSFont systemFontOfSize:pt weight:w].fontDescriptor fontDescriptorWithDesign:NSFontDescriptorSystemDesignSerif];
      NSFont *serif = desc != nil ? [NSFont fontWithDescriptor:desc size:pt] : nil;
#else
      UIFontDescriptor *desc =
          [[UIFont systemFontOfSize:pt weight:w].fontDescriptor fontDescriptorWithDesign:UIFontDescriptorSystemDesignSerif];
      UIFont *serif = desc != nil ? [UIFont fontWithDescriptor:desc size:pt] : nil;
#endif
      if (serif != nil) return apply_italic(serif, pt, italic);
      return named_family_font("Georgia", pt, weight, w, italic)
                 ?: named_family_font("Times New Roman", pt, weight, w, italic);
    }
    case host::GenericFamily::Cursive:
      return named_family_font("Snell Roundhand", pt, weight, w, italic)
                 ?: named_family_font("Bradley Hand", pt, weight, w, italic)
                        ?: named_family_font("Apple Chancery", pt, weight, w, italic);
    case host::GenericFamily::Fantasy:
      return named_family_font("Papyrus", pt, weight, w, italic);
    case host::GenericFamily::None:
      return nil;
  }
  return nil;
}

NSTextAlignment text_alignment_for(uint32_t align, uint8_t base_direction = NVE_BASE_DIR_AUTO) noexcept {
  switch (align) {
    case NVE_TEXT_ALIGN_CENTER: return NSTextAlignmentCenter;
    case NVE_TEXT_ALIGN_RIGHT: return NSTextAlignmentRight;
    case NVE_TEXT_ALIGN_LEFT: return NSTextAlignmentLeft;
    case NVE_TEXT_ALIGN_END:
      return base_direction == NVE_BASE_DIR_RTL ? NSTextAlignmentLeft : NSTextAlignmentRight;
    case NVE_TEXT_ALIGN_JUSTIFY: return NSTextAlignmentJustified;
    default: return NSTextAlignmentNatural;
  }
}

/// TextKit's natural descent of `font` below the baseline, rounded as TextKit rounds it (the
/// height of an unstyled line minus its baseline), cached per font.
CGFloat textkit_descent(NvePlatformFont *font) {
  static NSCache<NvePlatformFont *, NSNumber *> *const cache = [[NSCache alloc] init];
  if (NSNumber *hit = [cache objectForKey:font]) return hit.doubleValue;
  NSTextStorage *storage = [[NSTextStorage alloc] initWithString:@"H" attributes:@{NSFontAttributeName : font}];
  NSLayoutManager *lm = [[NSLayoutManager alloc] init];
  NSTextContainer *tc = [[NSTextContainer alloc] initWithSize:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
  tc.lineFragmentPadding = 0.0;
  [lm addTextContainer:tc];
  [storage addLayoutManager:lm];
  const CGRect line = [lm lineFragmentRectForGlyphAtIndex:0u effectiveRange:nullptr];
  const CGFloat descent = line.size.height - [lm locationForGlyphAtIndex:0u].y;
  [cache setObject:@(descent) forKey:font];
  return descent;
}

/// CSS half-leading (CSS 2.1 §10.8.1) of `text`'s fixed line heights (`minimumLineHeight ==
/// maximumLineHeight`): how far TextKit's glyphs sit below CSS's. TextKit anchors a fixed-height
/// line's glyphs at its bottom (baseline = height - natural descent: all extra leading above, so a
/// button's label sits low), CSS gives each inline box half its leading above and half below. Every
/// line of the paragraph is off by the same amount, so drawing shifts the whole layout by it; the
/// line boxes (and so the measured size) already agree. Negative when the line height is below the
/// font's content height (CSS overflows such glyphs evenly, TextKit only above).
CGFloat half_leading_lift(NSAttributedString *text) {
  __block CGFloat line_height = 0.0, descent = 0.0, css_baseline = 0.0;
  [text enumerateAttributesInRange:NSMakeRange(0u, text.length)
                           options:0
                        usingBlock:^(NSDictionary<NSAttributedStringKey, id> *attrs, NSRange, BOOL *) {
                          NvePlatformFont *font = attrs[NSFontAttributeName];
                          if (font == nil) return;
                          NSParagraphStyle *para = attrs[NSParagraphStyleAttributeName];
                          const CGFloat fixed = para != nil && para.maximumLineHeight > 0.0 &&
                                                        para.minimumLineHeight == para.maximumLineHeight
                                                    ? para.maximumLineHeight
                                                    : 0.0;
                          const CGFloat content = font.ascender - font.descender;
                          line_height = std::max(line_height, fixed);
                          descent = std::max(descent, textkit_descent(font));
                          css_baseline = std::max(css_baseline, ((fixed > 0.0 ? fixed : content) - content) * 0.5 + font.ascender);
                        }];
  return line_height > 0.0 ? (line_height - descent) - css_baseline : 0.0;
}

constexpr NSStringDrawingOptions kTextDrawingOptions =
    NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading;

/// `max_lines` layout: a zero-padding TextKit stack whose container honors the line cap and the
/// first paragraph's break mode (`NSStringDrawing` has no line cap). Returns the storage: it owns
/// the layout manager, which only references it weakly.
NSTextStorage *capped_layout(NSAttributedString *text, CGFloat limit, uint32_t max_lines) {
  NSTextStorage *storage = [[NSTextStorage alloc] initWithAttributedString:text];
  NSLayoutManager *lm = [[NSLayoutManager alloc] init];
  NSTextContainer *tc = [[NSTextContainer alloc] initWithSize:CGSizeMake(limit, CGFLOAT_MAX)];
  tc.lineFragmentPadding = 0.0;
  tc.maximumNumberOfLines = static_cast<NSUInteger>(max_lines);
  if (text.length > 0u) {
    NSParagraphStyle *para = [text attribute:NSParagraphStyleAttributeName atIndex:0u effectiveRange:nil];
    if (para != nil) tc.lineBreakMode = para.lineBreakMode;
  }
  [lm addTextContainer:tc];
  [storage addLayoutManager:lm];
  [lm ensureLayoutForTextContainer:tc];
  return storage;
}

}  // namespace

CGSize attributed_text_size(NSAttributedString *text, CGFloat limit, uint32_t max_lines) {
  if (max_lines > 0u) {
    NSTextStorage *storage = capped_layout(text, limit, max_lines);
    NSLayoutManager *lm = storage.layoutManagers.firstObject;
    return [lm usedRectForTextContainer:lm.textContainers.firstObject].size;
  }
#if TARGET_OS_OSX
  return [text boundingRectWithSize:NSMakeSize(limit, CGFLOAT_MAX) options:kTextDrawingOptions].size;
#else
  return [text boundingRectWithSize:CGSizeMake(limit, CGFLOAT_MAX) options:kTextDrawingOptions context:nil].size;
#endif
}

void draw_attributed_text(NSAttributedString *text, CGRect rect, uint32_t max_lines) {
  if (text.length == 0u || rect.size.width <= 0.0) return;
  // Laid out like `attributed_text_size` (unbounded height): a line past `rect` still draws, so the
  // view's bounds clip it visibly instead of NSStringDrawing silently dropping it. Glyphs sit at
  // CSS's half-leading position (top-left origin: lifting = smaller y).
  rect.origin.y -= half_leading_lift(text);
  rect.size.height = CGFLOAT_MAX;
  if (max_lines > 0u) {
    NSTextStorage *storage = capped_layout(text, rect.size.width, max_lines);
    NSLayoutManager *lm = storage.layoutManagers.firstObject;
    const NSRange glyphs = [lm glyphRangeForTextContainer:lm.textContainers.firstObject];
    [lm drawBackgroundForGlyphRange:glyphs atPoint:rect.origin];
    [lm drawGlyphsForGlyphRange:glyphs atPoint:rect.origin];
    return;
  }
#if TARGET_OS_OSX
  [text drawWithRect:rect options:kTextDrawingOptions];
#else
  [text drawWithRect:rect options:kTextDrawingOptions context:nil];
#endif
}

uint64_t current_timestamp_us() noexcept {
  return static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::microseconds>(
                                   std::chrono::steady_clock::now().time_since_epoch())
                                   .count());
}

NvePlatformColor *color_from_rgba(uint32_t rgba) {
  const CGFloat r = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0;
  const CGFloat a = static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0;
#if TARGET_OS_OSX
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
#else
  return [UIColor colorWithRed:r green:g blue:b alpha:a];
#endif
}

NvePlatformFont *platform_font(float size, uint16_t weight, bool italic, std::string_view font_family) {
  const float clean_size = (size > 0.0f && std::isfinite(size)) ? size : 16.0f;
  const FontCacheKey key{std::string(font_family), std::bit_cast<uint32_t>(clean_size), weight, italic};
  static std::mutex cache_mu;
  static std::unordered_map<FontCacheKey, NvePlatformFont *, FontCacheKeyHash> font_cache;
  {
    std::lock_guard<std::mutex> lock(cache_mu);
    if (const auto hit = font_cache.find(key); hit != font_cache.end()) return hit->second;
  }

  const CGFloat pt = static_cast<CGFloat>(clean_size);
  const CGFloat w = weight_trait_for(weight);
  NvePlatformFont *resolved = nil;
  if (!font_family.empty()) {
    host::for_each_font_family(font_family, [&](std::string_view entry, bool quoted) {
      if (!quoted) {
        const host::GenericFamily generic = host::generic_font_family(entry);
        if (generic != host::GenericFamily::None) {
          resolved = generic_family_font(generic, pt, weight, w, italic);
          return resolved == nil;
        }
      }
      resolved = named_family_font(entry, pt, weight, w, italic);
      return resolved == nil;
    });
  }
  NvePlatformFont *result = resolved != nil ? resolved : system_font_with_weight(pt, w, italic);
  if (result != nil) {
    std::lock_guard<std::mutex> lock(cache_mu);
    if (font_cache.size() >= kMaxFontCacheEntries) font_cache.clear();
    font_cache.emplace(key, result);
  }
  return result;
}

TextSpec text_spec_from_style(const NodeStyle &style) noexcept {
  return TextSpec{
      .font_family = style.font_family,
      .font_size = style.font_size,
      .font_weight = style.font_weight,
      .italic = style.italic,
      .letter_spacing = style.letter_spacing,
      .line_height_unit = style.line_height_unit,
      .line_height = style.line_height,
      .max_lines = style.max_lines,
      .text_align = style.text_align,
      .text_decoration = style.text_decoration,
      .white_space = style.white_space,
      .word_break = style.word_break,
      .overflow_wrap = style.overflow_wrap,
      .text_rgba = style.text_rgba,
  };
}

NSLineBreakMode line_break_mode_for(const TextSpec &spec, bool for_min_content) noexcept {
  const host::TextWrap wrap = host::text_wrap(spec.white_space, spec.word_break, spec.overflow_wrap);
  const host::TextWrap probe = for_min_content ? host::min_content_wrap(wrap) : wrap;
  if (probe == host::TextWrap::None) return NSLineBreakByClipping;
  if (probe == host::TextWrap::BreakAll || (for_min_content && probe == host::TextWrap::Anywhere)) {
    return NSLineBreakByCharWrapping;
  }
  return NSLineBreakByWordWrapping;
}

NSDictionary<NSAttributedStringKey, id> *text_attributes(const TextSpec &spec, bool include_color, bool for_min_content) {
  NSMutableParagraphStyle *para = [[NSMutableParagraphStyle alloc] init];
  para.lineBreakMode = line_break_mode_for(spec, for_min_content);
  para.alignment = text_alignment_for(spec.text_align);
  const double lh = host::line_height_points(spec.line_height_unit, spec.line_height, spec.font_size);
  if (lh > 0.0) {
    para.minimumLineHeight = static_cast<CGFloat>(lh);
    para.maximumLineHeight = static_cast<CGFloat>(lh);
  }
  NSMutableDictionary<NSAttributedStringKey, id> *attrs = [NSMutableDictionary dictionaryWithCapacity:6u];
  attrs[NSFontAttributeName] = platform_font(spec.font_size, spec.font_weight, spec.italic, spec.font_family);
  attrs[NSParagraphStyleAttributeName] = para;
  if (std::isfinite(spec.letter_spacing) && spec.letter_spacing != 0.0f) {
    attrs[NSKernAttributeName] = @(spec.letter_spacing);
  }
  if ((spec.text_decoration & NVE_TEXT_DECORATION_UNDERLINE) != 0u) {
    attrs[NSUnderlineStyleAttributeName] = @(NSUnderlineStyleSingle);
  }
  if ((spec.text_decoration & NVE_TEXT_DECORATION_LINE_THROUGH) != 0u) {
    attrs[NSStrikethroughStyleAttributeName] = @(NSUnderlineStyleSingle);
  }
  if (include_color) {
    attrs[NSForegroundColorAttributeName] = color_from_rgba(spec.text_rgba);
  }
  return attrs;
}

NSAttributedString *attributed_text(std::string_view text, const TextSpec &spec) {
  NSString *str = nsstring_from_sv(text);
  return [[NSAttributedString alloc] initWithString:str attributes:text_attributes(spec, true, false)];
}

struct RunUtf16Range {
  NSUInteger start;
  NSUInteger end;
  uint32_t node_id;
  bool hidden;
};

static NSMutableAttributedString *build_paragraph_attributed_string(
    const NveTextParagraphView &para, host::TextWrap probe, float max_width, BOOL include_paint_attrs,
    std::vector<RunUtf16Range> *out_ranges) {
  NSMutableParagraphStyle *base_pstyle = [[NSMutableParagraphStyle alloc] init];
  if (probe == host::TextWrap::None) {
    base_pstyle.lineBreakMode = NSLineBreakByClipping;
  } else if (probe == host::TextWrap::BreakAll || (max_width == 0.0f && probe == host::TextWrap::Anywhere)) {
    base_pstyle.lineBreakMode = NSLineBreakByCharWrapping;
  } else {
    base_pstyle.lineBreakMode = NSLineBreakByWordWrapping;
  }
  base_pstyle.alignment = text_alignment_for(para.text_align, para.base_direction);
  switch (para.base_direction) {
    case NVE_BASE_DIR_LTR:
      base_pstyle.baseWritingDirection = NSWritingDirectionLeftToRight;
      break;
    case NVE_BASE_DIR_RTL:
      base_pstyle.baseWritingDirection = NSWritingDirectionRightToLeft;
      break;
    default:
      base_pstyle.baseWritingDirection = NSWritingDirectionNatural;
      break;
  }

  NSMutableAttributedString *attrStr = [[NSMutableAttributedString alloc] init];
  if (para.run_count > 0u && para.runs != nullptr) {
    if (out_ranges != nullptr) out_ranges->reserve(para.run_count);
    for (uint32_t i = 0u; i < para.run_count; ++i) {
      const NveTextRun &run = para.runs[i];
      const size_t start = static_cast<size_t>(run.text_off);
      const size_t end = start + static_cast<size_t>(run.text_len);
      if (end > para.text.len || run.text_len == 0u) continue;
      NSString *piece = [[NSString alloc] initWithBytes:para.text.ptr + start
                                                 length:run.text_len
                                               encoding:NSUTF8StringEncoding];
      if (piece == nil || piece.length == 0u) continue;
      std::string_view family;
      if (para.font_families_slab.ptr != nullptr && run.font_family_len > 0u) {
        const size_t fstart = static_cast<size_t>(run.font_family_off);
        const size_t fend = fstart + static_cast<size_t>(run.font_family_len);
        if (fend <= para.font_families_slab.len) {
          family = std::string_view(reinterpret_cast<const char *>(para.font_families_slab.ptr + fstart),
                                    run.font_family_len);
        }
      }
      const float fs = run.font_size > 0.0f && std::isfinite(run.font_size) ? run.font_size : 16.0f;
      NSMutableParagraphStyle *pstyle = base_pstyle;
      const double lh = host::line_height_points(run.line_height_unit, run.line_height, fs);
      if (lh > 0.0) {
        pstyle = [base_pstyle mutableCopy];
        pstyle.minimumLineHeight = static_cast<CGFloat>(lh);
        pstyle.maximumLineHeight = static_cast<CGFloat>(lh);
      }
      NSMutableDictionary<NSAttributedStringKey, id> *attrs = [NSMutableDictionary dictionaryWithObjectsAndKeys:
          platform_font(fs, run.font_weight, run.font_style != NVE_FONT_STYLE_NORMAL, family), NSFontAttributeName,
          pstyle, NSParagraphStyleAttributeName, nil];
      if (run.letter_spacing != 0.0f && std::isfinite(run.letter_spacing)) {
        attrs[NSKernAttributeName] = @(run.letter_spacing);
      }
      const bool hidden = (run.run_flags & NVE_TEXT_RUN_FLAG_HIDDEN) != 0u;
      if (include_paint_attrs) {
        attrs[NSForegroundColorAttributeName] = color_from_rgba(hidden ? 0u : run.color);
        if (!hidden && (run.background >> 24u) != 0u) {
          attrs[NSBackgroundColorAttributeName] = color_from_rgba(run.background);
        }
        if ((run.text_decoration & NVE_TEXT_DECORATION_UNDERLINE) != 0u) {
          attrs[NSUnderlineStyleAttributeName] = @(NSUnderlineStyleSingle);
        }
        if ((run.text_decoration & NVE_TEXT_DECORATION_LINE_THROUGH) != 0u) {
          attrs[NSStrikethroughStyleAttributeName] = @(NSUnderlineStyleSingle);
        }
      }
      const NSUInteger u16_start = attrStr.length;
      [attrStr appendAttributedString:[[NSAttributedString alloc] initWithString:piece attributes:attrs]];
      if (out_ranges != nullptr) {
        out_ranges->push_back(RunUtf16Range{u16_start, attrStr.length, run.node_id, hidden});
      }
    }
  } else {
    NSString *str = [[NSString alloc] initWithBytes:para.text.ptr length:para.text.len encoding:NSUTF8StringEncoding];
    if (str == nil) return attrStr;
    NSDictionary *attrs = @{
      NSFontAttributeName : platform_font(16.0f, 400u, false),
      NSParagraphStyleAttributeName : base_pstyle,
    };
    [attrStr appendAttributedString:[[NSAttributedString alloc] initWithString:str attributes:attrs]];
  }
  return attrStr;
}

NSAttributedString *attributed_string_for_paragraph(const NveTextParagraphView &para) {
  if (para.text.ptr == nullptr || para.text.len == 0u) return nil;
  const host::TextWrap wrap = host::text_wrap(para.white_space, para.word_break, para.overflow_wrap);
  NSMutableAttributedString *out = build_paragraph_attributed_string(para, wrap, INFINITY, YES, nullptr);
  return out.length > 0u ? out : nil;
}

void native_paragraph_measure(void *ctx, const NveTextParagraphView *para, float max_width,
                              float *out_width, float *out_height) {
  (void)ctx;
  *out_width = 0.0f;
  *out_height = 0.0f;
  if (para == nullptr || para->text.ptr == nullptr || para->text.len == 0u) return;
  @autoreleasepool {
    const host::TextWrap wrap = host::text_wrap(para->white_space, para->word_break, para->overflow_wrap);
    const bool is_min_content = max_width == 0.0f;
    const host::TextWrap probe = is_min_content ? host::min_content_wrap(wrap) : wrap;
    NSMutableAttributedString *attrStr = build_paragraph_attributed_string(*para, probe, max_width, NO, nullptr);
    NSString *str = attrStr.string;
    if (str.length == 0u) return;
    CGFloat limit = CGFLOAT_MAX;
    if (probe != host::TextWrap::None) {
      if (is_min_content) {
        // Min-content probe (CSS Text 3 §5.5): `Word`/`BreakWord` use the widest word;
        // `Anywhere`/`BreakAll` use the widest non-whitespace composed character sequence.
        __block CGFloat widest = 0.0;
        const BOOL singleRun = para->run_count <= 1u;
        NSMutableSet<NSString *> *seen = singleRun ? [NSMutableSet set] : nil;
        if (probe == host::TextWrap::Anywhere || probe == host::TextWrap::BreakAll) {
          static NSCharacterSet *const kNonWhitespace = NSCharacterSet.whitespaceAndNewlineCharacterSet.invertedSet;
          [str enumerateSubstringsInRange:NSMakeRange(0u, str.length)
                                  options:NSStringEnumerationByComposedCharacterSequences
                               usingBlock:^(NSString *cluster, NSRange range, NSRange, BOOL *) {
                                 if (cluster.length == 0u ||
                                     [cluster rangeOfCharacterFromSet:kNonWhitespace].location == NSNotFound ||
                                     (seen != nil && [seen containsObject:cluster])) {
                                   return;
                                 }
                                 if (seen != nil) [seen addObject:cluster];
                                 widest = std::max(
                                     widest,
                                     std::ceil(attributed_text_size([attrStr attributedSubstringFromRange:range],
                                                                    CGFLOAT_MAX, 0u)
                                                   .width));
                               }];
        } else {
          static NSCharacterSet *const kWhitespace = NSCharacterSet.whitespaceAndNewlineCharacterSet;
          NSUInteger pos = 0u;
          const NSUInteger total = str.length;
          while (pos < total) {
            const NSRange ws = [str rangeOfCharacterFromSet:kWhitespace options:0 range:NSMakeRange(pos, total - pos)];
            const NSUInteger end = ws.location == NSNotFound ? total : ws.location;
            if (end > pos) {
              const NSRange range = NSMakeRange(pos, end - pos);
              NSString *word = [str substringWithRange:range];
              if (seen == nil || ![seen containsObject:word]) {
                if (seen != nil) [seen addObject:word];
                widest = std::max(
                    widest,
                    std::ceil(attributed_text_size([attrStr attributedSubstringFromRange:range], CGFLOAT_MAX, 0u).width));
              }
            }
            pos = ws.location == NSNotFound ? total : NSMaxRange(ws);
          }
        }
        limit = widest > 0.0 ? widest : CGFLOAT_MAX;
      } else if (max_width > 0.0f && std::isfinite(max_width)) {
        limit = static_cast<CGFloat>(max_width);
      }
    }
    const CGSize bounds = attributed_text_size(attrStr, limit, para->max_lines);
    *out_width = static_cast<float>(std::ceil(bounds.width));
    *out_height = static_cast<float>(std::ceil(bounds.height));
  }
}

uint32_t native_paragraph_hit_test(void *ctx, const NveTextParagraphView *para, float box_width, float x, float y) {
  (void)ctx;
  if (para == nullptr || para->text.ptr == nullptr || para->text.len == 0u || para->runs == nullptr ||
      para->run_count == 0u || !std::isfinite(x) || !std::isfinite(y) || x < 0.0f || y < 0.0f) {
    return 0u;
  }
  @autoreleasepool {
    const host::TextWrap wrap = host::text_wrap(para->white_space, para->word_break, para->overflow_wrap);
    std::vector<RunUtf16Range> ranges;
    NSMutableAttributedString *attrStr = build_paragraph_attributed_string(*para, wrap, box_width, NO, &ranges);
    if (attrStr.length == 0u || ranges.empty()) return 0u;

    CTFramesetterRef framesetter = CTFramesetterCreateWithAttributedString((__bridge CFAttributedStringRef)attrStr);
    if (framesetter == nullptr) return 0u;
    const CGFloat constraintW =
        (wrap != host::TextWrap::None && std::isfinite(box_width) && box_width > 0.0f) ? static_cast<CGFloat>(box_width)
                                                                                       : CGFLOAT_MAX;
    const CGSize suggested = CTFramesetterSuggestFrameSizeWithConstraints(
        framesetter, CFRangeMake(0, 0), nullptr, CGSizeMake(constraintW, CGFLOAT_MAX), nullptr);
    const CGFloat frameW = std::max<CGFloat>(constraintW < 1e6 ? constraintW : suggested.width + 4.0, 1.0);
    const CGFloat frameH = std::max<CGFloat>(suggested.height + 4.0, 1.0);
    CGPathRef path = CGPathCreateWithRect(CGRectMake(0.0, 0.0, frameW, frameH), nullptr);
    CTFrameRef frame = CTFramesetterCreateFrame(framesetter, CFRangeMake(0, 0), path, nullptr);
    uint32_t hit = 0u;
    if (frame != nullptr) {
      CFArrayRef lines = CTFrameGetLines(frame);
      const CFIndex totalCount = CFArrayGetCount(lines);
      const CFIndex count = (para->max_lines > 0u)
          ? std::min<CFIndex>(totalCount, static_cast<CFIndex>(para->max_lines))
          : totalCount;
      if (count > 0) {
        std::vector<CGPoint> origins(static_cast<size_t>(count));
        CTFrameGetLineOrigins(frame, CFRangeMake(0, count), origins.data());
        const CGFloat ctY = frameH - static_cast<CGFloat>(y);
        for (CFIndex i = 0; i < count; ++i) {
          CTLineRef line = static_cast<CTLineRef>(CFArrayGetValueAtIndex(lines, i));
          CGFloat ascent = 0.0, descent = 0.0, leading = 0.0;
          const double lineWidth = CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
          const double trailingWs = CTLineGetTrailingWhitespaceWidth(line);
          const double inkWidth = std::max(0.0, lineWidth - trailingWs);
          const CGFloat originX = origins[static_cast<size_t>(i)].x;
          const CGFloat originY = origins[static_cast<size_t>(i)].y;
          if (ctY > originY + ascent || ctY < originY - descent) continue;
          const double relX = static_cast<double>(x) - static_cast<double>(originX);
          if (relX < 0.0 || relX >= inkWidth) break;  // outside ink bounds / trailing whitespace: miss
          // Walk visual CoreText glyph runs directly so LTR, RTL, and mixed BiDi clicks map to the
          // exact glyph under `relX` without `CTLineGetStringIndexForPosition` RTL off-by-one shifts.
          CFArrayRef glyphRuns = CTLineGetGlyphRuns(line);
          const CFIndex runCount = glyphRuns != nullptr ? CFArrayGetCount(glyphRuns) : 0;
          CFIndex idx = kCFNotFound;
          for (CFIndex r = 0; r < runCount && idx == kCFNotFound; ++r) {
            CTRunRef run = static_cast<CTRunRef>(CFArrayGetValueAtIndex(glyphRuns, r));
            const CFIndex glyphCount = CTRunGetGlyphCount(run);
            if (glyphCount <= 0) continue;
            std::vector<CGPoint> positions(static_cast<size_t>(glyphCount));
            std::vector<CGSize> advances(static_cast<size_t>(glyphCount));
            std::vector<CFIndex> indices(static_cast<size_t>(glyphCount));
            CTRunGetPositions(run, CFRangeMake(0, glyphCount), positions.data());
            CTRunGetAdvances(run, CFRangeMake(0, glyphCount), advances.data());
            CTRunGetStringIndices(run, CFRangeMake(0, glyphCount), indices.data());
            for (CFIndex g = 0; g < glyphCount; ++g) {
              const double gx0 = static_cast<double>(positions[static_cast<size_t>(g)].x);
              const double gx1 = gx0 + static_cast<double>(advances[static_cast<size_t>(g)].width);
              if (relX >= gx0 && relX < gx1) {
                idx = indices[static_cast<size_t>(g)];
                break;
              }
            }
          }
          if (idx == kCFNotFound || idx < 0) break;
          const NSUInteger u16 = static_cast<NSUInteger>(idx);
          for (const RunUtf16Range &r : ranges) {
            if (u16 >= r.start && u16 < r.end) {
              hit = r.hidden ? 0u : r.node_id;
              break;
            }
          }
          break;
        }
      }
      CFRelease(frame);
    }
    CGPathRelease(path);
    CFRelease(framesetter);
    return hit;
  }
}

void apply_corner_radius(CALayer *layer, float border_radius, CGSize box) {
  const CGFloat radius = std::min(static_cast<CGFloat>(border_radius), std::min(box.width, box.height) * 0.5);
  if (layer != nil && layer.cornerRadius != radius) layer.cornerRadius = std::max<CGFloat>(radius, 0.0);
}

void apply_common_layer_style(CALayer *layer, const NodeStyle &style, CGSize box) {
  if (layer == nil) return;
  layer.backgroundColor = (style.background_rgba >> 24u) != 0u ? color_from_rgba(style.background_rgba).CGColor : nil;
  apply_corner_radius(layer, style.border_radius, box);
  layer.borderWidth = static_cast<CGFloat>(style.border_width);
  layer.borderColor = (style.border_rgba >> 24u) != 0u ? color_from_rgba(style.border_rgba).CGColor : nil;
  layer.opacity = style.visible ? style.opacity : 0.0f;
  layer.zPosition = static_cast<CGFloat>(style.z_index);
  // CSS: only `overflow` clips children (a radius alone rounds the background and border, which
  // `cornerRadius` does without masking); hit-testing follows the same clip (`clips_overflow`).
  layer.masksToBounds = style.clips_children;
}

#if TARGET_OS_OSX
static NSAccessibilityRole appkit_role_for(A11yRole role, bool multiline) {
  switch (role) {
    case A11yRole::Button: return NSAccessibilityButtonRole;
    case A11yRole::Text:
    case A11yRole::Header: return NSAccessibilityStaticTextRole;
    case A11yRole::TextBox: return multiline ? NSAccessibilityTextAreaRole : NSAccessibilityTextFieldRole;
    case A11yRole::ScrollArea: return NSAccessibilityScrollAreaRole;
    case A11yRole::Image: return NSAccessibilityImageRole;
    case A11yRole::List: return NSAccessibilityListRole;
    case A11yRole::ListItem: return NSAccessibilityGroupRole;
    case A11yRole::CheckBox: return NSAccessibilityCheckBoxRole;
    case A11yRole::Link: return NSAccessibilityLinkRole;
    case A11yRole::None:
    case A11yRole::Group: return NSAccessibilityGroupRole;
  }
  return NSAccessibilityGroupRole;
}
#endif

void apply_node_accessibility(NvePlatformView *view, NodeKind kind, const NodeSemantics &sem) {
  if (view == nil) return;
  const BOOL isElement = !sem.hidden && sem.role != A11yRole::None &&
                         (sem.role != A11yRole::Group || sem.has_explicit_label || !sem.hint.empty() || sem.explicit_role);
  NSString *labelStr = nsstring_or_nil_from_sv(sem.label);
  NSString *hintStr = nsstring_or_nil_from_sv(sem.hint);
  NSString *valueStr = sem.has_explicit_value ? nsstring_or_nil_from_sv(sem.value) : nil;
#if TARGET_OS_OSX
  view.accessibilityElement = isElement;
  view.accessibilityRole = appkit_role_for(sem.role, sem.multiline);
  view.accessibilityLabel = labelStr;
  view.accessibilityHelp = hintStr;
  view.accessibilityEnabled = !sem.disabled;
  if (sem.has_explicit_value) {
    view.accessibilityValue = valueStr ?: @"";
  } else if (![view isKindOfClass:[NSTextField class]]) {
    view.accessibilityValue = nil;
  }
  if (kind == NodeKind::TextInput && [view isKindOfClass:[NSControl class]]) {
    ((NSControl *)view).enabled = !sem.disabled;
  }
#else
  (void)kind;
  view.isAccessibilityElement = isElement;
  view.accessibilityElementsHidden = sem.hidden;
  view.accessibilityLabel = labelStr;
  view.accessibilityHint = hintStr;
  if (sem.has_explicit_value) {
    view.accessibilityValue = valueStr ?: @"";
  } else if (![view isKindOfClass:[UITextField class]]) {
    view.accessibilityValue = nil;
  }
  UIAccessibilityTraits traits = UIAccessibilityTraitNone;
  switch (sem.role) {
    case A11yRole::Button:
    case A11yRole::CheckBox: traits |= UIAccessibilityTraitButton; break;
    case A11yRole::Header: traits |= UIAccessibilityTraitHeader; break;
    case A11yRole::Text: traits |= UIAccessibilityTraitStaticText; break;
    case A11yRole::Image: traits |= UIAccessibilityTraitImage; break;
    case A11yRole::Link: traits |= UIAccessibilityTraitLink; break;
    default: break;
  }
  if (sem.disabled) traits |= UIAccessibilityTraitNotEnabled;
  view.accessibilityTraits = traits;
  if ([view isKindOfClass:[UIControl class]]) ((UIControl *)view).enabled = !sem.disabled;
#endif
}

BOOL is_text_input_composing_ime(NvePlatformView *view) {
  if (view == nil) return NO;
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSText *editor = ((NSTextField *)view).currentEditor;
    if ([editor isKindOfClass:[NSTextView class]]) {
      NSTextView *tv = (NSTextView *)editor;
      return tv.hasMarkedText || tv.markedRange.length > 0;
    }
  }
  return NO;
#else
  if ([view isKindOfClass:[UITextField class]]) return ((UITextField *)view).markedTextRange != nil;
  if ([view isKindOfClass:[UITextView class]]) return ((UITextView *)view).markedTextRange != nil;
  return NO;
#endif
}

void write_text_input_preserving_selection(NvePlatformView *view, NSString *text) {
  if (view == nil) return;
  NSString *safe = text ?: @"";
#if TARGET_OS_OSX
  if ([view isKindOfClass:[NSTextField class]]) {
    NSTextField *field = (NSTextField *)view;
    NSTextView *editor = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
    const NSRange prev = editor != nil ? editor.selectedRange : NSMakeRange(0u, 0u);
    field.stringValue = safe;
    if (editor != nil) {
      const NSUInteger len = safe.length;
      const NSUInteger loc = std::min(prev.location, len);
      editor.selectedRange = NSMakeRange(loc, std::min(prev.length, len - loc));
    }
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    UITextRange *prev = field.selectedTextRange;
    field.text = safe;
    if (prev != nil) {
      const NSInteger len = static_cast<NSInteger>(safe.length);
      const NSInteger sOff = std::clamp([field offsetFromPosition:field.beginningOfDocument toPosition:prev.start], NSInteger{0}, len);
      const NSInteger eOff = std::clamp([field offsetFromPosition:field.beginningOfDocument toPosition:prev.end], sOff, len);
      UITextPosition *sPos = [field positionFromPosition:field.beginningOfDocument offset:sOff];
      UITextPosition *ePos = [field positionFromPosition:field.beginningOfDocument offset:eOff];
      if (sPos != nil && ePos != nil) field.selectedTextRange = [field textRangeFromPosition:sPos toPosition:ePos];
    }
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    const NSRange prev = tv.selectedRange;
    tv.text = safe;
    const NSUInteger len = safe.length;
    const NSUInteger loc = std::min(prev.location, len);
    tv.selectedRange = NSMakeRange(loc, std::min(prev.length, len - loc));
  }
#endif
}

void apply_text_input_props(NvePlatformView *view, std::string_view text, const NodeSemantics &sem, bool apply_text) {
  if (view == nil) return;
  NSString *nextText = nsstring_from_sv(text);
  NSString *placeholderStr = nsstring_or_nil_from_sv(sem.placeholder);
#if TARGET_OS_OSX
  if (![view isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = (NSTextField *)view;
  field.placeholderString = placeholderStr;
  field.enabled = !sem.disabled;
  field.editable = !sem.read_only && !sem.disabled;
  field.selectable = !sem.disabled;
  field.usesSingleLineMode = sem.multiline ? NO : YES;
  field.lineBreakMode = sem.multiline ? NSLineBreakByWordWrapping : NSLineBreakByClipping;
  if (field.cell != nil) {
    field.cell.wraps = sem.multiline ? YES : NO;
    field.cell.scrollable = sem.multiline ? NO : YES;
  }
  apply_text_input_hints(field, sem);
  if (apply_text && !is_text_input_composing_ime(field) && ![field.stringValue isEqualToString:nextText]) {
    write_text_input_preserving_selection(field, nextText);
  }
#else
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *field = (UITextField *)view;
    field.placeholder = placeholderStr;
    field.secureTextEntry = sem.secure_text_entry ? YES : NO;
    field.enabled = !sem.disabled;
    apply_text_input_hints(field, sem);
    if (apply_text && field.markedTextRange == nil && ![(field.text ?: @"") isEqualToString:nextText]) {
      write_text_input_preserving_selection(field, nextText);
    }
  } else if ([view isKindOfClass:[UITextView class]]) {
    UITextView *tv = (UITextView *)view;
    tv.editable = !sem.read_only && !sem.disabled;
    tv.selectable = !sem.disabled;
    apply_text_input_hints(tv, sem);
    if (apply_text && tv.markedTextRange == nil && ![(tv.text ?: @"") isEqualToString:nextText]) {
      write_text_input_preserving_selection(tv, nextText);
    }
  }
#endif
}

}  // namespace nve::apple
