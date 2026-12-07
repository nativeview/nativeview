#import <nv/apple/text_layout.h>

#import <os/lock.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <list>
#include <mutex>
#include <unordered_map>

namespace {

constexpr size_t kMaxCachedLayouts = 256u;
constexpr NSUInteger kMaxCachedTextLen = 2048u;

/// The fixed line height of `para` (`minimumLineHeight == maximumLineHeight`), or `0` (auto).
CGFloat fixed_line_height(NSParagraphStyle *para) {
  return para != nil && para.maximumLineHeight > 0.0 && para.minimumLineHeight == para.maximumLineHeight
             ? para.maximumLineHeight
             : 0.0;
}

bool is_left_anchored_text(NSAttributedString *text) {
  if (text.length == 0u) return true;
  __block bool ok = true;
  [text enumerateAttribute:NSParagraphStyleAttributeName
                   inRange:NSMakeRange(0u, text.length)
                   options:0
                usingBlock:^(NSParagraphStyle *ps, NSRange, BOOL *stop) {
                  if (ps == nil) return;
                  if (ps.baseWritingDirection == NSWritingDirectionRightToLeft ||
                      (ps.alignment != NSTextAlignmentLeft && ps.alignment != NSTextAlignmentNatural)) {
                    ok = false;
                    *stop = YES;
                  }
                }];
  return ok;
}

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
    h ^= h >> 33u;
    h *= 0xFF51AFD7ED558CCDULL;
    h ^= h >> 33u;
    return static_cast<size_t>(h);
  }
};

struct LayoutCacheEntry {
  LayoutCacheKey key;
  NvAppleTextLayout *layout;
  bool left_anchored;
};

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
      // Tight-fit handoff: a left-anchored layout measured at a >= width (including CGFLOAT_MAX)
      // whose laid-out ink already fits inside `width` draws identically without re-shaping.
      if (tightFit == lru.end() && width < CGFLOAT_MAX && it->second->left_anchored &&
          cand.width >= width - 0.5 && std::ceil(cand.size.width) <= width + 0.5 &&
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
      const LayoutCacheKey victim = lru.back().key;
      auto vr = index.equal_range(victim);
      for (auto it = vr.first; it != vr.second; ++it) {
        if (it->second == std::prev(lru.end())) {
          index.erase(it);
          break;
        }
      }
      lru.pop_back();
    }
    lru.push_front(LayoutCacheEntry{k, layout, left_anchored});
    index.emplace(k, lru.begin());
  }
};

SharedLayoutCache &shared_cache() {
  static auto *cache = new SharedLayoutCache();
  return *cache;
}

}  // namespace

namespace nv::apple {

void configure_css_text_container(NSTextContainer *container, uint32_t max_lines) {
  container.lineFragmentPadding = 0.0;
  container.maximumNumberOfLines = static_cast<NSUInteger>(max_lines);
  // Truncation applies to the last line only; without a cap, lines wrap as their paragraph says.
  container.lineBreakMode = max_lines > 0u ? NSLineBreakByTruncatingTail : NSLineBreakByWordWrapping;
}

}  // namespace nv::apple

@implementation NvAppleTextLayout {
  NSTextStorage *_storage;  // owns `_layout`, which only references it weakly
  NSLayoutManager *_layout;
  NSTextContainer *_container;
  NvCssLineBaselines *_baselines;  // `_layout`'s (weak) delegate
  CGSize _cachedSize;
  os_unfair_lock _drawLock;
}

+ (NvAppleTextLayout *)cachedLayoutForText:(NSAttributedString *)text
                                     width:(CGFloat)width
                                  maxLines:(uint32_t)maxLines {
  if (text == nil || text.length == 0u || text.length > kMaxCachedTextLen) {
    return [[NvAppleTextLayout alloc] initWithText:(text ?: [[NSAttributedString alloc] init])
                                             width:width
                                          maxLines:maxLines];
  }
  const LayoutCacheKey key{
      static_cast<uint64_t>(text.string.hash),
      maxLines,
      text.length,
  };
  SharedLayoutCache &cache = shared_cache();
  const uint64_t genBefore = cache.generation.load(std::memory_order_acquire);
  {
    std::lock_guard<std::mutex> lock(cache.mu);
    if (NvAppleTextLayout *hit = cache.find_locked(key, text, width, maxLines)) {
      return hit;
    }
    ++cache.misses;
  }
  NvAppleTextLayout *built = [[NvAppleTextLayout alloc] initWithText:text width:width maxLines:maxLines];
  const bool leftAnchored = is_left_anchored_text(text);
  std::lock_guard<std::mutex> lock(cache.mu);
  if (cache.generation.load(std::memory_order_acquire) == genBefore) {
    cache.insert_locked(key, built, leftAnchored);
  }
  return built;
}

+ (NvAppleTextLayout *)uncachedLayoutForText:(NSAttributedString *)text
                                       width:(CGFloat)width
                                    maxLines:(uint32_t)maxLines {
  return [[NvAppleTextLayout alloc] initWithText:(text ?: [[NSAttributedString alloc] init])
                                           width:width
                                        maxLines:maxLines];
}

+ (void)clearSharedCache {
  SharedLayoutCache &cache = shared_cache();
  std::lock_guard<std::mutex> lock(cache.mu);
  cache.lru.clear();
  cache.index.clear();
  cache.generation.fetch_add(1u, std::memory_order_acq_rel);
}

+ (uint64_t)cacheGeneration {
  return shared_cache().generation.load(std::memory_order_acquire);
}

+ (void)getCacheStatsHits:(uint64_t *)hits misses:(uint64_t *)misses entries:(NSUInteger *)entries {
  SharedLayoutCache &cache = shared_cache();
  std::lock_guard<std::mutex> lock(cache.mu);
  if (hits != nullptr) *hits = cache.hits;
  if (misses != nullptr) *misses = cache.misses;
  if (entries != nullptr) *entries = cache.lru.size();
}

+ (void)resetCacheStats {
  SharedLayoutCache &cache = shared_cache();
  std::lock_guard<std::mutex> lock(cache.mu);
  cache.hits = 0u;
  cache.misses = 0u;
}

- (instancetype)initWithText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  if ((self = [super init])) {
    _drawLock = OS_UNFAIR_LOCK_INIT;
    _text = [text copy];
    _width = width;
    _maxLines = maxLines;
    _storage = [[NSTextStorage alloc] initWithAttributedString:_text];
    _layout = [[NSLayoutManager alloc] init];
    _baselines = [[NvCssLineBaselines alloc] init];
    _layout.delegate = _baselines;
    _container = [[NSTextContainer alloc] initWithSize:CGSizeMake(width, CGFLOAT_MAX)];
    nv::apple::configure_css_text_container(_container, maxLines);
    [_layout addTextContainer:_container];
    [_storage addLayoutManager:_layout];
    [_layout ensureLayoutForTextContainer:_container];
    _cachedSize = [_layout usedRectForTextContainer:_container].size;
  }
  return self;
}

- (CGSize)size {
  return _cachedSize;
}

- (BOOL)isLayoutOfText:(NSAttributedString *)text width:(CGFloat)width maxLines:(uint32_t)maxLines {
  return width == _width && maxLines == _maxLines && (text == _text || [text isEqualToAttributedString:_text]);
}

- (void)drawAtPoint:(CGPoint)origin {
  os_unfair_lock_lock(&_drawLock);
  const NSRange glyphs = [_layout glyphRangeForTextContainer:_container];
  [_layout drawBackgroundForGlyphRange:glyphs atPoint:origin];
  [_layout drawGlyphsForGlyphRange:glyphs atPoint:origin];
  os_unfair_lock_unlock(&_drawLock);
}

- (NSUInteger)characterIndexAtPoint:(CGPoint)point {
  os_unfair_lock_lock(&_drawLock);
  const NSRange laidOut = [_layout glyphRangeForTextContainer:_container];
  if (laidOut.length == 0u) {
    os_unfair_lock_unlock(&_drawLock);
    return NSNotFound;
  }
  const NSUInteger glyph = [_layout glyphIndexForPoint:point inTextContainer:_container fractionOfDistanceThroughGlyph:nullptr];
  if (!NSLocationInRange(glyph, laidOut)) {
    os_unfair_lock_unlock(&_drawLock);
    return NSNotFound;
  }
  const CGRect box = [_layout boundingRectForGlyphRange:NSMakeRange(glyph, 1u) inTextContainer:_container];
  if (point.x < CGRectGetMinX(box) || point.x >= CGRectGetMaxX(box)) {
    os_unfair_lock_unlock(&_drawLock);
    return NSNotFound;
  }
  const NSUInteger index = [_layout characterIndexForGlyphAtIndex:glyph];
  if (index >= _storage.length) {
    os_unfair_lock_unlock(&_drawLock);
    return NSNotFound;
  }
  const unichar ch = [_storage.string characterAtIndex:index];
  if ([NSCharacterSet.whitespaceAndNewlineCharacterSet characterIsMember:ch]) {
    os_unfair_lock_unlock(&_drawLock);
    return NSNotFound;
  }
  NvPlatformFont *font = [_storage attribute:NSFontAttributeName atIndex:index effectiveRange:nullptr];
  if (font == nil) {
    os_unfair_lock_unlock(&_drawLock);
    return NSNotFound;
  }
  const CGRect line = [_layout lineFragmentRectForGlyphAtIndex:glyph effectiveRange:nullptr];
  const CGFloat baseline = CGRectGetMinY(line) + [_layout locationForGlyphAtIndex:glyph].y;
  const NSUInteger result =
      (point.y < baseline - font.ascender || point.y >= baseline - font.descender) ? NSNotFound : index;
  os_unfair_lock_unlock(&_drawLock);
  return result;
}

@end

@implementation NvCssLineBaselines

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
                    usingBlock:^(NvPlatformFont *font, NSRange, BOOL *) {
                      if (font == nil) return;
                      const CGFloat content = font.ascender - font.descender;
                      baseline = std::max(baseline, (height - content) * 0.5 + font.ascender);
                    }];
  if (baseline <= 0.0) return NO;
  *baselineOffset = baseline;
  return YES;
}

@end
