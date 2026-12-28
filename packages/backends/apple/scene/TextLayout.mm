#import <nv/apple/text_layout.h>
#import <nv/apple/support.h>

#import <CoreText/CoreText.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <list>
#include <mutex>
#include <unordered_map>
#include <vector>

#if TARGET_OS_OSX
typedef NSColor NvLayoutColor;
#else
typedef UIColor NvLayoutColor;
#endif
namespace {
constexpr size_t kMaxCachedLayouts = 4096u;
constexpr NSUInteger kMaxCachedTextLen = 2048u;
CGFloat fixed_line_height(NSParagraphStyle *para) {
  return para != nil && para.maximumLineHeight > 0.0 && para.minimumLineHeight == para.maximumLineHeight
             ? para.maximumLineHeight : 0.0;
}

inline bool is_rtl_unichar(unichar ch) noexcept {
  return (ch >= 0x0590u && ch <= 0x08FFu) || ch == 0x200Fu || (ch >= 0xFB1Du && ch <= 0xFDFFu) || (ch >= 0xFE70u && ch <= 0xFEFFu);
}
bool is_paragraph_rtl(NSString *str, NSRange paraRange, NSWritingDirection dir, CTLineRef firstLine) {
  if (dir == NSWritingDirectionLeftToRight) return false;
  if (dir == NSWritingDirectionRightToLeft) return true;
  for (NSUInteger i = paraRange.location, end = NSMaxRange(paraRange); i < end; ++i) {
    const unichar ch = [str characterAtIndex:i];
    if (is_rtl_unichar(ch)) return true;
    if ((ch >= 'A' && ch <= 'Z') || (ch >= 'a' && ch <= 'z') || (ch >= 0x00C0u && ch <= 0x02AFu) ||
        (ch >= 0x0370u && ch <= 0x052Fu) || ch == 0x200Eu ||
        (ch >= 0x3040u && ch <= 0x9FFFu) || (ch >= 0xAC00u && ch <= 0xD7AFu)) return false;
  }
  if (firstLine != nullptr) {
    CFArrayRef runs = CTLineGetGlyphRuns(firstLine);
    if (runs != nullptr && CFArrayGetCount(runs) > 0) {
      return (CTRunGetStatus((CTRunRef)CFArrayGetValueAtIndex(runs, 0)) & kCTRunStatusRightToLeft) != 0;
    }
  }
  return false;
}

NSAttributedString *create_ct_attributed_string(NSAttributedString *src) {
  NSMutableAttributedString *out = [src mutableCopy];
  [src enumerateAttribute:NSForegroundColorAttributeName inRange:NSMakeRange(0u, out.length) options:0
               usingBlock:^(NvLayoutColor *color, NSRange range, BOOL *) {
                 if (CGColorRef cg = color != nil ? color.CGColor : nullptr; cg != nullptr)
                   [out addAttribute:(__bridge NSAttributedStringKey)kCTForegroundColorAttributeName value:(__bridge id)cg range:range];
               }];
  return out;
}

CGFloat run_baseline_offset(CTRunRef run) {
  CFDictionaryRef a = CTRunGetAttributes(run);
  NSNumber *n = a != nullptr ? (__bridge NSNumber *)CFDictionaryGetValue(a, (__bridge const void *)NSBaselineOffsetAttributeName) : nil;
  return n != nil ? n.doubleValue : 0.0;
}
bool run_is_placeholder(CTRunRef run) {
  CFDictionaryRef a = CTRunGetAttributes(run);
  return a != nullptr && CFDictionaryContainsKey(a, (__bridge const void *)@"nv.text.placeholder");
}

void draw_line_flipped(CGContextRef ctx, CTLineRef line, CGFloat x, CGFloat y) {
  CFArrayRef runs = CTLineGetGlyphRuns(line);
  const CFIndex count = runs != nullptr ? CFArrayGetCount(runs) : 0;
  bool perRun = false;
  for (CFIndex i = 0; i < count && !perRun; ++i) {
    CTRunRef r = (CTRunRef)CFArrayGetValueAtIndex(runs, i);
    perRun = run_baseline_offset(r) != 0.0 || run_is_placeholder(r);
  }
  if (!perRun) { CGContextSetTextPosition(ctx, x, y); CTLineDraw(line, ctx); return; }
  for (CFIndex i = 0; i < count; ++i) {
    CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, i);
    if (run_is_placeholder(run)) continue;
    CGContextSetTextPosition(ctx, x, y);
    CTRunDraw(run, ctx, CFRangeMake(0, 0));
  }
}

struct LaidOutLine {
  CTLineRef line = nullptr;
  CGFloat x = 0.0, top = 0.0, height = 0.0, baselineY = 0.0, visibleWidth = 0.0, clipWidth = 0.0;
  bool hasDecoration = false;
  NSRange stringRange = NSMakeRange(0, 0);
};

struct LayoutCacheKey {
  uint64_t text_hash;
  uint32_t max_lines;
  NSUInteger length;
  bool operator==(const LayoutCacheKey &o) const noexcept {
    return text_hash == o.text_hash && max_lines == o.max_lines && length == o.length;
  }
};
struct LayoutCacheKeyHash {
  size_t operator()(const LayoutCacheKey &k) const noexcept {
    uint64_t h = k.text_hash ^ ((static_cast<uint64_t>(k.max_lines) << 32u) | static_cast<uint64_t>(k.length));
    h ^= h >> 33u; h *= 0xFF51AFD7ED558CCDULL; h ^= h >> 33u;
    return static_cast<size_t>(h);
  }
};
struct LayoutCacheEntry { LayoutCacheKey key; NvAppleTextLayout *layout; bool left_anchored; };

struct SharedLayoutCache {
  std::mutex mu;
  std::list<LayoutCacheEntry> lru;
  std::unordered_multimap<LayoutCacheKey, std::list<LayoutCacheEntry>::iterator, LayoutCacheKeyHash> index;
  uint64_t hits = 0u;
  uint64_t misses = 0u;
  std::atomic<uint64_t> generation{1u};

  NvAppleTextLayout *find_locked(const LayoutCacheKey &k, NSAttributedString *text, CGFloat width, uint32_t maxLines) {
    auto range = index.equal_range(k);
    std::list<LayoutCacheEntry>::iterator tightFit = lru.end();
    for (auto it = range.first; it != range.second; ++it) {
      NvAppleTextLayout *cand = it->second->layout;
      if ([cand isLayoutOfText:text width:width maxLines:maxLines]) {
        lru.splice(lru.begin(), lru, it->second);
        ++hits;
        return cand;
      }
      // Tight-fit handoff: a left-anchored layout measured at >= `width` whose laid-out width
      // strictly fits inside `width` draws identically without re-shaping.
      if (tightFit == lru.end() && width < CGFLOAT_MAX && it->second->left_anchored &&
          cand.width >= width && cand.size.width <= width &&
          (text == cand.text || [text isEqualToAttributedString:cand.text])) {
        tightFit = it->second;
      }
    }
    if (tightFit != lru.end()) {
      lru.splice(lru.begin(), lru, tightFit);
      ++hits;
      return tightFit->layout;
    }
    return nil;
  }

  void insert_locked(const LayoutCacheKey &k, NvAppleTextLayout *layout, bool left_anchored) {
    auto range = index.equal_range(k);
    for (auto it = range.first; it != range.second; ++it) {
      if ([it->second->layout isLayoutOfText:layout.text width:layout.width maxLines:layout.maxLines]) {
        lru.splice(lru.begin(), lru, it->second);
        return;
      }
    }
    while (lru.size() >= kMaxCachedLayouts) {
      auto vr = index.equal_range(lru.back().key);
      for (auto it = vr.first; it != vr.second; ++it) {
        if (it->second == std::prev(lru.end())) { index.erase(it); break; }
      }
      lru.pop_back();
    }
    lru.push_front(LayoutCacheEntry{k, layout, left_anchored});
    index.emplace(k, lru.begin());
  }
};

SharedLayoutCache &shared_cache() { static auto *cache = new SharedLayoutCache(); return *cache; }
bool run_has_decoration(CFDictionaryRef attrs) {
  return attrs != nullptr &&
         (CFDictionaryContainsKey(attrs, (__bridge const void *)NSBackgroundColorAttributeName) ||
          CFDictionaryContainsKey(attrs, (__bridge const void *)NSStrikethroughStyleAttributeName) ||
          CFDictionaryContainsKey(attrs, (__bridge const void *)@"nv.text.deco"));
}
}  // namespace
namespace nv::apple {
void configure_css_text_container(NSTextContainer *container, uint32_t max_lines) {
  container.lineFragmentPadding = 0.0;
  container.maximumNumberOfLines = static_cast<NSUInteger>(max_lines);
  container.lineBreakMode = max_lines > 0u ? NSLineBreakByTruncatingTail : NSLineBreakByWordWrapping;
}
bool text_is_left_anchored(NSAttributedString *_Nullable text) {
  if (text == nil || text.length == 0u) return true;
  NSString *str = text.string;
  for (NSUInteger i = 0u, len = str.length; i < len; ++i) {
    if (is_rtl_unichar([str characterAtIndex:i])) return false;
  }
  __block bool ok = true;
  [text enumerateAttribute:NSParagraphStyleAttributeName inRange:NSMakeRange(0u, text.length) options:0
                usingBlock:^(NSParagraphStyle *ps, NSRange, BOOL *stop) {
                  if (ps == nil) return;
                  if (ps.alignment == NSTextAlignmentCenter || ps.alignment == NSTextAlignmentRight ||
                      ps.alignment == NSTextAlignmentJustified ||
                      (ps.alignment == NSTextAlignmentNatural && ps.baseWritingDirection == NSWritingDirectionRightToLeft)) {
                    ok = false; *stop = YES;
                  }
                }];
  return ok;
}
}  // namespace nv::apple

@implementation NvAppleTextLayout {
  std::vector<LaidOutLine> _lines;
  CGSize _cachedSize;
}

+ (NvAppleTextLayout *)cachedLayoutForText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  if (text == nil || text.length == 0u || text.length > kMaxCachedTextLen) {
    return [[NvAppleTextLayout alloc] initWithText:(text ?: [[NSAttributedString alloc] init]) width:width maxLines:maxLines];
  }
  const LayoutCacheKey key{static_cast<uint64_t>(text.string.hash), maxLines, text.length};
  SharedLayoutCache &cache = shared_cache();
  const uint64_t genBefore = cache.generation.load(std::memory_order_acquire);
  {
    std::lock_guard<std::mutex> lock(cache.mu);
    if (NvAppleTextLayout *hit = cache.find_locked(key, text, width, maxLines)) return hit;
    ++cache.misses;
  }
  NvAppleTextLayout *built = [[NvAppleTextLayout alloc] initWithText:text width:width maxLines:maxLines];
  const bool leftAnchored = nv::apple::text_is_left_anchored(text);
  std::lock_guard<std::mutex> lock(cache.mu);
  if (cache.generation.load(std::memory_order_acquire) == genBefore) {
    cache.insert_locked(key, built, leftAnchored);
  }
  return built;
}

+ (void)clearSharedCache {
  SharedLayoutCache &c = shared_cache(); std::lock_guard<std::mutex> lock(c.mu);
  c.lru.clear(); c.index.clear(); c.generation.fetch_add(1u, std::memory_order_acq_rel);
}
+ (uint64_t)cacheGeneration { return shared_cache().generation.load(std::memory_order_acquire); }
+ (void)getCacheStatsHits:(uint64_t *)hits misses:(uint64_t *)misses entries:(NSUInteger *)entries {
  SharedLayoutCache &c = shared_cache(); std::lock_guard<std::mutex> lock(c.mu);
  if (hits) *hits = c.hits; if (misses) *misses = c.misses; if (entries) *entries = c.lru.size();
}
+ (void)resetCacheStats {
  SharedLayoutCache &c = shared_cache(); std::lock_guard<std::mutex> lock(c.mu);
  c.hits = 0u; c.misses = 0u;
}
- (void)dealloc { for (LaidOutLine &e : _lines) if (e.line) CFRelease(e.line); }

- (instancetype)initWithText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  if ((self = [super init])) {
    _text = [text copy];
    _width = width;
    _maxLines = maxLines;
    _cachedSize = CGSizeZero;
    if (_text.length == 0u) return self;

    NSAttributedString *ctAttr = create_ct_attributed_string(_text);
    CTTypesetterRef ts = CTTypesetterCreateWithAttributedString((__bridge CFAttributedStringRef)ctAttr);
    if (ts == nullptr) return self;

    NSString *rawStr = _text.string;
    const NSUInteger totalLen = rawStr.length;
    const bool unconstrained = !std::isfinite(width) || width >= CGFLOAT_MAX * 0.5;
    const CGFloat layoutWidth = unconstrained ? CGFLOAT_MAX : std::max<CGFloat>(0.0, width);

    struct PendingLine {
      CTLineRef line;
      CGFloat visibleWidth, top, height, baselineY, flush, clipWidth;
      bool hasDecoration;
      NSRange stringRange;
    };
    std::vector<PendingLine> pending;
    CGFloat cursorY = 0.0, maxLineWidth = 0.0;
    NSUInteger paraPos = 0u;
    bool hitMaxLines = false;

    while (paraPos < totalLen && !hitMaxLines) {
      NSUInteger hardEnd = paraPos;
      while (hardEnd < totalLen) {
        const unichar c = [rawStr characterAtIndex:hardEnd];
        if (c == '\n' || c == '\r' || c == 0x2028u || c == 0x2029u) break;
        ++hardEnd;
      }
      NSUInteger nextParaPos = hardEnd;
      if (hardEnd < totalLen) {
        const unichar c = [rawStr characterAtIndex:hardEnd];
        nextParaPos = (c == '\r' && hardEnd + 1u < totalLen && [rawStr characterAtIndex:hardEnd + 1u] == '\n')
                          ? hardEnd + 2u
                          : hardEnd + 1u;
      }

      NSParagraphStyle *ps = [_text attribute:NSParagraphStyleAttributeName atIndex:paraPos effectiveRange:nullptr];
      const NSLineBreakMode lb = ps != nil ? ps.lineBreakMode : NSLineBreakByWordWrapping;
      const NSTextAlignment align = ps != nil ? ps.alignment : NSTextAlignmentNatural;
      const NSWritingDirection dir = ps != nil ? ps.baseWritingDirection : NSWritingDirectionNatural;
      const CGFloat fixedLH = fixed_line_height(ps);
      const NSRange paraRange = NSMakeRange(paraPos, hardEnd - paraPos);

      if (paraPos == hardEnd) {
        NvPlatformFont *f = [_text attribute:NSFontAttributeName atIndex:paraPos effectiveRange:nullptr];
        const CGFloat asc = f != nil ? f.ascender : 12.0, desc = f != nil ? -f.descender : 3.0;
        const CGFloat lh = fixedLH > 0.0 ? fixedLH : std::ceil(asc + desc);
        const CGFloat base = fixedLH > 0.0 ? (fixedLH - (asc + desc)) * 0.5 + asc : asc;
        pending.push_back(PendingLine{nullptr, 0.0, cursorY, lh, cursorY + base, 0.0, 0.0, false,
                                      NSMakeRange(paraPos, nextParaPos - paraPos)});
        cursorY += lh;
        if (maxLines > 0u && pending.size() >= maxLines) hitMaxLines = true;
        paraPos = nextParaPos;
        continue;
      }

      NSUInteger pos = paraPos;
      bool paraRtlResolved = false, paraIsRtl = false;
      while (pos < hardEnd && !hitMaxLines) {
        const bool isLastCapped = (maxLines > 0u && pending.size() + 1u == maxLines);
        CFIndex lineLen = (unconstrained || lb == NSLineBreakByClipping)
                              ? static_cast<CFIndex>(hardEnd - pos)
                              : (lb == NSLineBreakByCharWrapping
                                     ? CTTypesetterSuggestClusterBreak(ts, static_cast<CFIndex>(pos), layoutWidth)
                                     : CTTypesetterSuggestLineBreak(ts, static_cast<CFIndex>(pos), layoutWidth));
        lineLen = std::min<CFIndex>(lineLen, static_cast<CFIndex>(hardEnd - pos));
        if (lineLen <= 0) {
          const NSRange cl = [rawStr rangeOfComposedCharacterSequenceAtIndex:pos];
          lineLen = std::max<CFIndex>(1, static_cast<CFIndex>(std::min<NSUInteger>(cl.length, hardEnd - pos)));
        }

        const bool hasMoreText = (pos + static_cast<NSUInteger>(lineLen) < hardEnd) || (nextParaPos < totalLen);
        CTLineRef line = nullptr;
        bool wasTruncated = false;
        CGFloat lineClipWidth = 0.0;

        if (isLastCapped && hasMoreText && !unconstrained) {
          const NSUInteger attrIdx = std::min(pos + static_cast<NSUInteger>(lineLen) - 1u, hardEnd - 1u);
          NSAttributedString *tokStr =
              [[NSAttributedString alloc] initWithString:@"\u2026"
                                              attributes:[ctAttr attributesAtIndex:attrIdx effectiveRange:nullptr]];
          CTLineRef tokLine = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)tokStr);
          CTLineRef fullLine = nullptr;
          if (pos + static_cast<NSUInteger>(lineLen) < hardEnd) {
            fullLine = CTTypesetterCreateLine(ts, CFRangeMake(static_cast<CFIndex>(pos),
                                                              static_cast<CFIndex>(hardEnd - pos)));
          } else {
            NSMutableAttributedString *withEllipsis =
                [[ctAttr attributedSubstringFromRange:NSMakeRange(pos, hardEnd - pos)] mutableCopy];
            [withEllipsis appendAttributedString:tokStr];
            fullLine = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)withEllipsis);
          }
          if (fullLine != nullptr && tokLine != nullptr) {
            const CFIndex tokGlyphs = CTLineGetGlyphCount(tokLine);
            line = CTLineCreateTruncatedLine(fullLine, layoutWidth, kCTLineTruncationEnd, tokLine);
            if (line == nullptr || CTLineGetGlyphCount(line) <= tokGlyphs) {
              // Match TextKit 1 (`NSLineBreakByTruncatingTail`): keep at least the first cluster
              // before the ellipsis, clipped to `layoutWidth` when the box is narrower than both.
              if (line != nullptr) CFRelease(line);
              const NSRange firstCluster = [rawStr rangeOfComposedCharacterSequenceAtIndex:pos];
              const NSUInteger keepLen = std::min<NSUInteger>(firstCluster.length, hardEnd - pos);
              NSMutableAttributedString *minTrunc =
                  [[ctAttr attributedSubstringFromRange:NSMakeRange(pos, keepLen)] mutableCopy];
              [minTrunc appendAttributedString:tokStr];
              line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)minTrunc);
              lineClipWidth = layoutWidth;
            }
            wasTruncated = true;
          }
          if (fullLine != nullptr) CFRelease(fullLine);
          if (tokLine != nullptr) CFRelease(tokLine);
        }

        if (line == nullptr) line = CTTypesetterCreateLine(ts, CFRangeMake(static_cast<CFIndex>(pos), lineLen));
        if (line == nullptr) break;
        if (!paraRtlResolved) { paraIsRtl = is_paragraph_rtl(rawStr, paraRange, dir, line); paraRtlResolved = true; }

        const bool isLastLineOfPara = (pos + static_cast<NSUInteger>(lineLen) >= hardEnd) || wasTruncated;
        CGFloat asc = 0.0, desc = 0.0, lead = 0.0;
        const double rawAdvance = CTLineGetTypographicBounds(line, &asc, &desc, &lead);
        const double trailingWs = CTLineGetTrailingWhitespaceWidth(line);
        const bool trimWs = (!isLastLineOfPara) || (lb != NSLineBreakByClipping);
        CGFloat visibleWidth = std::max<CGFloat>(0.0, rawAdvance - (trimWs ? trailingWs : 0.0));

        if (align == NSTextAlignmentJustified && !isLastLineOfPara && !unconstrained && layoutWidth > 0.0) {
          if (CTLineRef justified = CTLineCreateJustifiedLine(line, 1.0, layoutWidth); justified != nullptr) {
            CFRelease(line);
            line = justified;
            const double jRaw = CTLineGetTypographicBounds(line, &asc, &desc, &lead);
            const CGFloat jVis = std::max<CGFloat>(0.0, jRaw - CTLineGetTrailingWhitespaceWidth(line));
            // Clamp floating-point rounding overshoot from justification when the line already fit.
            visibleWidth = (visibleWidth <= layoutWidth) ? std::min(jVis, layoutWidth) : jVis;
          }
        }
        if (lineClipWidth > 0.0) visibleWidth = std::min(visibleWidth, lineClipWidth);
        maxLineWidth = std::max(maxLineWidth, visibleWidth);

        bool hasDeco = false, hasShift = false;
        CGFloat unshiftedAsc = 0.0, unshiftedDesc = 0.0, unshiftedLead = 0.0, baselineOffset = 0.0;
        CFArrayRef runs = CTLineGetGlyphRuns(line);
        const CFIndex runCount = runs != nullptr ? CFArrayGetCount(runs) : 0;
        for (CFIndex ri = 0; ri < runCount; ++ri) {
          CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, ri);
          CFDictionaryRef attrs = CTRunGetAttributes(run);
          if (attrs == nullptr) continue;
          if (run_baseline_offset(run) != 0.0) hasShift = true;
          if (run_is_placeholder(run)) {
            CGFloat pa = 0.0, pd = 0.0, pl = 0.0;
            CTRunGetTypographicBounds(run, CFRangeMake(0, 0), &pa, &pd, &pl);
            unshiftedAsc = std::max(unshiftedAsc, pa); unshiftedDesc = std::max(unshiftedDesc, pd);
          } else if (CTFontRef rf = (CTFontRef)CFDictionaryGetValue(attrs, kCTFontAttributeName); rf != nullptr) {
            const CGFloat ra = CTFontGetAscent(rf), rd = CTFontGetDescent(rf), rl = std::max<CGFloat>(0.0, CTFontGetLeading(rf));
            unshiftedAsc = std::max(unshiftedAsc, ra); unshiftedDesc = std::max(unshiftedDesc, rd); unshiftedLead = std::max(unshiftedLead, rl);
            if (fixedLH > 0.0) baselineOffset = std::max(baselineOffset, (fixedLH - (ra + rd)) * 0.5 + ra);
          }
          if (run_has_decoration(attrs)) hasDeco = true;
        }
        if (hasShift && unshiftedAsc + unshiftedDesc > 0.0) { asc = unshiftedAsc; desc = unshiftedDesc; lead = unshiftedLead; }
        CGFloat lineHeight = fixedLH > 0.0 ? fixedLH : std::max<CGFloat>(asc + desc + std::max<CGFloat>(0.0, lead), 1.0);
        if (fixedLH <= 0.0) baselineOffset = asc;
        else if (baselineOffset <= 0.0) baselineOffset = (fixedLH - (asc + desc)) * 0.5 + asc;

        const CGFloat flush = (lineClipWidth > 0.0)            ? (paraIsRtl ? 1.0 : 0.0)
                              : align == NSTextAlignmentLeft   ? 0.0
                              : align == NSTextAlignmentCenter ? 0.5
                              : align == NSTextAlignmentRight  ? 1.0
                                                               : (paraIsRtl ? 1.0 : 0.0);
        const NSUInteger endOfLine = pos + static_cast<NSUInteger>(lineLen);
        const NSUInteger rangeLen = (endOfLine == hardEnd) ? (nextParaPos - pos) : static_cast<NSUInteger>(lineLen);
        pending.push_back(PendingLine{line, visibleWidth, cursorY, lineHeight, cursorY + baselineOffset, flush,
                                      lineClipWidth, hasDeco, NSMakeRange(pos, rangeLen)});
        cursorY += lineHeight;
        pos += static_cast<NSUInteger>(lineLen);
        if (isLastCapped) hitMaxLines = true;
      }
      paraPos = nextParaPos;
    }
    CFRelease(ts);

    const CGFloat alignWidth = unconstrained ? maxLineWidth : layoutWidth;
    _lines.reserve(pending.size());
    for (const PendingLine &p : pending) {
      const CGFloat x = (p.line == nullptr || p.clipWidth > 0.0)
                            ? 0.0
                            : (CGFloat)CTLineGetPenOffsetForFlush(p.line, p.flush, alignWidth);
      _lines.push_back(LaidOutLine{p.line, x, p.top, p.height, p.baselineY, p.visibleWidth, p.clipWidth,
                                   p.hasDecoration, p.stringRange});
    }
    _cachedSize = CGSizeMake(maxLineWidth, cursorY);
  }
  return self;
}

- (CGSize)size { return _cachedSize; }

- (BOOL)isLayoutOfText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  return width == _width && [self matchesText:text maxLines:maxLines];
}

- (BOOL)matchesText:(NSAttributedString *)text maxLines:(uint32_t)maxLines {
  return maxLines == _maxLines && (text == _text || [text isEqualToAttributedString:_text]);
}

- (void)drawAtPoint:(CGPoint)origin {
#if TARGET_OS_OSX
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
#else
  CGContextRef ctx = UIGraphicsGetCurrentContext();
#endif
  if (ctx == nullptr || _lines.empty()) return;
  const CGRect clip = CGContextGetClipBoundingBox(ctx);
  const bool hasClip = !CGRectIsEmpty(clip) && !CGRectIsInfinite(clip);
  CGContextSaveGState(ctx);
  for (const LaidOutLine &entry : _lines) {
    if (entry.line == nullptr || (hasClip && origin.y + entry.top + entry.height + 8.0 < clip.origin.y)) continue;
    if (hasClip && origin.y + entry.top - 8.0 > CGRectGetMaxY(clip)) break;
    CFArrayRef runs = entry.hasDecoration ? CTLineGetGlyphRuns(entry.line) : nullptr;
    const CFIndex runCount = runs != nullptr ? CFArrayGetCount(runs) : 0;
    for (CFIndex ri = 0; ri < runCount; ++ri) {
      CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, ri);
      CFDictionaryRef attrs = CTRunGetAttributes(run);
      NvLayoutColor *bg = attrs != nullptr
          ? (__bridge NvLayoutColor *)CFDictionaryGetValue(attrs, (__bridge const void *)NSBackgroundColorAttributeName) : nil;
      if (bg == nil) continue;
      const CFRange rRange = CTRunGetStringRange(run);
      const CGFloat x0 = CTLineGetOffsetForStringIndex(entry.line, rRange.location, nullptr);
      const CGFloat x1 = CTLineGetOffsetForStringIndex(entry.line, rRange.location + rRange.length, nullptr);
      // Paint inline background over the glyph ascent+descent box, not the full line-height box.
      CGFloat runAsc = 0.0, runDesc = 0.0;
      CTRunGetTypographicBounds(run, CFRangeMake(0, 0), &runAsc, &runDesc, nullptr);
      CGContextSetFillColorWithColor(ctx, bg.CGColor);
      CGContextFillRect(ctx, CGRectMake(origin.x + entry.x + std::min(x0, x1), origin.y + entry.baselineY - runAsc,
                                        std::fabs(x1 - x0), runAsc + runDesc));
    }

    if (entry.clipWidth > 0.0) {
      CGContextSaveGState(ctx);
      CGContextClipToRect(ctx, CGRectMake(origin.x, origin.y + entry.top - 4.0, entry.clipWidth, entry.height + 8.0));
    }
    CGContextSetTextMatrix(ctx, CGAffineTransformMakeScale(1.0, -1.0));
    draw_line_flipped(ctx, entry.line, origin.x + entry.x, origin.y + entry.baselineY);
    if (entry.clipWidth > 0.0) CGContextRestoreGState(ctx);

    for (CFIndex ri = 0; ri < runCount; ++ri) {
      CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, ri);
      CFDictionaryRef attrs = CTRunGetAttributes(run);
      if (attrs == nullptr) continue;
      NSNumber *packed = (__bridge NSNumber *)CFDictionaryGetValue(attrs, (__bridge const void *)@"nv.text.deco");
      NSNumber *strike = (__bridge NSNumber *)CFDictionaryGetValue(attrs, (__bridge const void *)NSStrikethroughStyleAttributeName);
      const uint32_t raw = packed != nil ? packed.unsignedIntValue : 0u;
      const uint8_t deco = packed != nil ? static_cast<uint8_t>((raw >> 8u) & 0xFFu)
                                         : (strike != nil && strike.integerValue != 0 ? NV_TEXT_DECORATION_LINE_THROUGH : 0u);
      const uint8_t dstyle = packed != nil ? static_cast<uint8_t>(raw & 0xFFu) : NV_TEXT_DECORATION_STYLE_SOLID;
      const bool drawWavyUnder = (deco & NV_TEXT_DECORATION_UNDERLINE) != 0u && dstyle == NV_TEXT_DECORATION_STYLE_WAVY;
      const bool drawOver = (deco & NV_TEXT_DECORATION_OVERLINE) != 0u;
      const bool drawStrike = (deco & NV_TEXT_DECORATION_LINE_THROUGH) != 0u;
      if (!drawWavyUnder && !drawOver && !drawStrike) continue;
      const CFRange rRange = CTRunGetStringRange(run);
      const CGFloat x0 = origin.x + entry.x + CTLineGetOffsetForStringIndex(entry.line, rRange.location, nullptr);
      const CGFloat x1 = origin.x + entry.x + CTLineGetOffsetForStringIndex(entry.line, rRange.location + rRange.length, nullptr);
      const CGFloat lo = std::min(x0, x1), hi = std::max(x0, x1);
      CTFontRef rf = (CTFontRef)CFDictionaryGetValue(attrs, kCTFontAttributeName);
      const CGFloat xHeight = rf ? CTFontGetXHeight(rf) : 6.0, asc = rf ? CTFontGetAscent(rf) : 12.0;
      const CGFloat uPos = rf ? CTFontGetUnderlinePosition(rf) : -2.0, thickness = rf ? std::max<CGFloat>(1.0, CTFontGetUnderlineThickness(rf)) : 1.0;
      if (CGColorRef fg = (CGColorRef)CFDictionaryGetValue(attrs, kCTForegroundColorAttributeName)) CGContextSetStrokeColorWithColor(ctx, fg);
      if (drawWavyUnder) nv::apple::draw_styled_text_rule(ctx, lo, hi, origin.y + entry.baselineY - uPos, dstyle, thickness);
      if (drawOver) nv::apple::draw_styled_text_rule(ctx, lo, hi, origin.y + entry.baselineY - asc + thickness * 0.5, dstyle, thickness);
      if (drawStrike) nv::apple::draw_styled_text_rule(ctx, lo, hi, origin.y + entry.baselineY - xHeight * 0.45, dstyle, thickness);
    }
  }
  CGContextRestoreGState(ctx);
}

- (NSUInteger)characterIndexAtPoint:(CGPoint)point {
  if (_lines.empty() || _text.length == 0u) return NSNotFound;
  for (const LaidOutLine &entry : _lines) {
    if (point.y < entry.top || point.y >= entry.top + entry.height) continue;
    if (entry.line == nullptr) return NSNotFound;
    const CGFloat localX = point.x - entry.x;
    if (localX < 0.0 || localX >= entry.visibleWidth) return NSNotFound;
    CFArrayRef runs = CTLineGetGlyphRuns(entry.line);
    for (CFIndex ri = 0, runCount = runs ? CFArrayGetCount(runs) : 0; ri < runCount; ++ri) {
      CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, ri);
      const CFIndex glyphCount = CTRunGetGlyphCount(run);
      if (glyphCount <= 0) continue;
      CFDictionaryRef attrs = CTRunGetAttributes(run);
      const bool isPh = run_is_placeholder(run);
      CTFontRef rf = attrs ? (CTFontRef)CFDictionaryGetValue(attrs, kCTFontAttributeName) : nullptr;
      if (!isPh && rf == nullptr) continue;
      std::vector<CGPoint> posBuf; const CGPoint *positions = CTRunGetPositionsPtr(run);
      if (!positions) { posBuf.resize((size_t)glyphCount); CTRunGetPositions(run, CFRangeMake(0, glyphCount), posBuf.data()); positions = posBuf.data(); }
      std::vector<CGSize> advBuf; const CGSize *advances = CTRunGetAdvancesPtr(run);
      if (!advances) { advBuf.resize((size_t)glyphCount); CTRunGetAdvances(run, CFRangeMake(0, glyphCount), advBuf.data()); advances = advBuf.data(); }
      std::vector<CFIndex> idxBuf; const CFIndex *indices = CTRunGetStringIndicesPtr(run);
      if (!indices) { idxBuf.resize((size_t)glyphCount); CTRunGetStringIndices(run, CFRangeMake(0, glyphCount), idxBuf.data()); indices = idxBuf.data(); }
      CGFloat asc = 0.0, desc = 0.0;
      if (isPh) CTRunGetTypographicBounds(run, CFRangeMake(0, 0), &asc, &desc, nullptr);
      else { asc = CTFontGetAscent(rf); desc = CTFontGetDescent(rf); }
      for (CFIndex gi = 0; gi < glyphCount; ++gi) {
        if (localX < positions[gi].x || localX >= positions[gi].x + advances[gi].width) continue;
        const CFIndex charIdx = indices[gi];
        if (charIdx < 0 || static_cast<NSUInteger>(charIdx) >= _text.length) return NSNotFound;
        if (!isPh && [NSCharacterSet.whitespaceAndNewlineCharacterSet characterIsMember:[_text.string characterAtIndex:(NSUInteger)charIdx]]) return NSNotFound;
        return (point.y < entry.baselineY - asc || point.y >= entry.baselineY + desc) ? NSNotFound : (NSUInteger)charIdx;
      }
    }
    return NSNotFound;
  }
  return NSNotFound;
}

- (NSInteger)lineIndexForCharacterIndex:(NSUInteger)index {
  if (_lines.empty()) return 0;
  for (size_t i = 0; i < _lines.size(); ++i) {
    const NSRange r = _lines[i].stringRange;
    if (index >= r.location && index < NSMaxRange(r)) return static_cast<NSInteger>(i);
  }
  return static_cast<NSInteger>(_lines.size() - 1u);
}
- (NSRange)characterRangeForLineIndex:(NSInteger)lineIndex {
  return (lineIndex < 0 || static_cast<size_t>(lineIndex) >= _lines.size())
             ? NSMakeRange(NSNotFound, 0) : _lines[static_cast<size_t>(lineIndex)].stringRange;
}
- (CGRect)boundingRectForCharacterRange:(NSRange)range {
  if (_lines.empty() || range.location >= _text.length) return CGRectZero;
  const NSUInteger reqStart = range.location, reqLen = std::max<NSUInteger>(1u, range.length);
  const NSUInteger reqEnd = (reqLen >= _text.length - reqStart) ? _text.length : (reqStart + reqLen);
  CGRect out = CGRectNull;
  for (const LaidOutLine &entry : _lines) {
    const NSUInteger s = std::max(reqStart, entry.stringRange.location), e = std::min(reqEnd, NSMaxRange(entry.stringRange));
    if (s >= e) continue;
    CGFloat x0 = entry.x, x1 = entry.x + entry.visibleWidth;
    if (entry.line != nullptr) {
      const CFIndex delta = CTLineGetStringRange(entry.line).location - static_cast<CFIndex>(entry.stringRange.location);
      const CGFloat o0 = CTLineGetOffsetForStringIndex(entry.line, static_cast<CFIndex>(s) + delta, nullptr);
      const CGFloat o1 = CTLineGetOffsetForStringIndex(entry.line, static_cast<CFIndex>(e) + delta, nullptr);
      x0 = entry.x + std::min(o0, o1); x1 = entry.x + std::max(o0, o1);
    }
    const CGRect seg = CGRectMake(x0, entry.top, std::max<CGFloat>(1.0, x1 - x0), entry.height);
    out = CGRectIsNull(out) ? seg : CGRectUnion(out, seg);
  }
  return CGRectIsNull(out) ? CGRectZero : out;
}

- (CGRect)placeholderRectForCharacterIndex:(NSUInteger)index {
  if (_lines.empty() || index >= _text.length) return CGRectNull;
  for (const LaidOutLine &entry : _lines) {
    if (index < entry.stringRange.location || index >= NSMaxRange(entry.stringRange) || !entry.line) continue;
    const CFIndex ci = static_cast<CFIndex>(index) + CTLineGetStringRange(entry.line).location - static_cast<CFIndex>(entry.stringRange.location);
    CFArrayRef runs = CTLineGetGlyphRuns(entry.line);
    for (CFIndex ri = 0, rc = runs ? CFArrayGetCount(runs) : 0; ri < rc; ++ri) {
      CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, ri);
      const CFIndex gc = CTRunGetGlyphCount(run);
      const CFRange rr = CTRunGetStringRange(run);
      if (gc <= 0 || ci < rr.location || ci >= rr.location + rr.length) continue;
      std::vector<CFIndex> idxBuf; const CFIndex *idx = CTRunGetStringIndicesPtr(run);
      if (!idx) { idxBuf.resize((size_t)gc); CTRunGetStringIndices(run, CFRangeMake(0, gc), idxBuf.data()); idx = idxBuf.data(); }
      for (CFIndex gi = 0; gi < gc; ++gi) {
        if (idx[gi] != ci) continue;
        CGPoint pos{}; CGSize adv{}; CGFloat asc = entry.height, desc = 0.0;
        CTRunGetPositions(run, CFRangeMake(gi, 1), &pos); CTRunGetAdvances(run, CFRangeMake(gi, 1), &adv);
        CTRunGetTypographicBounds(run, CFRangeMake(gi, 1), &asc, &desc, nullptr);
        return CGRectMake(entry.x + pos.x, entry.baselineY - asc, std::max<CGFloat>(0.0, adv.width), std::max<CGFloat>(0.0, asc + desc));
      }
    }
  }
  return CGRectNull;
}

@end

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
