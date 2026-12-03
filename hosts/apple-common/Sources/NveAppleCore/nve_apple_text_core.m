#import "nve_apple_text_core.h"

#if __has_include(<nve/generated/nve_abi.generated.h>)
#include <nve/generated/nve_abi.generated.h>
#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/generated/nve_tables.generated.h>
#else
#include "../../../../packages/core/host-cxx/include/nve/generated/nve_abi.generated.h"
#include "../../../../packages/core/host-cxx/include/nve/generated/nve_runtime_abi.generated.h"
#include "../../../../packages/core/host-cxx/include/nve/generated/nve_tables.generated.h"
#endif

#include <ctype.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nve_apple_text_core.m requires ARC (-fobjc-arc)"
#endif

_Static_assert(sizeof(NveAppleStrSlice) == sizeof(NveStrSlice), "NveAppleStrSlice size");
_Static_assert(sizeof(NveAppleTextRun) == sizeof(NveTextRun), "NveAppleTextRun size");
_Static_assert(offsetof(NveAppleTextRun, run_flags) == offsetof(NveTextRun, run_flags), "run_flags offset");
_Static_assert(sizeof(NveAppleTextParagraph) == sizeof(NveTextParagraphView), "NveAppleTextParagraph size");
_Static_assert(offsetof(NveAppleTextParagraph, runs) == offsetof(NveTextParagraphView, runs), "runs offset");

#define NVE_HAS_NS_UI (TARGET_OS_OSX || ((TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH))
enum { kNveMaxFontCache = 256u };
typedef enum { G_NONE = 0, G_SERIF, G_SANS, G_MONO, G_CURSIVE, G_FANTASY, G_SYS } NveGenericFam;

static bool nve_ieq(const char *a, size_t n, const char *b) {
  if (n != strlen(b)) return false;
  for (size_t i = 0; i < n; ++i) if (tolower((unsigned char)a[i]) != tolower((unsigned char)b[i])) return false;
  return true;
}

static NveGenericFam nve_generic_fam(const char *s, size_t n) {
  if (nve_ieq(s, n, "serif") || nve_ieq(s, n, "ui-serif")) return G_SERIF;
  if (nve_ieq(s, n, "sans-serif") || nve_ieq(s, n, "ui-sans-serif")) return G_SANS;
  if (nve_ieq(s, n, "monospace") || nve_ieq(s, n, "ui-monospace")) return G_MONO;
  if (nve_ieq(s, n, "cursive")) return G_CURSIVE;
  if (nve_ieq(s, n, "fantasy")) return G_FANTASY;
  return nve_ieq(s, n, "system-ui") ? G_SYS : G_NONE;
}

void nve_apple_text_for_each_font_family(const char *list, size_t len, NveAppleFontFamilyVisitFn visit, void *ctx) {
  if (!list || len == 0u) return;
  for (size_t i = 0u; i < len;) {
    while (i < len && (list[i] == ' ' || list[i] == '\t')) ++i;
    if (i == len) return;
    const char *name = NULL; size_t nlen = 0u; bool quoted = false;
    if (list[i] == '"' || list[i] == '\'') {
      const char *cl = memchr(list + i + 1u, list[i], len - (i + 1u));
      const size_t end = cl ? (size_t)(cl - list) : len;
      name = list + i + 1u; nlen = end - (i + 1u); quoted = true; i = end;
    }
    const char *cm = memchr(list + i, ',', len - i);
    const size_t cp = cm ? (size_t)(cm - list) : len;
    if (!quoted) {
      name = list + i; nlen = cp - i;
      while (nlen > 0u && (name[nlen - 1u] == ' ' || name[nlen - 1u] == '\t')) --nlen;
    }
    i = cm ? (cp + 1u) : len;
    if (nlen > 0u && !visit(name, nlen, quoted, ctx)) return;
  }
}

CGFloat nve_apple_text_weight_trait(uint16_t w) {
  if (w < 150u) return -0.8; if (w < 250u) return -0.6; if (w < 350u) return -0.4;
  if (w < 450u) return 0.0; if (w < 550u) return 0.23; if (w < 650u) return 0.3;
  if (w < 750u) return 0.4; return w < 850u ? 0.56 : 0.62;
}

NveAppleTextWrap nve_apple_text_wrap_resolve(uint8_t ws, uint8_t wb, uint8_t ow) {
  if (ws == NVE_WHITE_SPACE_NO_WRAP || ws == NVE_WHITE_SPACE_PRE) return NVE_APPLE_TEXT_WRAP_NONE;
  if (wb == NVE_WORD_BREAK_BREAK_ALL) return NVE_APPLE_TEXT_WRAP_BREAK_ALL;
  if (wb == NVE_WORD_BREAK_BREAK_WORD || ow == NVE_OVERFLOW_WRAP_ANYWHERE) return NVE_APPLE_TEXT_WRAP_ANYWHERE;
  return ow == NVE_OVERFLOW_WRAP_BREAK_WORD ? NVE_APPLE_TEXT_WRAP_BREAK_WORD : NVE_APPLE_TEXT_WRAP_WORD;
}
NveAppleTextWrap nve_apple_text_wrap_min_content(NveAppleTextWrap w) {
  return w == NVE_APPLE_TEXT_WRAP_BREAK_WORD ? NVE_APPLE_TEXT_WRAP_WORD : w;
}
CGFloat nve_apple_text_line_height_points(uint8_t unit, float val, CGFloat fs) {
  if (!isfinite(val) || val <= 0.0f) return 0.0;
  if (unit == NVE_LINE_HEIGHT_POINTS) return (CGFloat)val;
  return unit == NVE_LINE_HEIGHT_PERCENT ? ((CGFloat)val / 100.0) * fs : 0.0;
}
CGFloat nve_apple_text_align_fraction(uint32_t align, uint8_t dir) {
  const bool rtl = (dir == NVE_BASE_DIR_RTL);
  if (align == NVE_TEXT_ALIGN_CENTER) return 0.5;
  if (align == NVE_TEXT_ALIGN_LEFT) return 0.0;
  if (align == NVE_TEXT_ALIGN_RIGHT) return 1.0;
  return align == NVE_TEXT_ALIGN_END ? (rtl ? 0.0 : 1.0) : (rtl ? 1.0 : 0.0);
}

static CTFontRef _Nullable nve_apply_italic(CTFontRef _Nullable f, CGFloat pt, bool italic) {
  if (!italic || !f || (CTFontGetSymbolicTraits(f) & kCTFontTraitItalic) != 0) return f;
  CTFontRef c = CTFontCreateCopyWithSymbolicTraits(f, pt, NULL, kCTFontTraitItalic, kCTFontTraitItalic);
  if (c) { CFRelease(f); return c; }
#if TARGET_OS_OSX
  NSFont *conv = [[NSFontManager sharedFontManager] convertFont:(__bridge NSFont *)f toHaveTrait:NSItalicFontMask];
  if (conv) { CFRelease(f); return (__bridge_retained CTFontRef)conv; }
#endif
  return f;
}

static CTFontRef _Nullable nve_finish_font(CTFontRef _Nullable f, CGFloat pt, uint16_t weight, bool italic) {
  if (f && weight >= 600u && !(CTFontGetSymbolicTraits(f) & kCTFontTraitBold)) {
    CTFontRef b = CTFontCreateCopyWithSymbolicTraits(f, pt, NULL, kCTFontTraitBold, kCTFontTraitBold);
    if (b) { CFRelease(f); f = b; }
  }
  return nve_apply_italic(f, pt, italic);
}

static CTFontRef _Nullable nve_sys_font(CGFloat pt, uint16_t weight, CGFloat w, bool italic) {
#if TARGET_OS_OSX
  (void)weight;
  return nve_apply_italic((__bridge_retained CTFontRef)[NSFont systemFontOfSize:pt weight:w], pt, italic);
#elif NVE_HAS_NS_UI
  (void)weight;
  return nve_apply_italic((__bridge_retained CTFontRef)[UIFont systemFontOfSize:pt weight:w], pt, italic);
#else
  CTFontRef sys = CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, pt, NULL);
  if (!sys) return NULL;
  NSMutableDictionary *t = [NSMutableDictionary dictionaryWithObject:@(w) forKey:(__bridge NSString *)kCTFontWeightTrait];
  CTFontSymbolicTraits sym = (weight >= 600u ? kCTFontTraitBold : 0) | (italic ? kCTFontTraitItalic : 0);
  if (sym) t[(__bridge NSString *)kCTFontSymbolicTrait] = @(sym);
  CTFontDescriptorRef bd = CTFontCopyFontDescriptor(sys); CFRelease(sys);
  CTFontDescriptorRef d = CTFontDescriptorCreateCopyWithAttributes(bd, (__bridge CFDictionaryRef)@{(__bridge NSString *)kCTFontTraitsAttribute : t});
  CFRelease(bd);
  CTFontRef f = CTFontCreateWithFontDescriptor(d, pt, NULL); CFRelease(d);
  return nve_finish_font(f, pt, weight, italic);
#endif
}

static CTFontRef _Nullable nve_named_font(const char *name, size_t len, CGFloat pt, uint16_t weight, CGFloat w, bool italic) {
  NSString *ns = [[NSString alloc] initWithBytes:name length:len encoding:NSUTF8StringEncoding];
  if (ns.length == 0) return NULL;
  NSMutableDictionary *t = [NSMutableDictionary dictionaryWithObject:@(w) forKey:(__bridge NSString *)kCTFontWeightTrait];
  CTFontSymbolicTraits sym = (weight >= 600u ? kCTFontTraitBold : 0) | (italic ? kCTFontTraitItalic : 0);
  if (sym) t[(__bridge NSString *)kCTFontSymbolicTrait] = @(sym);
  CTFontDescriptorRef bd = CTFontDescriptorCreateWithAttributes((__bridge CFDictionaryRef)@{
      (__bridge NSString *)kCTFontFamilyNameAttribute : ns, (__bridge NSString *)kCTFontTraitsAttribute : t});
  if (!bd) return NULL;
  CTFontDescriptorRef m = CTFontDescriptorCreateMatchingFontDescriptor(
      bd, (__bridge CFSetRef)[NSSet setWithObject:(__bridge NSString *)kCTFontFamilyNameAttribute]);
  CFRelease(bd);
  if (!m) return NULL;
  CTFontRef f = CTFontCreateWithFontDescriptor(m, pt, NULL); CFRelease(m);
  return nve_finish_font(f, pt, weight, italic);
}

static CTFontRef _Nullable nve_generic_font(NveGenericFam g, CGFloat pt, uint16_t wt, CGFloat w, bool it) {
  if (g == G_SYS || g == G_SANS) return nve_sys_font(pt, wt, w, it);
  if (g == G_MONO) {
#if TARGET_OS_OSX
    NSFont *m = [NSFont monospacedSystemFontOfSize:pt weight:w];
    if (m) return nve_apply_italic((__bridge_retained CTFontRef)m, pt, it);
#elif NVE_HAS_NS_UI
    UIFont *m = [UIFont monospacedSystemFontOfSize:pt weight:w];
    if (m) return nve_apply_italic((__bridge_retained CTFontRef)m, pt, it);
#endif
    return nve_named_font("Menlo", 5u, pt, wt, w, it) ?: nve_named_font("Courier New", 11u, pt, wt, w, it);
  }
  if (g == G_SERIF) {
#if TARGET_OS_OSX
    NSFontDescriptor *d = [[NSFont systemFontOfSize:pt weight:w].fontDescriptor fontDescriptorWithDesign:NSFontDescriptorSystemDesignSerif];
    NSFont *s = d ? [NSFont fontWithDescriptor:d size:pt] : nil;
    if (s) return nve_apply_italic((__bridge_retained CTFontRef)s, pt, it);
#elif NVE_HAS_NS_UI
    UIFontDescriptor *d = [[UIFont systemFontOfSize:pt weight:w].fontDescriptor fontDescriptorWithDesign:UIFontDescriptorSystemDesignSerif];
    UIFont *s = d ? [UIFont fontWithDescriptor:d size:pt] : nil;
    if (s) return nve_apply_italic((__bridge_retained CTFontRef)s, pt, it);
#endif
    return nve_named_font("Georgia", 7u, pt, wt, w, it) ?: nve_named_font("Times New Roman", 15u, pt, wt, w, it);
  }
  if (g == G_CURSIVE) {
    CTFontRef f = nve_named_font("Snell Roundhand", 15u, pt, wt, w, it);
    return f ?: (nve_named_font("Bradley Hand", 12u, pt, wt, w, it) ?: nve_named_font("Apple Chancery", 14u, pt, wt, w, it));
  }
  return g == G_FANTASY ? nve_named_font("Papyrus", 7u, pt, wt, w, it) : NULL;
}

typedef struct { CGFloat pt, w; uint16_t wt; bool it; CTFontRef res; } NveFontCtx;
static bool nve_visit_fam(const char *name, size_t len, bool quoted, void *raw) {
  NveFontCtx *c = (NveFontCtx *)raw;
  NveGenericFam g = quoted ? G_NONE : nve_generic_fam(name, len);
  c->res = g != G_NONE ? nve_generic_font(g, c->pt, c->wt, c->w, c->it) : nve_named_font(name, len, c->pt, c->wt, c->w, c->it);
  return c->res == NULL;
}

CTFontRef nve_apple_text_copy_font(CGFloat size, uint16_t weight, bool italic, const char *fam, size_t flen) {
  if (!isfinite(size) || size <= 0.0) return NULL;
  @autoreleasepool {
    static NSLock *lk; static NSMutableDictionary<NSString *, id> *cache; static dispatch_once_t o;
    dispatch_once(&o, ^{ lk = [[NSLock alloc] init]; cache = [NSMutableDictionary dictionary]; });
    const float fs = (float)size; uint32_t bits = 0u; memcpy(&bits, &fs, sizeof(bits));
    NSString *fstr = (fam && flen > 0u) ? [[NSString alloc] initWithBytes:fam length:flen encoding:NSUTF8StringEncoding] : @"";
    NSString *key = [NSString stringWithFormat:@"%u|%u|%d|%@", bits, (unsigned)weight, italic ? 1 : 0, fstr ?: @""];
    [lk lock];
    id hit = cache[key];
    if (hit) { CTFontRef out = (__bridge_retained CTFontRef)hit; [lk unlock]; return out; }
    [lk unlock];
    const CGFloat w = nve_apple_text_weight_trait(weight);
    NveFontCtx c = {size, w, weight, italic, NULL};
    if (fam && flen > 0u) nve_apple_text_for_each_font_family(fam, flen, &nve_visit_fam, &c);
    CTFontRef res = c.res ?: nve_sys_font(size, weight, w, italic);
    if (res) { [lk lock]; if (cache.count >= kNveMaxFontCache) [cache removeAllObjects]; cache[key] = (__bridge id)res; [lk unlock]; }
    return res;
  }
}

static CTLineBreakMode nve_ct_lb(uint8_t ws, uint8_t wb, uint8_t ow, bool forMin) {
  const NveAppleTextWrap base = nve_apple_text_wrap_resolve(ws, wb, ow);
  const NveAppleTextWrap w = forMin ? nve_apple_text_wrap_min_content(base) : base;
  if (w == NVE_APPLE_TEXT_WRAP_NONE) return kCTLineBreakByClipping;
  return (w == NVE_APPLE_TEXT_WRAP_BREAK_ALL || (forMin && w == NVE_APPLE_TEXT_WRAP_ANYWHERE)) ? kCTLineBreakByCharWrapping : kCTLineBreakByWordWrapping;
}
static CTTextAlignment nve_ct_align(uint32_t align, uint8_t dir) {
  if (align == NVE_TEXT_ALIGN_CENTER) return kCTTextAlignmentCenter;
  if (align == NVE_TEXT_ALIGN_RIGHT) return kCTTextAlignmentRight;
  if (align == NVE_TEXT_ALIGN_LEFT) return kCTTextAlignmentLeft;
  if (align == NVE_TEXT_ALIGN_END) return dir == NVE_BASE_DIR_RTL ? kCTTextAlignmentLeft : kCTTextAlignmentRight;
  return align == NVE_TEXT_ALIGN_JUSTIFY ? kCTTextAlignmentJustified : kCTTextAlignmentNatural;
}
static CTWritingDirection nve_ct_dir(uint8_t dir) {
  return dir == NVE_BASE_DIR_LTR ? kCTWritingDirectionLeftToRight : (dir == NVE_BASE_DIR_RTL ? kCTWritingDirectionRightToLeft : kCTWritingDirectionNatural);
}

CTParagraphStyleRef nve_apple_text_create_paragraph_style(const NveAppleTextSpec *s, bool forMin) {
  CTLineBreakMode lb = nve_ct_lb(s->white_space, s->word_break, s->overflow_wrap, forMin);
  CTTextAlignment al = nve_ct_align(s->text_align, s->base_direction);
  CTWritingDirection dir = nve_ct_dir(s->base_direction);
  CGFloat lh = nve_apple_text_line_height_points(s->line_height_unit, s->line_height, s->font_size);
  CTParagraphStyleSetting st[5] = {
    {kCTParagraphStyleSpecifierLineBreakMode, sizeof(lb), &lb}, {kCTParagraphStyleSpecifierAlignment, sizeof(al), &al},
    {kCTParagraphStyleSpecifierBaseWritingDirection, sizeof(dir), &dir},
    {kCTParagraphStyleSpecifierMinimumLineHeight, sizeof(lh), &lh}, {kCTParagraphStyleSpecifierMaximumLineHeight, sizeof(lh), &lh},
  };
  return CTParagraphStyleCreate(st, lh > 0.0 ? 5u : 3u);
}

CFAttributedStringRef nve_apple_text_create_attributed_string(
    const char *text, size_t len, const NveAppleTextSpec *s, CGColorRef color, bool forMin, CTFontRef *outFont) {
  if (outFont) *outFont = NULL;
  if (!text) return NULL;
  @autoreleasepool {
    CTFontRef font = nve_apple_text_copy_font(s->font_size, s->font_weight, s->italic, s->font_family, s->font_family_len);
    if (!font) return NULL;
    CTParagraphStyleRef ps = nve_apple_text_create_paragraph_style(s, forMin);
    NSMutableDictionary *a = [NSMutableDictionary dictionaryWithCapacity:5u];
    a[(__bridge NSString *)kCTFontAttributeName] = (__bridge id)font;
    a[(__bridge NSString *)kCTParagraphStyleAttributeName] = (__bridge id)ps;
    CFRelease(ps);
    if (isfinite(s->letter_spacing) && s->letter_spacing != 0.0) a[(__bridge NSString *)kCTKernAttributeName] = @(s->letter_spacing);
    if (color) a[(__bridge NSString *)kCTForegroundColorAttributeName] = (__bridge id)color;
    if (s->text_decoration & NVE_TEXT_DECORATION_UNDERLINE) a[(__bridge NSString *)kCTUnderlineStyleAttributeName] = @(kCTUnderlineStyleSingle);
    NSString *ns = [[NSString alloc] initWithBytes:text length:len encoding:NSUTF8StringEncoding] ?: @"";
    CFAttributedStringRef res = CFAttributedStringCreate(kCFAllocatorDefault, (__bridge CFStringRef)ns, (__bridge CFDictionaryRef)a);
    if (outFont) *outFont = font; else CFRelease(font);
    return res;
  }
}

#if NVE_HAS_NS_UI
static id nve_ui_color(uint32_t rgba) {
  const CGFloat r = ((rgba >> 0u) & 0xFFu) / 255.0, g = ((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = ((rgba >> 16u) & 0xFFu) / 255.0, a = ((rgba >> 24u) & 0xFFu) / 255.0;
#if TARGET_OS_OSX
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
#else
  return [UIColor colorWithRed:r green:g blue:b alpha:a];
#endif
}

NSLineBreakMode nve_apple_text_ns_line_break_mode(uint8_t ws, uint8_t wb, uint8_t ow, bool forMin) {
  const CTLineBreakMode lb = nve_ct_lb(ws, wb, ow, forMin);
  return lb == kCTLineBreakByClipping ? NSLineBreakByClipping : (lb == kCTLineBreakByCharWrapping ? NSLineBreakByCharWrapping : NSLineBreakByWordWrapping);
}

static NSMutableParagraphStyle *nve_ns_pstyle(uint32_t align, uint8_t dir, uint8_t ws, uint8_t wb, uint8_t ow, bool forMin, CGFloat lh) {
  NSMutableParagraphStyle *ps = [NSMutableParagraphStyle new];
  ps.lineBreakMode = nve_apple_text_ns_line_break_mode(ws, wb, ow, forMin);
  const CTTextAlignment a = nve_ct_align(align, dir);
  ps.alignment = a == kCTTextAlignmentCenter ? NSTextAlignmentCenter : (a == kCTTextAlignmentRight ? NSTextAlignmentRight : (a == kCTTextAlignmentLeft ? NSTextAlignmentLeft : (a == kCTTextAlignmentJustified ? NSTextAlignmentJustified : NSTextAlignmentNatural)));
  const CTWritingDirection d = nve_ct_dir(dir);
  ps.baseWritingDirection = d == kCTWritingDirectionLeftToRight ? NSWritingDirectionLeftToRight : (d == kCTWritingDirectionRightToLeft ? NSWritingDirectionRightToLeft : NSWritingDirectionNatural);
  if (lh > 0.0) { ps.minimumLineHeight = lh; ps.maximumLineHeight = lh; }
  return ps;
}

NSDictionary<NSAttributedStringKey, id> *nve_apple_text_ns_attributes(const NveAppleTextSpec *s, uint32_t rgba, bool includeColor, bool forMin) {
  const CGFloat fs = (isfinite(s->font_size) && s->font_size > 0.0) ? s->font_size : 16.0;
  CTFontRef f = nve_apple_text_copy_font(fs, s->font_weight, s->italic, s->font_family, s->font_family_len);
  const CGFloat lh = nve_apple_text_line_height_points(s->line_height_unit, s->line_height, fs);
  NSMutableDictionary<NSAttributedStringKey, id> *a = [NSMutableDictionary dictionaryWithCapacity:6u];
  if (f) { a[NSFontAttributeName] = (__bridge_transfer id)f; }
  a[NSParagraphStyleAttributeName] = nve_ns_pstyle(s->text_align, s->base_direction, s->white_space, s->word_break, s->overflow_wrap, forMin, lh);
  if (isfinite(s->letter_spacing) && s->letter_spacing != 0.0) a[NSKernAttributeName] = @(s->letter_spacing);
  if (s->text_decoration & NVE_TEXT_DECORATION_UNDERLINE) a[NSUnderlineStyleAttributeName] = @(NSUnderlineStyleSingle);
  if (s->text_decoration & NVE_TEXT_DECORATION_LINE_THROUGH) a[NSStrikethroughStyleAttributeName] = @(NSUnderlineStyleSingle);
  if (includeColor) a[NSForegroundColorAttributeName] = nve_ui_color(rgba);
  return a;
}

NSMutableAttributedString *nve_apple_text_ns_paragraph(
    const NveAppleTextParagraph *p, bool forMin, bool paint, NveAppleRunUtf16Range *outRanges, size_t *ioCount) {
  const size_t cap = (outRanges && ioCount) ? *ioCount : 0u;
  size_t written = 0u;
  NSMutableAttributedString *out = [[NSMutableAttributedString alloc] init];
  if (!p || !p->text.ptr || p->text.len == 0u) { if (ioCount) *ioCount = 0u; return out; }
  NSMutableParagraphStyle *basePs = nve_ns_pstyle(p->text_align, p->base_direction, p->white_space, p->word_break, p->overflow_wrap, forMin, 0.0);
  if (p->run_count > 0u && p->runs != NULL) {
    for (uint32_t i = 0u; i < p->run_count; ++i) {
      const NveAppleTextRun *r = &p->runs[i];
      if (r->text_len == 0u || (size_t)r->text_off + r->text_len > p->text.len) continue;
      NSString *piece = [[NSString alloc] initWithBytes:p->text.ptr + r->text_off length:r->text_len encoding:NSUTF8StringEncoding];
      if (piece.length == 0u) continue;
      const char *fam = (p->font_families_slab.ptr && r->font_family_len > 0u && (size_t)r->font_family_off + r->font_family_len <= p->font_families_slab.len)
                            ? (const char *)(p->font_families_slab.ptr + r->font_family_off) : NULL;
      const CGFloat fs = (r->font_size > 0.0f && isfinite(r->font_size)) ? (CGFloat)r->font_size : 16.0;
      const CGFloat lh = nve_apple_text_line_height_points(r->line_height_unit, r->line_height, fs);
      NSMutableParagraphStyle *ps = basePs;
      if (lh > 0.0) { ps = [basePs mutableCopy]; ps.minimumLineHeight = lh; ps.maximumLineHeight = lh; }
      CTFontRef f = nve_apple_text_copy_font(fs, r->font_weight, r->font_style != NVE_FONT_STYLE_NORMAL, fam, fam ? r->font_family_len : 0u);
      NSMutableDictionary<NSAttributedStringKey, id> *a = [NSMutableDictionary dictionaryWithCapacity:7u];
      if (f) a[NSFontAttributeName] = (__bridge_transfer id)f;
      a[NSParagraphStyleAttributeName] = ps;
      if (r->letter_spacing != 0.0f && isfinite(r->letter_spacing)) a[NSKernAttributeName] = @(r->letter_spacing);
      const bool hidden = (r->run_flags & NVE_TEXT_RUN_FLAG_HIDDEN) != 0u;
      if (paint) {
        a[NSForegroundColorAttributeName] = nve_ui_color(hidden ? 0u : r->color);
        if (!hidden && (r->background >> 24u) != 0u) a[NSBackgroundColorAttributeName] = nve_ui_color(r->background);
        if (r->text_decoration & NVE_TEXT_DECORATION_UNDERLINE) a[NSUnderlineStyleAttributeName] = @(NSUnderlineStyleSingle);
        if (r->text_decoration & NVE_TEXT_DECORATION_LINE_THROUGH) a[NSStrikethroughStyleAttributeName] = @(NSUnderlineStyleSingle);
      }
      const NSUInteger u0 = out.length;
      [out appendAttributedString:[[NSAttributedString alloc] initWithString:piece attributes:a]];
      if (outRanges && written < cap) outRanges[written++] = (NveAppleRunUtf16Range){u0, out.length, r->node_id, hidden};
    }
  } else {
    NSString *str = [[NSString alloc] initWithBytes:p->text.ptr length:p->text.len encoding:NSUTF8StringEncoding];
    if (str) {
      CTFontRef f = nve_apple_text_copy_font(16.0, 400u, false, NULL, 0u);
      NSMutableDictionary<NSAttributedStringKey, id> *a = [NSMutableDictionary dictionaryWithObject:basePs forKey:NSParagraphStyleAttributeName];
      if (f) a[NSFontAttributeName] = (__bridge_transfer id)f;
      [out appendAttributedString:[[NSAttributedString alloc] initWithString:str attributes:a]];
    }
  }
  if (ioCount) *ioCount = written;
  return out;
}
#endif

CGFloat nve_apple_text_min_content_width(
    NSAttributedString *attr, NveAppleTextWrap probe, BOOL singleRun, CGFloat (^measure)(NSAttributedString *)) {
  NSString *str = attr.string; const NSUInteger total = str.length;
  if (!total) return CGFLOAT_MAX;
  __block CGFloat widest = 0.0; NSMutableSet<NSString *> *seen = singleRun ? [NSMutableSet new] : nil;
  if (probe == NVE_APPLE_TEXT_WRAP_ANYWHERE || probe == NVE_APPLE_TEXT_WRAP_BREAK_ALL) {
    NSCharacterSet *nonWs = NSCharacterSet.whitespaceAndNewlineCharacterSet.invertedSet;
    [str enumerateSubstringsInRange:NSMakeRange(0u, total) options:NSStringEnumerationByComposedCharacterSequences
                         usingBlock:^(NSString *cl, NSRange r, __unused NSRange e, __unused BOOL *s) {
                           if (!cl.length || [cl rangeOfCharacterFromSet:nonWs].location == NSNotFound || (seen && [seen containsObject:cl])) return;
                           if (seen) [seen addObject:cl];
                           const CGFloat w = measure([attr attributedSubstringFromRange:r]); if (w > widest) widest = w;
                         }];
  } else {
    NSCharacterSet *ws = NSCharacterSet.whitespaceAndNewlineCharacterSet;
    for (NSUInteger pos = 0u; pos < total;) {
      const NSRange f = [str rangeOfCharacterFromSet:ws options:0 range:NSMakeRange(pos, total - pos)];
      const NSUInteger end = f.location == NSNotFound ? total : f.location;
      if (end > pos) {
        const NSRange r = NSMakeRange(pos, end - pos); NSString *word = [str substringWithRange:r];
        if (!seen || ![seen containsObject:word]) { if (seen) [seen addObject:word]; const CGFloat w = measure([attr attributedSubstringFromRange:r]); if (w > widest) widest = w; }
      }
      pos = f.location == NSNotFound ? total : NSMaxRange(f);
    }
  }
  return widest > 0.0 ? widest : CGFLOAT_MAX;
}

CGSize nve_apple_text_ct_suggest_size(CFAttributedStringRef attr, CGFloat limit, uint32_t maxLines) {
  CTFramesetterRef fs = CTFramesetterCreateWithAttributedString(attr); if (!fs) return CGSizeZero;
  CFRange range = CFRangeMake(0, 0);
  if (maxLines) {
    CGPathRef p = CGPathCreateWithRect(CGRectMake(0.0, 0.0, fmin(limit, 1000000.0), 1000000.0), NULL);
    CTFrameRef fr = CTFramesetterCreateFrame(fs, CFRangeMake(0, 0), p, NULL); CFRelease(p);
    if (fr) {
      CFArrayRef lines = CTFrameGetLines(fr);
      if (CFArrayGetCount(lines) > (CFIndex)maxLines) {
        CFRange lr = CTLineGetStringRange((CTLineRef)CFArrayGetValueAtIndex(lines, (CFIndex)maxLines - 1));
        CFIndex vis = lr.location + lr.length; CFStringRef raw = CFAttributedStringGetString(attr);
        while (vis > 0) { const UniChar ch = CFStringGetCharacterAtIndex(raw, vis - 1); if (ch == 0x0A || ch == 0x0D) --vis; else break; }
        range = CFRangeMake(0, vis > 0 ? vis : 0);
      }
      CFRelease(fr);
    }
  }
  const CGSize sz = CTFramesetterSuggestFrameSizeWithConstraints(fs, range, NULL, CGSizeMake(limit, CGFLOAT_MAX), NULL);
  CFRelease(fs); return CGSizeMake(ceil(sz.width), ceil(sz.height));
}

static CGSize nve_ct_measure_attr(NSAttributedString *attr, NveAppleTextWrap wrap, bool isMin, CGFloat maxW, uint32_t maxLines, BOOL singleRun) {
  if (!attr.length) return CGSizeZero;
  const NveAppleTextWrap probe = isMin ? nve_apple_text_wrap_min_content(wrap) : wrap;
  CGFloat limit = CGFLOAT_MAX;
  if (probe != NVE_APPLE_TEXT_WRAP_NONE) {
    if (isMin) limit = nve_apple_text_min_content_width(attr, probe, singleRun, ^CGFloat(NSAttributedString *sub) { return nve_apple_text_ct_suggest_size((__bridge CFAttributedStringRef)sub, CGFLOAT_MAX, 0u).width; });
    else if (isfinite(maxW) && maxW > 0.0) limit = maxW;
  }
  return nve_apple_text_ct_suggest_size((__bridge CFAttributedStringRef)attr, limit, maxLines);
}

CGSize nve_apple_text_ct_measure_text(const char *text, size_t len, const NveAppleTextSpec *s, CGFloat maxW) {
  if (!text || len == 0u || !isfinite(s->font_size) || s->font_size <= 0.0) return CGSizeZero;
  @autoreleasepool {
    const bool isMin = (maxW == 0.0);
    CFAttributedStringRef attr = nve_apple_text_create_attributed_string(text, len, s, NULL, isMin, NULL);
    if (!attr) return CGSizeZero;
    const CGSize out = nve_ct_measure_attr(
        (__bridge NSAttributedString *)attr, nve_apple_text_wrap_resolve(s->white_space, s->word_break, s->overflow_wrap), isMin, maxW, s->max_lines, YES);
    CFRelease(attr);
    return out;
  }
}

void nve_apple_text_ct_measure_paragraph(const NveAppleTextParagraph *p, float maxW, float *outW, float *outH) {
  *outW = 0.0f; *outH = 0.0f;
  if (!p || !p->text.ptr || p->text.len == 0u) return;
  @autoreleasepool {
    const bool isMin = (maxW == 0.0f);
#if NVE_HAS_NS_UI
    NSMutableAttributedString *attr = nve_apple_text_ns_paragraph(p, isMin, false, NULL, NULL);
#else
    NSMutableAttributedString *attr = [[NSMutableAttributedString alloc] init];
    if (p->run_count > 0u && p->runs) {
      for (uint32_t i = 0u; i < p->run_count; ++i) {
        const NveAppleTextRun *r = &p->runs[i];
        if (r->text_len == 0u || (size_t)r->text_off + r->text_len > p->text.len) continue;
        const char *fam = (p->font_families_slab.ptr && r->font_family_len > 0u && (size_t)r->font_family_off + r->font_family_len <= p->font_families_slab.len)
                              ? (const char *)(p->font_families_slab.ptr + r->font_family_off) : NULL;
        NveAppleTextSpec s = {fam, fam ? r->font_family_len : 0u, (r->font_size > 0.0f && isfinite(r->font_size)) ? (CGFloat)r->font_size : 16.0,
                              isfinite(r->letter_spacing) ? (CGFloat)r->letter_spacing : 0.0, r->font_weight, r->font_style != NVE_FONT_STYLE_NORMAL,
                              r->line_height_unit, p->base_direction, p->white_space, p->word_break, p->overflow_wrap,
                              isfinite(r->line_height) ? r->line_height : 0.0f, p->max_lines, p->text_align, 0u};
        CFAttributedStringRef piece = nve_apple_text_create_attributed_string((const char *)(p->text.ptr + r->text_off), r->text_len, &s, NULL, isMin, NULL);
        if (piece) { [attr appendAttributedString:(__bridge NSAttributedString *)piece]; CFRelease(piece); }
      }
    } else {
      NveAppleTextSpec s = {NULL, 0u, 16.0, 0.0, 400u, false, NVE_LINE_HEIGHT_AUTO, p->base_direction, p->white_space, p->word_break, p->overflow_wrap, 0.0f, p->max_lines, p->text_align, 0u};
      CFAttributedStringRef single = nve_apple_text_create_attributed_string((const char *)p->text.ptr, p->text.len, &s, NULL, isMin, NULL);
      if (single) { [attr appendAttributedString:(__bridge NSAttributedString *)single]; CFRelease(single); }
    }
#endif
    const CGSize sz = nve_ct_measure_attr(
        attr, nve_apple_text_wrap_resolve(p->white_space, p->word_break, p->overflow_wrap), isMin, (CGFloat)maxW, p->max_lines, p->run_count <= 1u);
    *outW = (float)sz.width; *outH = (float)sz.height;
  }
}
