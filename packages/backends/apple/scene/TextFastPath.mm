#import <nv/apple/text_fast_path.h>
#import <nv/apple/support.h>
#import <nv/apple/text_layout.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <list>
#include <mutex>
#include <unordered_map>

#if TARGET_OS_OSX
typedef NSColor NvFastTextColor;
#else
typedef UIColor NvFastTextColor;
#endif

namespace {

constexpr size_t kMaxSingleLineEntries = 4096u;
constexpr NSUInteger kMaxSingleLineLen = 512u;
constexpr CGFloat kMaxMonochromeRasterDimPx = 4096.0;
constexpr uint32_t kDefaultOpaqueBlackRgba = 0xFF000000u;  // NV little-endian [r,g,b,a]: A=high byte

inline bool color_to_nv_rgba(NvFastTextColor *_Nullable color, uint32_t &out_rgba) {
  if (color == nil) {
    out_rgba = kDefaultOpaqueBlackRgba;
    return true;
  }
  CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
#if TARGET_OS_OSX
  if (color.type == NSColorTypePattern) return false;
  NSColor *ext = [color colorUsingColorSpace:NSColorSpace.extendedSRGBColorSpace];
  if (ext == nil) return false;
  [ext getRed:&r green:&g blue:&b alpha:&a];
#else
  if (![color getRed:&r green:&g blue:&b alpha:&a]) {
    CGFloat w = 0.0;
    if ([color getWhite:&w alpha:&a]) {
      r = g = b = w;
    } else {
      return false;
    }
  }
#endif
  const auto in_unit = [](CGFloat v) -> bool {
    return std::isfinite(static_cast<double>(v)) && v >= -1e-4 && v <= 1.0 + 1e-4;
  };
  if (!in_unit(r) || !in_unit(g) || !in_unit(b) || !in_unit(a)) return false;
  const auto byte = [](CGFloat v) -> uint32_t {
    return static_cast<uint32_t>(std::lround(std::clamp(static_cast<double>(v), 0.0, 1.0) * 255.0)) & 0xFFu;
  };
  out_rgba = byte(r) | (byte(g) << 8u) | (byte(b) << 16u) | (byte(a) << 24u);
  return true;
}

inline void nv_rgba_to_components(uint32_t rgba, CGFloat &r, CGFloat &g, CGFloat &b, CGFloat &a) {
  r = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  g = static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0;
  b = static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0;
  a = static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0;
}

inline bool is_strong_rtl_unichar(unichar ch) noexcept {
  return (ch >= 0x0590u && ch <= 0x08FFu) || ch == 0x200Fu ||
         (ch >= 0xFB1Du && ch <= 0xFDFFu) || (ch >= 0xFE70u && ch <= 0xFEFFu);
}

inline bool is_strong_ltr_unichar(unichar ch) noexcept {
  return (ch >= 'A' && ch <= 'Z') || (ch >= 'a' && ch <= 'z') || (ch >= 0x00C0u && ch <= 0x02AFu) ||
         (ch >= 0x0370u && ch <= 0x052Fu) || ch == 0x200Eu ||
         (ch >= 0x3040u && ch <= 0x9FFFu) || (ch >= 0xAC00u && ch <= 0xD7AFu);
}

struct StringScan { bool eligible = true; bool firstStrongRtl = false; };

/// Single-pass scan for hard breaks and BiDi runs matching `TextLayout.mm`'s `is_paragraph_rtl`.
/// Declines mixed-BiDi runs so `NvAppleTextLayout` handles full BiDi ordering without divergence.
StringScan scan_single_line_string(NSString *str) {
  StringScan res{};
  bool sawLtr = false, sawRtl = false, haveFirst = false;
  for (NSUInteger i = 0u, len = str.length; i < len; ++i) {
    const unichar c = [str characterAtIndex:i];
    if (c == '\n' || c == '\r' || c == 0x2028u || c == 0x2029u ||
        (c >= 0x202Au && c <= 0x202Eu) || (c >= 0x2066u && c <= 0x2069u)) {
      res.eligible = false;
      return res;
    }
    if (is_strong_rtl_unichar(c)) {
      if (!haveFirst) { haveFirst = true; res.firstStrongRtl = true; }
      sawRtl = true;
    } else if (is_strong_ltr_unichar(c)) {
      if (!haveFirst) { haveFirst = true; res.firstStrongRtl = false; }
      sawLtr = true;
    }
    if (sawLtr && sawRtl) { res.eligible = false; return res; }
  }
  return res;
}

bool line_has_color_glyphs(CTLineRef line) {
  CFArrayRef runs = CTLineGetGlyphRuns(line);
  if (runs == nullptr) return false;
  for (CFIndex i = 0, count = CFArrayGetCount(runs); i < count; ++i) {
    CFDictionaryRef attrs = CTRunGetAttributes((CTRunRef)CFArrayGetValueAtIndex(runs, i));
    CTFontRef font = attrs != nullptr ? (CTFontRef)CFDictionaryGetValue(attrs, kCTFontAttributeName) : nullptr;
    if (font != nullptr && (CTFontGetSymbolicTraits(font) & kCTFontTraitColorGlyphs) != 0u) return true;
  }
  return false;
}

inline bool is_ignored_color_attr(NSAttributedStringKey key) {
  return [key isEqualToString:NSForegroundColorAttributeName] ||
         [key isEqualToString:(__bridge NSString *)kCTForegroundColorAttributeName] ||
         [key isEqualToString:(__bridge NSString *)kCTForegroundColorFromContextAttributeName];
}

bool attrs_equal_color_free(NSDictionary<NSAttributedStringKey, id> *cached,
                            NSDictionary<NSAttributedStringKey, id> *input) {
  NSUInteger cachedCount = 0u, inputCount = 0u;
  for (NSAttributedStringKey key in cached) {
    if (is_ignored_color_attr(key)) continue;
    ++cachedCount;
    id inVal = input[key], cVal = cached[key];
    if (cVal != inVal && ![cVal isEqual:inVal]) return false;
  }
  for (NSAttributedStringKey key in input) { if (!is_ignored_color_attr(key)) ++inputCount; }
  return cachedCount == inputCount;
}

bool attributed_string_matches_color_free(NSAttributedString *cached, NSAttributedString *input) {
  if (cached.length != input.length || ![cached.string isEqualToString:input.string]) return false;
  const NSUInteger len = input.length;
  for (NSUInteger pos = 0u; pos < len;) {
    NSRange rC{}, rI{};
    NSDictionary<NSAttributedStringKey, id> *aC = [cached attributesAtIndex:pos effectiveRange:&rC];
    NSDictionary<NSAttributedStringKey, id> *aI = [input attributesAtIndex:pos effectiveRange:&rI];
    if (!attrs_equal_color_free(aC, aI)) return false;
    pos = std::min(NSMaxRange(rC), NSMaxRange(rI));
  }
  return true;
}

struct SingleLineKey {
  uint64_t str_hash, attr_hash;
  NSUInteger length;
  bool operator==(const SingleLineKey &o) const noexcept {
    return str_hash == o.str_hash && attr_hash == o.attr_hash && length == o.length;
  }
};

struct SingleLineKeyHash {
  size_t operator()(const SingleLineKey &k) const noexcept {
    uint64_t h = k.str_hash ^ (k.attr_hash * 0x9E3779B97F4A7C15ULL) ^ static_cast<uint64_t>(k.length);
    h ^= h >> 33u; h *= 0xFF51AFD7ED558CCDULL; h ^= h >> 33u;
    return static_cast<size_t>(h);
  }
};

struct SingleLineCacheItem { SingleLineKey key; NSAttributedString *colorFreeText; NvAppleSingleLineEntry *entry; };

struct SingleLineCacheState {
  std::mutex mu;
  std::list<SingleLineCacheItem> lru;
  std::unordered_multimap<SingleLineKey, std::list<SingleLineCacheItem>::iterator, SingleLineKeyHash> index;
  uint64_t hits = 0u, misses = 0u;
  std::atomic<uint64_t> generation{1u};

  NvAppleSingleLineEntry *_Nullable find_locked(const SingleLineKey &k, NSAttributedString *input) {
    auto range = index.equal_range(k);
    for (auto it = range.first; it != range.second; ++it) {
      if (attributed_string_matches_color_free(it->second->colorFreeText, input)) {
        lru.splice(lru.begin(), lru, it->second);
        ++hits;
        return it->second->entry;
      }
    }
    return nil;
  }

  void insert_locked(const SingleLineKey &k, NSAttributedString *colorFree, NvAppleSingleLineEntry *entry) {
    auto range = index.equal_range(k);
    for (auto it = range.first; it != range.second; ++it) {
      if ([it->second->colorFreeText isEqualToAttributedString:colorFree]) {
        lru.splice(lru.begin(), lru, it->second);
        return;
      }
    }
    while (lru.size() >= kMaxSingleLineEntries) {
      auto vr = index.equal_range(lru.back().key);
      for (auto it = vr.first; it != vr.second; ++it) {
        if (it->second == std::prev(lru.end())) { index.erase(it); break; }
      }
      lru.pop_back();
    }
    lru.push_front(SingleLineCacheItem{k, colorFree, entry});
    index.emplace(k, lru.begin());
  }
};

SingleLineCacheState &single_line_cache() { static auto *state = new SingleLineCacheState(); return *state; }

struct SingleLineProbe {
  bool eligible = false;
  uint32_t colorRgba = kDefaultOpaqueBlackRgba;
  uint64_t attrHash = 0u;
  CGFloat fixedLH = 0.0, flush = 0.0;
  NSLineBreakMode lineBreakMode = NSLineBreakByWordWrapping;
};

/// Allocation-free single-line eligibility and cache-key probe.
SingleLineProbe probe_single_line(NSAttributedString *text) {
  SingleLineProbe out{};
  if (text == nil || text.length == 0u || text.length > kMaxSingleLineLen) return out;
  const StringScan scan = scan_single_line_string(text.string);
  if (!scan.eligible) return out;

  __block bool eligible = true, hasColor = false, sawParagraph = false;
  __block NSParagraphStyle *firstParagraph = nil;
  __block uint32_t uniformRgba = kDefaultOpaqueBlackRgba;
  __block uint64_t attrHash = 0x517CC1B727220A95ULL;
  __block CGFloat fixedLH = 0.0, flush = 0.0;
  __block NSLineBreakMode lineBreakMode = NSLineBreakByWordWrapping;

  [text enumerateAttributesInRange:NSMakeRange(0u, text.length) options:0
                        usingBlock:^(NSDictionary<NSAttributedStringKey, id> *attrs, NSRange range, BOOL *stop) {
    if (attrs[NSBackgroundColorAttributeName] != nil || attrs[NSUnderlineStyleAttributeName] != nil ||
        attrs[NSStrikethroughStyleAttributeName] != nil || attrs[@"nv.text.deco"] != nil ||
        attrs[NSBaselineOffsetAttributeName] != nil || attrs[NSAttachmentAttributeName] != nil ||
        attrs[@"nv.text.placeholder"] != nil || attrs[NSLinkAttributeName] != nil ||
        attrs[NSShadowAttributeName] != nil || attrs[NSStrokeColorAttributeName] != nil ||
        attrs[NSStrokeWidthAttributeName] != nil || attrs[NSTextEffectAttributeName] != nil ||
        attrs[(__bridge NSAttributedStringKey)kCTForegroundColorAttributeName] != nil) {
      eligible = false; *stop = YES; return;
    }
    uint32_t rgba = kDefaultOpaqueBlackRgba;
    if (!color_to_nv_rgba(attrs[NSForegroundColorAttributeName], rgba)) {
      eligible = false; *stop = YES; return;
    }
    if (!hasColor) { hasColor = true; uniformRgba = rgba; }
    else if (uniformRgba != rgba) { eligible = false; *stop = YES; return; }
    if (NSParagraphStyle *ps = attrs[NSParagraphStyleAttributeName]; ps != nil) {
      if (ps.alignment == NSTextAlignmentJustified ||
          ps.firstLineHeadIndent != 0.0 || ps.headIndent != 0.0 || ps.tailIndent != 0.0 ||
          (ps.lineHeightMultiple != 0.0 && std::fabs(ps.lineHeightMultiple - 1.0) > 1e-4) ||
          ps.paragraphSpacingBefore != 0.0) {
        eligible = false; *stop = YES; return;
      }
      if (!sawParagraph) {
        sawParagraph = true;
        firstParagraph = ps;
        lineBreakMode = ps.lineBreakMode;
        if (ps.maximumLineHeight > 0.0 && ps.minimumLineHeight == ps.maximumLineHeight) fixedLH = ps.maximumLineHeight;
        const bool rtl = ps.baseWritingDirection == NSWritingDirectionRightToLeft ? true
                       : ps.baseWritingDirection == NSWritingDirectionLeftToRight ? false : scan.firstStrongRtl;
        flush = ps.alignment == NSTextAlignmentCenter ? 0.5
              : ps.alignment == NSTextAlignmentRight  ? 1.0
              : ps.alignment == NSTextAlignmentLeft   ? 0.0 : (rtl ? 1.0 : 0.0);
      } else if (firstParagraph != ps && ![firstParagraph isEqual:ps]) {
        eligible = false; *stop = YES; return;
      }
    }
    uint64_t runHash = 0u;
    for (NSAttributedStringKey key in attrs) {
      if (is_ignored_color_attr(key)) continue;
      uint64_t kv = static_cast<uint64_t>(key.hash) * 0x9E3779B97F4A7C15ULL ^ static_cast<uint64_t>([attrs[key] hash]);
      kv ^= kv >> 33u;
      runHash += kv;
    }
    attrHash ^= runHash ^ static_cast<uint64_t>(range.length);
    attrHash = (attrHash << 13u) | (attrHash >> 51u);
  }];
  if (!eligible) return out;
  if (!sawParagraph) flush = scan.firstStrongRtl ? 1.0 : 0.0;
  out.eligible = true; out.colorRgba = uniformRgba; out.attrHash = attrHash;
  out.fixedLH = fixedLH; out.flush = flush; out.lineBreakMode = lineBreakMode;
  return out;
}

NSAttributedString *build_color_free_copy(NSAttributedString *text) {
  NSMutableAttributedString *stripped = [[NSMutableAttributedString alloc] initWithString:text.string];
  [text enumerateAttributesInRange:NSMakeRange(0u, text.length) options:0
                        usingBlock:^(NSDictionary<NSAttributedStringKey, id> *attrs, NSRange range, BOOL *) {
    NSMutableDictionary<NSAttributedStringKey, id> *clean = [NSMutableDictionary dictionaryWithCapacity:attrs.count + 1u];
    for (NSAttributedStringKey key in attrs) { if (!is_ignored_color_attr(key)) clean[key] = attrs[key]; }
    clean[(__bridge NSAttributedStringKey)kCTForegroundColorFromContextAttributeName] = @YES;
    [stripped setAttributes:clean range:range];
  }];
  return stripped;
}

void draw_resolved_single_line(CGContextRef ctx, NvAppleSingleLineEntry *entry, uint32_t rgba,
                               CGRect box, bool unbounded, bool overline, uint32_t overline_rgba) {
  const CGFloat alignWidth = unbounded ? entry.visibleWidth : box.size.width;
  const CGFloat penX = box.origin.x + static_cast<CGFloat>(CTLineGetPenOffsetForFlush(entry.line, entry.flushFactor, alignWidth));
  const CGFloat baselineY = box.origin.y + entry.baselineOffset;
  CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
  nv_rgba_to_components(rgba, r, g, b, a);
  CGContextSaveGState(ctx);
  CGContextSetRGBFillColor(ctx, r, g, b, a);
  CGContextSetTextMatrix(ctx, CGAffineTransformMakeScale(1.0, -1.0));
  CGContextSetTextPosition(ctx, penX, baselineY);
  CTLineDraw(entry.line, ctx);
  if (overline) {
    CGFloat or_ = 0.0, og = 0.0, ob = 0.0, oa = 1.0;
    nv_rgba_to_components(overline_rgba, or_, og, ob, oa);
    CGContextSetRGBFillColor(ctx, or_, og, ob, oa);
    CGContextFillRect(ctx, CGRectMake(box.origin.x, box.origin.y, box.size.width, 1.0));
  }
  CGContextRestoreGState(ctx);
}

}  // namespace

@implementation NvAppleSingleLineEntry { CTLineRef _line; }
- (instancetype)initWithLine:(CTLineRef)line visibleWidth:(CGFloat)vw ascent:(CGFloat)asc descent:(CGFloat)desc
                     leading:(CGFloat)lead lineHeight:(CGFloat)lh baselineOffset:(CGFloat)bo
                 flushFactor:(CGFloat)ff hasColorGlyphs:(BOOL)cg {
  if ((self = [super init])) {
    _line = line != nullptr ? (CTLineRef)CFRetain(line) : nullptr;
    _visibleWidth = vw; _ascent = asc; _descent = desc; _leading = lead;
    _lineHeight = lh; _baselineOffset = bo; _flushFactor = ff; _hasColorGlyphs = cg;
  }
  return self;
}
- (void)dealloc { if (_line != nullptr) CFRelease(_line); }
- (CTLineRef)line { return _line; }
@end

@implementation NvAppleSingleLineLineCache

+ (nullable NvAppleSingleLineEntry *)cachedEntryForText:(NSAttributedString *)text width:(CGFloat)width
                                               maxLines:(uint32_t)maxLines outColorRgba:(nullable uint32_t *)outColorRgba {
  (void)maxLines;
  const SingleLineProbe probe = probe_single_line(text);
  if (!probe.eligible) return nil;
  if (outColorRgba != nullptr) *outColorRgba = probe.colorRgba;

  const SingleLineKey key{static_cast<uint64_t>(text.string.hash), probe.attrHash, text.length};
  SingleLineCacheState &cache = single_line_cache();
  const uint64_t genBefore = cache.generation.load(std::memory_order_acquire);
  NvAppleSingleLineEntry *entry = nil;
  {
    std::lock_guard<std::mutex> lock(cache.mu);
    entry = cache.find_locked(key, text);
    if (entry == nil) ++cache.misses;
  }

  if (entry == nil) {
    NSAttributedString *colorFree = build_color_free_copy(text);
    CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)colorFree);
    if (line == nullptr) return nil;
    CGFloat asc = 0.0, desc = 0.0, lead = 0.0;
    double rawWidth = CTLineGetTypographicBounds(line, &asc, &desc, &lead);
    if (probe.lineBreakMode != NSLineBreakByClipping) {
      rawWidth -= CTLineGetTrailingWhitespaceWidth(line);
    }
    const CGFloat visibleWidth = std::max<CGFloat>(0.0, static_cast<CGFloat>(rawWidth));
    const CGFloat lineHeight = probe.fixedLH > 0.0 ? probe.fixedLH : std::max<CGFloat>(asc + desc + std::max<CGFloat>(0.0, lead), 1.0);
    CGFloat baselineOffset = probe.fixedLH > 0.0 ? 0.0 : asc;
    if (probe.fixedLH > 0.0) {
      CFArrayRef runs = CTLineGetGlyphRuns(line);
      for (CFIndex ri = 0, runCount = runs != nullptr ? CFArrayGetCount(runs) : 0; ri < runCount; ++ri) {
        CFDictionaryRef attrs = CTRunGetAttributes((CTRunRef)CFArrayGetValueAtIndex(runs, ri));
        if (attrs == nullptr) continue;
        if (CTFontRef rf = (CTFontRef)CFDictionaryGetValue(attrs, kCTFontAttributeName); rf != nullptr) {
          const CGFloat ra = CTFontGetAscent(rf), rd = CTFontGetDescent(rf);
          baselineOffset = std::max(baselineOffset, (probe.fixedLH - (ra + rd)) * 0.5 + ra);
        }
      }
      if (baselineOffset <= 0.0) baselineOffset = (probe.fixedLH - (asc + desc)) * 0.5 + asc;
    }
    entry = [[NvAppleSingleLineEntry alloc] initWithLine:line visibleWidth:visibleWidth ascent:asc descent:desc
                                                 leading:lead lineHeight:lineHeight baselineOffset:baselineOffset
                                             flushFactor:probe.flush hasColorGlyphs:(line_has_color_glyphs(line) ? YES : NO)];
    CFRelease(line);
    std::lock_guard<std::mutex> lock(cache.mu);
    if (cache.generation.load(std::memory_order_acquire) == genBefore) cache.insert_locked(key, colorFree, entry);
  }
  const bool unconstrained = !std::isfinite(width) || width >= CGFLOAT_MAX * 0.5;
  return (!unconstrained && entry.visibleWidth > width + 1e-3) ? nil : entry;
}

+ (void)clearSharedCache {
  SingleLineCacheState &cache = single_line_cache();
  std::lock_guard<std::mutex> lock(cache.mu);
  cache.lru.clear(); cache.index.clear();
  cache.generation.fetch_add(1u, std::memory_order_acq_rel);
}
+ (uint64_t)cacheGeneration { return single_line_cache().generation.load(std::memory_order_acquire); }
+ (void)getCacheStatsHits:(nullable uint64_t *)hits misses:(nullable uint64_t *)misses entries:(nullable NSUInteger *)entries {
  SingleLineCacheState &cache = single_line_cache();
  std::lock_guard<std::mutex> lock(cache.mu);
  if (hits != nullptr) *hits = cache.hits;
  if (misses != nullptr) *misses = cache.misses;
  if (entries != nullptr) *entries = cache.lru.size();
}
+ (void)resetCacheStats {
  SingleLineCacheState &cache = single_line_cache();
  std::lock_guard<std::mutex> lock(cache.mu);
  cache.hits = 0u; cache.misses = 0u;
}
@end

bool nv_apple_text_is_monochrome_eligible(uint32_t rgba, bool has_color_glyphs) {
  if (has_color_glyphs) return false;
  const uint32_t r = rgba & 0xFFu, g = (rgba >> 8u) & 0xFFu, b = (rgba >> 16u) & 0xFFu;
  return r == g && g == b;
}

static CGColorSpaceRef nv_monochrome_gray_space(void) {
  static CGColorSpaceRef space = NULL;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    space = CGColorSpaceCreateWithName(kCGColorSpaceGenericGrayGamma2_2);
    if (space == NULL) space = CGColorSpaceCreateDeviceGray();
  });
  return space;
}

CGImageRef _Nullable nv_apple_rasterize_monochrome_text(NvAppleSingleLineEntry *entry, CGSize size, CGFloat scale,
                                                        uint32_t rgba, CGFloat draw_x, CGFloat draw_baseline_y) {
  if (entry == nil || entry.line == nullptr || !nv_apple_text_is_monochrome_eligible(rgba, entry.hasColorGlyphs)) return NULL;
  if (!std::isfinite(size.width) || !std::isfinite(size.height) || size.width <= 0.0 || size.height <= 0.0) return NULL;
  const CGFloat s = (std::isfinite(scale) && scale > 0.0) ? scale : 1.0;
  const CGFloat pxW = std::ceil(size.width * s), pxH = std::ceil(size.height * s);
  if (pxW <= 0.0 || pxH <= 0.0 || pxW > kMaxMonochromeRasterDimPx || pxH > kMaxMonochromeRasterDimPx) return NULL;
  const size_t w = static_cast<size_t>(pxW), h = static_cast<size_t>(pxH);
  const size_t bpr = ((w * 2u) + 15u) & ~static_cast<size_t>(15u);
  CGColorSpaceRef graySpace = nv_monochrome_gray_space();
  if (graySpace == NULL) return NULL;
  CGContextRef ctx = CGBitmapContextCreate(
      NULL, w, h, 8u, bpr, graySpace,
      static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrderDefault));
  if (ctx == NULL) return NULL;
  CGContextTranslateCTM(ctx, 0.0, static_cast<CGFloat>(h));
  CGContextScaleCTM(ctx, s, -s);
  CGContextSetAllowsAntialiasing(ctx, true);
  CGContextSetShouldAntialias(ctx, true);
  CGContextSetShouldSmoothFonts(ctx, false);
  CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
  nv_rgba_to_components(rgba, r, g, b, a);
  CGContextSetGrayFillColor(ctx, r, a);
  CGContextSetTextMatrix(ctx, CGAffineTransformMakeScale(1.0, -1.0));
  CGContextSetTextPosition(ctx, draw_x, draw_baseline_y);
  CTLineDraw(entry.line, ctx);
  CGImageRef img = CGBitmapContextCreateImage(ctx);
  CGContextRelease(ctx);
  return img;
}

bool nv_apple_selectable_text_should_teardown(bool is_first_responder, size_t selected_length,
                                              size_t active_touches, bool has_began_or_changed_gesture,
                                              uint64_t scheduled_generation, uint64_t current_generation) {
  return scheduled_generation == current_generation && !is_first_responder &&
         selected_length == 0u && active_touches == 0u && !has_began_or_changed_gesture;
}

bool nv_apple_draw_single_line_fast_path(CGContextRef ctx, NSAttributedString *text, CGRect box,
                                         uint32_t max_lines, bool no_wrap, bool overline, uint32_t overline_rgba) {
  if (ctx == nullptr || text == nil || text.length == 0u || box.size.width <= 0.0) return false;
  const bool unbounded = no_wrap && max_lines == 0u && nv::apple::text_is_left_anchored(text);
  const CGFloat lookupW = unbounded ? CGFLOAT_MAX : box.size.width;
  uint32_t rgba = kDefaultOpaqueBlackRgba;
  NvAppleSingleLineEntry *entry =
      [NvAppleSingleLineLineCache cachedEntryForText:text width:lookupW maxLines:max_lines outColorRgba:&rgba];
  if (entry == nil) return false;
  draw_resolved_single_line(ctx, entry, rgba, box, unbounded, overline, overline_rgba);
  return true;
}

@implementation NvAppleFastTextLayer {
  NvAppleSingleLineEntry *_nvPendingEntry;
  uint32_t _nvPendingRgba;
  BOOL _nvPendingUnbounded, _nvHasPendingLookup;
}

- (instancetype)init {
  if ((self = [super init])) {
    self.needsDisplayOnBoundsChange = YES;
    _nvOverlineRgba = kDefaultOpaqueBlackRgba;
    self.actions = @{@"contents": [NSNull null], @"contentsRect": [NSNull null],
                     @"contentsGravity": [NSNull null], @"bounds": [NSNull null], @"position": [NSNull null]};
  }
  return self;
}

- (void)setNvAttributedText:(nullable NSAttributedString *)nvAttributedText {
  NSAttributedString *next = nvAttributedText != nil ? [nvAttributedText copy] : nil;
  if (_nvAttributedText == next || (_nvAttributedText != nil && next != nil && [_nvAttributedText isEqualToAttributedString:next])) return;
  _nvAttributedText = next;
  if (!_nvSuppressPassiveDraw) [self setNeedsDisplay];
}

- (void)setNvContentBox:(CGRect)nvContentBox {
  if (_nvHasContentBox && CGRectEqualToRect(_nvContentBox, nvContentBox)) return;
  _nvContentBox = nvContentBox; _nvHasContentBox = YES;
  if (!_nvSuppressPassiveDraw) [self setNeedsDisplay];
}

- (void)setNvHasContentBox:(BOOL)nvHasContentBox {
  if (_nvHasContentBox == nvHasContentBox) return;
  _nvHasContentBox = nvHasContentBox;
  if (!_nvSuppressPassiveDraw) [self setNeedsDisplay];
}

- (void)setNvMaxLines:(uint32_t)nvMaxLines {
  if (_nvMaxLines == nvMaxLines) return;
  _nvMaxLines = nvMaxLines;
  if (!_nvSuppressPassiveDraw) [self setNeedsDisplay];
}

- (void)setNvNoWrap:(BOOL)nvNoWrap {
  if (_nvNoWrap == nvNoWrap) return;
  _nvNoWrap = nvNoWrap;
  if (!_nvSuppressPassiveDraw) [self setNeedsDisplay];
}

- (void)setNvOverline:(BOOL)nvOverline {
  if (_nvOverline == nvOverline) return;
  _nvOverline = nvOverline;
  if (!_nvSuppressPassiveDraw) [self setNeedsDisplay];
}

- (void)setNvOverlineRgba:(uint32_t)nvOverlineRgba {
  if (_nvOverlineRgba == nvOverlineRgba) return;
  _nvOverlineRgba = nvOverlineRgba;
  if (_nvOverline && !_nvSuppressPassiveDraw) [self setNeedsDisplay];
}

- (void)setNvSuppressPassiveDraw:(BOOL)nvSuppressPassiveDraw {
  if (_nvSuppressPassiveDraw == nvSuppressPassiveDraw) return;
  _nvSuppressPassiveDraw = nvSuppressPassiveDraw;
  if (nvSuppressPassiveDraw) {
    _nvPendingEntry = nil; _nvHasPendingLookup = NO;
    _nvUsedSingleLineFastPath = NO; _nvUsedMonochromeBacking = NO;
    self.contentsGravity = kCAGravityResize; self.contentsRect = CGRectMake(0.0, 0.0, 1.0, 1.0); self.contents = nil;
  } else {
    [self setNeedsDisplay];
  }
}

- (void)nvReset {
  _nvAttributedText = nil; _nvHasContentBox = NO; _nvContentBox = CGRectZero;
  _nvMaxLines = 0u; _nvNoWrap = NO; _nvOverline = NO; _nvOverlineRgba = kDefaultOpaqueBlackRgba;
  _nvSuppressPassiveDraw = NO; _nvPendingEntry = nil; _nvHasPendingLookup = NO;
  _nvUsedSingleLineFastPath = NO; _nvUsedMonochromeBacking = NO;
  self.contentsGravity = kCAGravityResize;
  self.contentsRect = CGRectMake(0.0, 0.0, 1.0, 1.0);
  self.contents = nil;
}

- (void)display {
  _nvPendingEntry = nil; _nvHasPendingLookup = NO;
  if (_nvSuppressPassiveDraw) {
    _nvUsedSingleLineFastPath = NO; _nvUsedMonochromeBacking = NO;
    self.contentsGravity = kCAGravityResize;
    self.contentsRect = CGRectMake(0.0, 0.0, 1.0, 1.0);
    self.contents = nil;
    return;
  }
  NSAttributedString *text = _nvAttributedText;
  const CGRect bounds = self.bounds, box = _nvHasContentBox ? _nvContentBox : bounds;
  if (text == nil || text.length == 0u || bounds.size.width <= 0.0 || bounds.size.height <= 0.0 || box.size.width <= 0.0) {
    _nvUsedSingleLineFastPath = NO; _nvUsedMonochromeBacking = NO;
    self.contentsGravity = kCAGravityResize;
    self.contentsRect = CGRectMake(0.0, 0.0, 1.0, 1.0);
    self.contents = nil;
    return;
  }
  const bool unbounded = _nvNoWrap && _nvMaxLines == 0u && nv::apple::text_is_left_anchored(text);
  const CGFloat lookupW = unbounded ? CGFLOAT_MAX : box.size.width;
  uint32_t rgba = kDefaultOpaqueBlackRgba;
  NvAppleSingleLineEntry *entry =
      [NvAppleSingleLineLineCache cachedEntryForText:text width:lookupW maxLines:_nvMaxLines outColorRgba:&rgba];
  if (entry != nil && !_nvOverline && nv_apple_text_is_monochrome_eligible(rgba, entry.hasColorGlyphs)) {
    const CGFloat alignWidth = unbounded ? entry.visibleWidth : box.size.width;
    const CGFloat penX = (box.origin.x - bounds.origin.x) +
                         static_cast<CGFloat>(CTLineGetPenOffsetForFlush(entry.line, entry.flushFactor, alignWidth));
    const CGFloat drawBaselineY = (box.origin.y - bounds.origin.y) + entry.baselineOffset;
    const CGFloat scale = self.contentsScale > 0.0 ? self.contentsScale : 1.0;
    CGImageRef mono = nv_apple_rasterize_monochrome_text(entry, bounds.size, scale, rgba, penX, drawBaselineY);
    if (mono != NULL) {
      const CGFloat imgW = static_cast<CGFloat>(CGImageGetWidth(mono));
      const CGFloat imgH = static_cast<CGFloat>(CGImageGetHeight(mono));
      _nvUsedSingleLineFastPath = YES; _nvUsedMonochromeBacking = YES;
      self.contentsGravity = kCAGravityTopLeft;
      if (imgW > 0.0 && imgH > 0.0) {
        const CGFloat wFrac = std::min<CGFloat>(1.0, (bounds.size.width * scale) / imgW);
        const CGFloat hFrac = std::min<CGFloat>(1.0, (bounds.size.height * scale) / imgH);
        self.contentsRect = CGRectMake(0.0, self.contentsAreFlipped ? 0.0 : (1.0 - hFrac), wFrac, hFrac);
      } else {
        self.contentsRect = CGRectMake(0.0, 0.0, 1.0, 1.0);
      }
      self.contents = (__bridge id)mono; CGImageRelease(mono); return;
    }
  }
  self.contentsGravity = kCAGravityResize;
  self.contentsRect = CGRectMake(0.0, 0.0, 1.0, 1.0);
  _nvUsedMonochromeBacking = NO; _nvPendingEntry = entry; _nvPendingRgba = rgba;
  _nvPendingUnbounded = unbounded ? YES : NO; _nvHasPendingLookup = YES;
  [super display];
  _nvPendingEntry = nil; _nvHasPendingLookup = NO;
}

- (void)drawInContext:(CGContextRef)ctx {
  if (_nvSuppressPassiveDraw) { _nvUsedSingleLineFastPath = NO; return; }
  NSAttributedString *text = _nvAttributedText;
  const CGRect box = _nvHasContentBox ? _nvContentBox : self.bounds;
  if (text == nil || text.length == 0u || box.size.width <= 0.0) { _nvUsedSingleLineFastPath = NO; return; }
  const bool needsFlip = !self.contentsAreFlipped;
  if (needsFlip) {
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, 0.0, self.bounds.size.height);
    CGContextScaleCTM(ctx, 1.0, -1.0);
  }
  if (_nvHasPendingLookup) {
    if (_nvPendingEntry != nil) {
      draw_resolved_single_line(ctx, _nvPendingEntry, _nvPendingRgba, box, _nvPendingUnbounded, _nvOverline, _nvOverlineRgba);
      _nvUsedSingleLineFastPath = YES;
      if (needsFlip) CGContextRestoreGState(ctx);
      return;
    }
  } else if (nv_apple_draw_single_line_fast_path(ctx, text, box, _nvMaxLines, _nvNoWrap, _nvOverline, _nvOverlineRgba)) {
    _nvUsedSingleLineFastPath = YES;
    if (needsFlip) CGContextRestoreGState(ctx);
    return;
  }
  _nvUsedSingleLineFastPath = NO;
  const bool unbounded = _nvNoWrap && _nvMaxLines == 0u && nv::apple::text_is_left_anchored(text);
  NvAppleTextLayout *layout = [NvAppleTextLayout cachedLayoutForText:text width:(unbounded ? CGFLOAT_MAX : box.size.width) maxLines:_nvMaxLines];
#if TARGET_OS_OSX
  NSGraphicsContext *prev = NSGraphicsContext.currentContext;
  NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES];
  [layout drawAtPoint:box.origin];
  NSGraphicsContext.currentContext = prev;
#else
  UIGraphicsPushContext(ctx);
  [layout drawAtPoint:box.origin];
  UIGraphicsPopContext();
#endif
  if (needsFlip) CGContextRestoreGState(ctx);
}
@end
