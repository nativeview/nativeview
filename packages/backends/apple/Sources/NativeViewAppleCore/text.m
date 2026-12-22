#import "nv/apple/text_core.h"

#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 0
#if defined(__clang__)
#if defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nv/generated/nv_tables.generated.h>)
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE
#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 1
#endif
#endif
#endif
#if !NV_DETAIL_USE_CLANG_CNVABI_MODULE
#include <nv/generated/nv_tables.generated.h>
#endif
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE

#include <ctype.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "text.m requires ARC (-fobjc-arc)"
#endif

#define NV_HAS_NS_UI (TARGET_OS_OSX || ((TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH))
enum { kNvMaxFontCache = 1024u };
typedef enum { G_NONE = 0, G_SERIF, G_SANS, G_MONO, G_CURSIVE, G_FANTASY, G_SYS } NvGenericFam;

static bool nv_ieq(const char *a, size_t n, const char *b) {
  if (n != strlen(b)) return false;
  for (size_t i = 0; i < n; ++i) if (tolower((unsigned char)a[i]) != tolower((unsigned char)b[i])) return false;
  return true;
}

static NvGenericFam nv_generic_fam(const char *s, size_t n) {
  if (nv_ieq(s, n, "serif") || nv_ieq(s, n, "ui-serif")) return G_SERIF;
  if (nv_ieq(s, n, "sans-serif") || nv_ieq(s, n, "ui-sans-serif")) return G_SANS;
  if (nv_ieq(s, n, "monospace") || nv_ieq(s, n, "ui-monospace")) return G_MONO;
  if (nv_ieq(s, n, "cursive")) return G_CURSIVE;
  if (nv_ieq(s, n, "fantasy")) return G_FANTASY;
  return nv_ieq(s, n, "system-ui") ? G_SYS : G_NONE;
}

void nv_apple_text_for_each_font_family(const char *list, size_t len, NvAppleFontFamilyVisitFn visit, void *ctx) {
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

CGFloat nv_apple_text_weight_trait(uint16_t w) {
  if (w < 150u) return -0.8; if (w < 250u) return -0.6; if (w < 350u) return -0.4;
  if (w < 450u) return 0.0; if (w < 550u) return 0.23; if (w < 650u) return 0.3;
  if (w < 750u) return 0.4; return w < 850u ? 0.56 : 0.62;
}

NvAppleTextWrap nv_apple_text_wrap_resolve(uint8_t ws, uint8_t wb, uint8_t ow) {
  if (ws == NV_WHITE_SPACE_NO_WRAP || ws == NV_WHITE_SPACE_PRE) return NV_APPLE_TEXT_WRAP_NONE;
  if (wb == NV_WORD_BREAK_BREAK_ALL) return NV_APPLE_TEXT_WRAP_BREAK_ALL;
  if (wb == NV_WORD_BREAK_BREAK_WORD || ow == NV_OVERFLOW_WRAP_ANYWHERE) return NV_APPLE_TEXT_WRAP_ANYWHERE;
  return ow == NV_OVERFLOW_WRAP_BREAK_WORD ? NV_APPLE_TEXT_WRAP_BREAK_WORD : NV_APPLE_TEXT_WRAP_WORD;
}
NvAppleTextWrap nv_apple_text_wrap_min_content(NvAppleTextWrap w) {
  return w == NV_APPLE_TEXT_WRAP_BREAK_WORD ? NV_APPLE_TEXT_WRAP_WORD : w;
}
CGFloat nv_apple_text_line_height_points(uint8_t unit, float val, CGFloat fs) {
  if (!isfinite(val) || val <= 0.0f) return 0.0;
  if (unit == NV_LINE_HEIGHT_POINTS) return (CGFloat)val;
  return unit == NV_LINE_HEIGHT_PERCENT ? ((CGFloat)val / 100.0) * fs : 0.0;
}
CGFloat nv_apple_text_align_fraction(uint32_t align, uint8_t dir) {
  const bool rtl = (dir == NV_BASE_DIR_RTL);
  if (align == NV_TEXT_ALIGN_CENTER) return 0.5;
  if (align == NV_TEXT_ALIGN_LEFT) return 0.0;
  if (align == NV_TEXT_ALIGN_RIGHT) return 1.0;
  return align == NV_TEXT_ALIGN_END ? (rtl ? 0.0 : 1.0) : (rtl ? 1.0 : 0.0);
}

static CTFontRef _Nullable nv_apply_italic(CTFontRef _Nullable f, CGFloat pt, bool italic) {
  if (!italic || !f || (CTFontGetSymbolicTraits(f) & kCTFontTraitItalic) != 0) return f;
  CTFontRef c = CTFontCreateCopyWithSymbolicTraits(f, pt, NULL, kCTFontTraitItalic, kCTFontTraitItalic);
  if (c) { CFRelease(f); return c; }
  // Pure thread-safe CoreText oblique fallback (avoids main-thread-only NSFontManager).
  const CGAffineTransform slant = CGAffineTransformMake(1.0, 0.0, 0.21255656, 1.0, 0.0, 0.0);
  CTFontDescriptorRef desc = CTFontCopyFontDescriptor(f);
  CTFontRef oblique = desc ? CTFontCreateCopyWithAttributes(f, pt, &slant, desc) : NULL;
  if (desc) CFRelease(desc);
  if (oblique) { CFRelease(f); return oblique; }
  return f;
}

static CTFontRef _Nullable nv_finish_font(CTFontRef _Nullable f, CGFloat pt, uint16_t weight, bool italic) {
  if (f && weight >= 600u && !(CTFontGetSymbolicTraits(f) & kCTFontTraitBold)) {
    CTFontRef b = CTFontCreateCopyWithSymbolicTraits(f, pt, NULL, kCTFontTraitBold, kCTFontTraitBold);
    if (b) { CFRelease(f); f = b; }
  }
  return nv_apply_italic(f, pt, italic);
}

static CTFontRef _Nullable nv_sys_font(CGFloat pt, uint16_t weight, CGFloat w, bool italic) {
#if TARGET_OS_OSX
  (void)weight;
  return nv_apply_italic((__bridge_retained CTFontRef)[NSFont systemFontOfSize:pt weight:w], pt, italic);
#elif NV_HAS_NS_UI
  (void)weight;
  return nv_apply_italic((__bridge_retained CTFontRef)[UIFont systemFontOfSize:pt weight:w], pt, italic);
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
  return nv_finish_font(f, pt, weight, italic);
#endif
}

static CTFontRef _Nullable nv_named_font(const char *name, size_t len, CGFloat pt, uint16_t weight, CGFloat w, bool italic) {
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
  return nv_finish_font(f, pt, weight, italic);
}

static CTFontRef _Nullable nv_generic_font(NvGenericFam g, CGFloat pt, uint16_t wt, CGFloat w, bool it) {
  if (g == G_SYS || g == G_SANS) return nv_sys_font(pt, wt, w, it);
  if (g == G_MONO) {
#if TARGET_OS_OSX
    NSFont *m = [NSFont monospacedSystemFontOfSize:pt weight:w];
    if (m) return nv_apply_italic((__bridge_retained CTFontRef)m, pt, it);
#elif NV_HAS_NS_UI
    UIFont *m = [UIFont monospacedSystemFontOfSize:pt weight:w];
    if (m) return nv_apply_italic((__bridge_retained CTFontRef)m, pt, it);
#endif
    return nv_named_font("Menlo", 5u, pt, wt, w, it) ?: nv_named_font("Courier New", 11u, pt, wt, w, it);
  }
  if (g == G_SERIF) {
#if TARGET_OS_OSX
    NSFontDescriptor *d = [[NSFont systemFontOfSize:pt weight:w].fontDescriptor fontDescriptorWithDesign:NSFontDescriptorSystemDesignSerif];
    NSFont *s = d ? [NSFont fontWithDescriptor:d size:pt] : nil;
    if (s) return nv_apply_italic((__bridge_retained CTFontRef)s, pt, it);
#elif NV_HAS_NS_UI
    UIFontDescriptor *d = [[UIFont systemFontOfSize:pt weight:w].fontDescriptor fontDescriptorWithDesign:UIFontDescriptorSystemDesignSerif];
    UIFont *s = d ? [UIFont fontWithDescriptor:d size:pt] : nil;
    if (s) return nv_apply_italic((__bridge_retained CTFontRef)s, pt, it);
#endif
    return nv_named_font("Georgia", 7u, pt, wt, w, it) ?: nv_named_font("Times New Roman", 15u, pt, wt, w, it);
  }
  if (g == G_CURSIVE) {
    CTFontRef f = nv_named_font("Snell Roundhand", 15u, pt, wt, w, it);
    return f ?: (nv_named_font("Bradley Hand", 12u, pt, wt, w, it) ?: nv_named_font("Apple Chancery", 14u, pt, wt, w, it));
  }
  return g == G_FANTASY ? nv_named_font("Papyrus", 7u, pt, wt, w, it) : NULL;
}

typedef struct { CGFloat pt, w; uint16_t wt; bool it; CTFontRef res; } NvFontCtx;
static bool nv_visit_fam(const char *name, size_t len, bool quoted, void *raw) {
  NvFontCtx *c = (NvFontCtx *)raw;
  NvGenericFam g = quoted ? G_NONE : nv_generic_fam(name, len);
  c->res = g != G_NONE ? nv_generic_font(g, c->pt, c->wt, c->w, c->it) : nv_named_font(name, len, c->pt, c->wt, c->w, c->it);
  return c->res == NULL;
}

static NSLock *nv_font_cache_lock;
static NSMutableDictionary<NSString *, id> *nv_font_cache;
static NSMutableArray<NSString *> *nv_font_cache_order;
static void nv_ensure_font_cache(void) {
  static dispatch_once_t o;
  dispatch_once(&o, ^{
    nv_font_cache_lock = [[NSLock alloc] init];
    nv_font_cache = [NSMutableDictionary dictionaryWithCapacity:128u];
    nv_font_cache_order = [NSMutableArray arrayWithCapacity:128u];
  });
}

void nv_apple_text_clear_font_cache(void) {
  nv_ensure_font_cache();
  [nv_font_cache_lock lock];
  [nv_font_cache removeAllObjects];
  [nv_font_cache_order removeAllObjects];
  [nv_font_cache_lock unlock];
}

static CGColorSpaceRef nv_wide_color_space(uint8_t space) {
  static CGColorSpaceRef spaces[5];
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    spaces[0] = CGColorSpaceCreateWithName(kCGColorSpaceSRGB) ?: CGColorSpaceCreateDeviceRGB();
    spaces[1] = CGColorSpaceCreateWithName(kCGColorSpaceDisplayP3) ?: CGColorSpaceRetain(spaces[0]);
    spaces[2] = CGColorSpaceCreateWithName(kCGColorSpaceITUR_2020) ?: CGColorSpaceRetain(spaces[1]);
    spaces[3] = CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearSRGB) ?: CGColorSpaceRetain(spaces[0]);
    spaces[4] = CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearDisplayP3) ?: CGColorSpaceRetain(spaces[1]);
  });
  return spaces[space <= 4u ? space : 0u];
}

CGColorRef nv_apple_cgcolor_from_wide(uint8_t space, float r, float g, float b, float a) {
  if (!isfinite(r) || !isfinite(g) || !isfinite(b) || !isfinite(a)) return NULL;
  const CGFloat clampedA = fmin(fmax((CGFloat)a, 0.0), 1.0);
  const CGFloat comps[4] = {(CGFloat)r, (CGFloat)g, (CGFloat)b, clampedA};
  return CGColorCreate(nv_wide_color_space(space), comps);
}

static NSString *nv_tag_string(uint32_t tag) {
  const char chars[4] = {(char)(tag >> 24u), (char)(tag >> 16u), (char)(tag >> 8u), (char)tag};
  return [[NSString alloc] initWithBytes:chars length:4u encoding:NSASCIIStringEncoding] ?: @"";
}

static CTFontRef _Nullable nv_apply_font_settings(CTFontRef _Nullable f, CGFloat size, NvAppleFontSettings fs) {
  if (!f || (fs.axis_count == 0u && fs.feature_count == 0u)) return f;
  NSMutableDictionary *attrs = [NSMutableDictionary dictionaryWithCapacity:2u];
  if (fs.axes && fs.axis_count > 0u) {
    NSMutableDictionary<NSNumber *, NSNumber *> *axes = [NSMutableDictionary dictionaryWithCapacity:fs.axis_count];
    for (size_t i = 0u; i < fs.axis_count; ++i) {
      if (isfinite(fs.axes[i].value)) axes[@(fs.axes[i].tag)] = @(fs.axes[i].value);
    }
    if (axes.count > 0u) attrs[(__bridge NSString *)kCTFontVariationAttribute] = axes;
  }
  if (fs.features && fs.feature_count > 0u) {
    NSMutableArray *features = [NSMutableArray arrayWithCapacity:fs.feature_count];
    for (size_t i = 0u; i < fs.feature_count; ++i) {
      const float v = fs.features[i].value;
      if (!isfinite(v) || v < 0.0f) continue;
      [features addObject:@{
        (__bridge NSString *)kCTFontOpenTypeFeatureTag : nv_tag_string(fs.features[i].tag),
        (__bridge NSString *)kCTFontOpenTypeFeatureValue : @((int)v),
      }];
    }
    if (features.count > 0u) attrs[(__bridge NSString *)kCTFontFeatureSettingsAttribute] = features;
  }
  if (attrs.count == 0u) return f;
  CTFontDescriptorRef bd = CTFontCopyFontDescriptor(f);
  if (!bd) return f;
  CTFontDescriptorRef vd = CTFontDescriptorCreateCopyWithAttributes(bd, (__bridge CFDictionaryRef)attrs);
  CFRelease(bd);
  if (!vd) return f;
  CTFontRef varied = CTFontCreateCopyWithAttributes(f, size, NULL, vd);
  CFRelease(vd);
  if (varied) { CFRelease(f); return varied; }
  return f;
}

static void nv_append_settings_key(NSMutableString *key, char kind, const NvFontSetting *s, size_t n) {
  for (size_t i = 0u; s && i < n; ++i) {
    uint32_t vbits = 0u;
    const float v = s[i].value == 0.0f ? 0.0f : s[i].value;
    memcpy(&vbits, &v, sizeof(vbits));
    [key appendFormat:@"|%c%x:%x", kind, s[i].tag, vbits];
  }
}

NvAppleFontSettings nv_apple_text_run_font_settings(const NvTextParagraphView *p, const NvTextRun *r) {
  NvAppleFontSettings out = {NULL, 0u, NULL, 0u};
  if (!p->font_settings || p->font_setting_count == 0u) return out;
  if (r->font_var_len > 0u && (size_t)r->font_var_off + r->font_var_len <= p->font_setting_count) {
    out.axes = p->font_settings + r->font_var_off;
    out.axis_count = r->font_var_len;
  }
  if (r->font_feat_len > 0u && (size_t)r->font_feat_off + r->font_feat_len <= p->font_setting_count) {
    out.features = p->font_settings + r->font_feat_off;
    out.feature_count = r->font_feat_len;
  }
  return out;
}

CTFontRef nv_apple_text_copy_font_with_settings(
    CGFloat size, uint16_t weight, bool italic, const char *fam, size_t flen, NvAppleFontSettings settings) {
  if (!isfinite(size) || size <= 0.0) return NULL;
  @autoreleasepool {
    nv_ensure_font_cache();
    const float fs = (float)size; uint32_t bits = 0u; memcpy(&bits, &fs, sizeof(bits));
    NSString *key = nil;
    if (settings.axis_count == 0u && settings.feature_count == 0u) {
      char stackBuf[256];
      const int prefixLen = snprintf(stackBuf, sizeof(stackBuf), "%u|%u|%d|", bits, (unsigned)weight, italic ? 1 : 0);
      if (prefixLen > 0 && (!fam || flen == 0u)) {
        key = [[NSString alloc] initWithBytes:stackBuf length:(NSUInteger)prefixLen encoding:NSASCIIStringEncoding];
      } else if (prefixLen > 0 && fam && flen > 0u && (size_t)prefixLen + flen < sizeof(stackBuf)) {
        memcpy(stackBuf + prefixLen, fam, flen);
        key = [[NSString alloc] initWithBytes:stackBuf length:(NSUInteger)prefixLen + flen encoding:NSUTF8StringEncoding];
      }
      if (!key) {
        NSString *fstr = (fam && flen > 0u) ? [[NSString alloc] initWithBytes:fam length:flen encoding:NSUTF8StringEncoding] : @"";
        key = [NSString stringWithFormat:@"%u|%u|%d|%@", bits, (unsigned)weight, italic ? 1 : 0, fstr ?: @""];
      }
    } else {
      NSString *fstr = (fam && flen > 0u) ? [[NSString alloc] initWithBytes:fam length:flen encoding:NSUTF8StringEncoding] : @"";
      NSMutableString *mkey = [NSMutableString stringWithFormat:@"%u|%u|%d|%@", bits, (unsigned)weight, italic ? 1 : 0, fstr ?: @""];
      nv_append_settings_key(mkey, 'a', settings.axes, settings.axis_count);
      nv_append_settings_key(mkey, 'f', settings.features, settings.feature_count);
      key = [mkey copy];
    }
    [nv_font_cache_lock lock];
    id hit = nv_font_cache[key];
    if (hit) { CTFontRef out = (__bridge_retained CTFontRef)hit; [nv_font_cache_lock unlock]; return out; }
    [nv_font_cache_lock unlock];
    const CGFloat w = nv_apple_text_weight_trait(weight);
    NvFontCtx c = {size, w, weight, italic, NULL};
    if (fam && flen > 0u) nv_apple_text_for_each_font_family(fam, flen, &nv_visit_fam, &c);
    CTFontRef res = nv_apply_font_settings(c.res ?: nv_sys_font(size, weight, w, italic), size, settings);
    if (res) {
      [nv_font_cache_lock lock];
      if (!nv_font_cache[key]) {
        if (nv_font_cache.count >= kNvMaxFontCache) {
          const NSUInteger evictCount = nv_font_cache_order.count / 2u;
          for (NSUInteger i = 0u; i < evictCount; ++i) {
            [nv_font_cache removeObjectForKey:nv_font_cache_order[i]];
          }
          if (evictCount > 0u) [nv_font_cache_order removeObjectsInRange:NSMakeRange(0u, evictCount)];
        }
        nv_font_cache[key] = (__bridge id)res;
        [nv_font_cache_order addObject:key];
      }
      [nv_font_cache_lock unlock];
    }
    return res;
  }
}

CTFontRef nv_apple_text_copy_font(CGFloat size, uint16_t weight, bool italic, const char *fam, size_t flen) {
  return nv_apple_text_copy_font_with_settings(size, weight, italic, fam, flen, (NvAppleFontSettings){NULL, 0u, NULL, 0u});
}

static CTLineBreakMode nv_ct_lb(uint8_t ws, uint8_t wb, uint8_t ow, bool forMin) {
  const NvAppleTextWrap base = nv_apple_text_wrap_resolve(ws, wb, ow);
  const NvAppleTextWrap w = forMin ? nv_apple_text_wrap_min_content(base) : base;
  if (w == NV_APPLE_TEXT_WRAP_NONE) return kCTLineBreakByClipping;
  return (w == NV_APPLE_TEXT_WRAP_BREAK_ALL || (forMin && w == NV_APPLE_TEXT_WRAP_ANYWHERE)) ? kCTLineBreakByCharWrapping : kCTLineBreakByWordWrapping;
}
static CTTextAlignment nv_ct_align(uint32_t align, uint8_t dir) {
  if (align == NV_TEXT_ALIGN_CENTER) return kCTTextAlignmentCenter;
  if (align == NV_TEXT_ALIGN_RIGHT) return kCTTextAlignmentRight;
  if (align == NV_TEXT_ALIGN_LEFT) return kCTTextAlignmentLeft;
  if (align == NV_TEXT_ALIGN_END) return dir == NV_BASE_DIR_RTL ? kCTTextAlignmentLeft : kCTTextAlignmentRight;
  return align == NV_TEXT_ALIGN_JUSTIFY ? kCTTextAlignmentJustified : kCTTextAlignmentNatural;
}
static CTWritingDirection nv_ct_dir(uint8_t dir) {
  return dir == NV_BASE_DIR_LTR ? kCTWritingDirectionLeftToRight : (dir == NV_BASE_DIR_RTL ? kCTWritingDirectionRightToLeft : kCTWritingDirectionNatural);
}

static CTUnderlineStyle nv_ct_underline_style(uint8_t style) {
  switch (style) {
    case NV_TEXT_DECORATION_STYLE_DOUBLE: return kCTUnderlineStyleDouble;
    case NV_TEXT_DECORATION_STYLE_DOTTED: return kCTUnderlineStyleSingle | kCTUnderlinePatternDot;
    case NV_TEXT_DECORATION_STYLE_DASHED: return kCTUnderlineStyleSingle | kCTUnderlinePatternDash;
    case NV_TEXT_DECORATION_STYLE_WAVY: return kCTUnderlineStyleSingle | kCTUnderlinePatternDashDot;
    default: return kCTUnderlineStyleSingle;
  }
}

CTParagraphStyleRef nv_apple_text_create_paragraph_style(const NvAppleTextSpec *s, bool forMin) {
  CTLineBreakMode lb = nv_ct_lb(s->white_space, s->word_break, s->overflow_wrap, forMin);
  CTTextAlignment al = nv_ct_align(s->text_align, s->base_direction);
  CTWritingDirection dir = nv_ct_dir(s->base_direction);
  CGFloat lh = nv_apple_text_line_height_points(s->line_height_unit, s->line_height, s->font_size);
  CTParagraphStyleSetting st[5] = {
    {kCTParagraphStyleSpecifierLineBreakMode, sizeof(lb), &lb}, {kCTParagraphStyleSpecifierAlignment, sizeof(al), &al},
    {kCTParagraphStyleSpecifierBaseWritingDirection, sizeof(dir), &dir},
    {kCTParagraphStyleSpecifierMinimumLineHeight, sizeof(lh), &lh}, {kCTParagraphStyleSpecifierMaximumLineHeight, sizeof(lh), &lh},
  };
  return CTParagraphStyleCreate(st, lh > 0.0 ? 5u : 3u);
}

CFAttributedStringRef nv_apple_text_create_attributed_string(
    const char *text, size_t len, const NvAppleTextSpec *s, CGColorRef color, bool forMin, CTFontRef *outFont) {
  if (outFont) *outFont = NULL;
  if (!text) return NULL;
  @autoreleasepool {
    CTFontRef font = nv_apple_text_copy_font_with_settings(
        s->font_size, s->font_weight, s->italic, s->font_family, s->font_family_len, s->font_settings);
    if (!font) return NULL;
    CTParagraphStyleRef ps = nv_apple_text_create_paragraph_style(s, forMin);
    NSMutableDictionary *a = [NSMutableDictionary dictionaryWithCapacity:5u];
    a[(__bridge NSString *)kCTFontAttributeName] = (__bridge id)font;
    a[(__bridge NSString *)kCTParagraphStyleAttributeName] = (__bridge id)ps;
    CFRelease(ps);
    if (isfinite(s->letter_spacing) && s->letter_spacing != 0.0) a[(__bridge NSString *)kCTKernAttributeName] = @(s->letter_spacing);
    if (color) a[(__bridge NSString *)kCTForegroundColorAttributeName] = (__bridge id)color;
    if ((s->text_decoration & NV_TEXT_DECORATION_UNDERLINE) && s->text_decoration_style != NV_TEXT_DECORATION_STYLE_WAVY) {
      a[(__bridge NSString *)kCTUnderlineStyleAttributeName] = @(nv_ct_underline_style(s->text_decoration_style));
    }
    if (isfinite(s->baseline_shift) && s->baseline_shift != 0.0) a[(__bridge NSString *)kCTBaselineOffsetAttributeName] = @(s->baseline_shift);
    NSString *ns = [[NSString alloc] initWithBytes:text length:len encoding:NSUTF8StringEncoding] ?: @"";
    CFAttributedStringRef res = CFAttributedStringCreate(kCFAllocatorDefault, (__bridge CFStringRef)ns, (__bridge CFDictionaryRef)a);
    if (outFont) *outFont = font; else CFRelease(font);
    return res;
  }
}

#if NV_HAS_NS_UI
static id nv_ui_color(uint32_t rgba) {
  const CGFloat r = ((rgba >> 0u) & 0xFFu) / 255.0, g = ((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = ((rgba >> 16u) & 0xFFu) / 255.0, a = ((rgba >> 24u) & 0xFFu) / 255.0;
#if TARGET_OS_OSX
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
#else
  return [UIColor colorWithRed:r green:g blue:b alpha:a];
#endif
}

NSLineBreakMode nv_apple_text_ns_line_break_mode(uint8_t ws, uint8_t wb, uint8_t ow, bool forMin) {
  const CTLineBreakMode lb = nv_ct_lb(ws, wb, ow, forMin);
  return lb == kCTLineBreakByClipping ? NSLineBreakByClipping : (lb == kCTLineBreakByCharWrapping ? NSLineBreakByCharWrapping : NSLineBreakByWordWrapping);
}

static NSMutableParagraphStyle *nv_ns_pstyle(uint32_t align, uint8_t dir, uint8_t ws, uint8_t wb, uint8_t ow, bool forMin, CGFloat lh) {
  NSMutableParagraphStyle *ps = [NSMutableParagraphStyle new];
  ps.lineBreakMode = nv_apple_text_ns_line_break_mode(ws, wb, ow, forMin);
  const CTTextAlignment a = nv_ct_align(align, dir);
  ps.alignment = a == kCTTextAlignmentCenter ? NSTextAlignmentCenter : (a == kCTTextAlignmentRight ? NSTextAlignmentRight : (a == kCTTextAlignmentLeft ? NSTextAlignmentLeft : (a == kCTTextAlignmentJustified ? NSTextAlignmentJustified : NSTextAlignmentNatural)));
  const CTWritingDirection d = nv_ct_dir(dir);
  ps.baseWritingDirection = d == kCTWritingDirectionLeftToRight ? NSWritingDirectionLeftToRight : (d == kCTWritingDirectionRightToLeft ? NSWritingDirectionRightToLeft : NSWritingDirectionNatural);
  if (lh > 0.0) { ps.minimumLineHeight = lh; ps.maximumLineHeight = lh; }
  return ps;
}

static NSUnderlineStyle nv_ns_underline_style(uint8_t style) {
  switch (style) {
    case NV_TEXT_DECORATION_STYLE_DOUBLE: return NSUnderlineStyleDouble;
    case NV_TEXT_DECORATION_STYLE_DOTTED: return NSUnderlineStyleSingle | NSUnderlineStylePatternDot;
    case NV_TEXT_DECORATION_STYLE_DASHED: return NSUnderlineStyleSingle | NSUnderlineStylePatternDash;
    case NV_TEXT_DECORATION_STYLE_WAVY: return NSUnderlineStyleSingle | NSUnderlineStylePatternDashDot;
    default: return NSUnderlineStyleSingle;
  }
}

NSDictionary<NSAttributedStringKey, id> *nv_apple_text_ns_attributes(const NvAppleTextSpec *s, uint32_t rgba, bool includeColor, bool forMin) {
  const CGFloat fs = (isfinite(s->font_size) && s->font_size > 0.0) ? s->font_size : 16.0;
  CTFontRef f = nv_apple_text_copy_font_with_settings(
      fs, s->font_weight, s->italic, s->font_family, s->font_family_len, s->font_settings);
  const CGFloat lh = nv_apple_text_line_height_points(s->line_height_unit, s->line_height, fs);
  NSMutableDictionary<NSAttributedStringKey, id> *a = [NSMutableDictionary dictionaryWithCapacity:6u];
  if (f) { a[NSFontAttributeName] = (__bridge_transfer id)f; }
  a[NSParagraphStyleAttributeName] = nv_ns_pstyle(s->text_align, s->base_direction, s->white_space, s->word_break, s->overflow_wrap, forMin, lh);
  if (isfinite(s->letter_spacing) && s->letter_spacing != 0.0) a[NSKernAttributeName] = @(s->letter_spacing);
  const NSUnderlineStyle uStyle = nv_ns_underline_style(s->text_decoration_style);
  if (s->text_decoration != 0u) a[@"nv.text.deco"] = @(((uint32_t)s->text_decoration << 8u) | (uint32_t)s->text_decoration_style);
  if ((s->text_decoration & NV_TEXT_DECORATION_UNDERLINE) && s->text_decoration_style != NV_TEXT_DECORATION_STYLE_WAVY) a[NSUnderlineStyleAttributeName] = @(uStyle);
  if (s->text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) a[NSStrikethroughStyleAttributeName] = @(uStyle);
  if (isfinite(s->baseline_shift) && s->baseline_shift != 0.0) a[NSBaselineOffsetAttributeName] = @(s->baseline_shift);
  if (includeColor) a[NSForegroundColorAttributeName] = nv_ui_color(rgba);
  return a;
}

NSMutableAttributedString *nv_apple_text_ns_paragraph(
    const NvTextParagraphView *p, bool forMin, bool paint, NvAppleRunUtf16Range *outRanges, size_t *ioCount) {
  const size_t cap = (outRanges && ioCount) ? *ioCount : 0u;
  size_t written = 0u;
  NSMutableAttributedString *out = [[NSMutableAttributedString alloc] init];
  if (!p || !p->text.ptr || p->text.len == 0u) { if (ioCount) *ioCount = 0u; return out; }
  NSMutableParagraphStyle *basePs = nv_ns_pstyle(p->text_align, p->base_direction, p->white_space, p->word_break, p->overflow_wrap, forMin, 0.0);
  if (p->run_count > 0u && p->runs != NULL) {
    for (uint32_t i = 0u; i < p->run_count; ++i) {
      const NvTextRun *r = &p->runs[i];
      if (r->text_len == 0u || (size_t)r->text_off + r->text_len > p->text.len) continue;
      NSString *piece = [[NSString alloc] initWithBytes:p->text.ptr + r->text_off length:r->text_len encoding:NSUTF8StringEncoding];
      if (piece.length == 0u) continue;
      const char *fam = (p->font_families_slab.ptr && r->font_family_len > 0u && (size_t)r->font_family_off + r->font_family_len <= p->font_families_slab.len)
                            ? (const char *)(p->font_families_slab.ptr + r->font_family_off) : NULL;
      const CGFloat fs = (r->font_size > 0.0f && isfinite(r->font_size)) ? (CGFloat)r->font_size : 16.0;
      const CGFloat lh = nv_apple_text_line_height_points(r->line_height_unit, r->line_height, fs);
      NSMutableParagraphStyle *ps = basePs;
      if (lh > 0.0) { ps = [basePs mutableCopy]; ps.minimumLineHeight = lh; ps.maximumLineHeight = lh; }
      CTFontRef f = nv_apple_text_copy_font_with_settings(
          fs, r->font_weight, r->font_style != NV_FONT_STYLE_NORMAL, fam, fam ? r->font_family_len : 0u,
          nv_apple_text_run_font_settings(p, r));
      NSMutableDictionary<NSAttributedStringKey, id> *a = [NSMutableDictionary dictionaryWithCapacity:7u];
      if (f) a[NSFontAttributeName] = (__bridge_transfer id)f;
      a[NSParagraphStyleAttributeName] = ps;
      if (r->letter_spacing != 0.0f && isfinite(r->letter_spacing)) a[NSKernAttributeName] = @(r->letter_spacing);
      if (r->baseline_shift != 0.0f && isfinite(r->baseline_shift)) a[NSBaselineOffsetAttributeName] = @(r->baseline_shift);
      const bool hidden = (r->run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u;
      if (paint) {
        a[NSForegroundColorAttributeName] = nv_ui_color(hidden ? 0u : r->color);
        if (!hidden && (r->background >> 24u) != 0u) a[NSBackgroundColorAttributeName] = nv_ui_color(r->background);
        const NSUnderlineStyle rStyle = nv_ns_underline_style(r->text_decoration_style);
        if (r->text_decoration != 0u) a[@"nv.text.deco"] = @(((uint32_t)r->text_decoration << 8u) | (uint32_t)r->text_decoration_style);
        if ((r->text_decoration & NV_TEXT_DECORATION_UNDERLINE) && r->text_decoration_style != NV_TEXT_DECORATION_STYLE_WAVY) a[NSUnderlineStyleAttributeName] = @(rStyle);
        if (r->text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) a[NSStrikethroughStyleAttributeName] = @(rStyle);
      }
      const NSUInteger u0 = out.length;
      [out appendAttributedString:[[NSAttributedString alloc] initWithString:piece attributes:a]];
      if (outRanges && written < cap) outRanges[written++] = (NvAppleRunUtf16Range){u0, out.length, r->node_id, hidden};
    }
  } else {
    NSString *str = [[NSString alloc] initWithBytes:p->text.ptr length:p->text.len encoding:NSUTF8StringEncoding];
    if (str) {
      CTFontRef f = nv_apple_text_copy_font(16.0, 400u, false, NULL, 0u);
      NSMutableDictionary<NSAttributedStringKey, id> *a = [NSMutableDictionary dictionaryWithObject:basePs forKey:NSParagraphStyleAttributeName];
      if (f) a[NSFontAttributeName] = (__bridge_transfer id)f;
      [out appendAttributedString:[[NSAttributedString alloc] initWithString:str attributes:a]];
    }
  }
  if (ioCount) *ioCount = written;
  return out;
}
#endif

CGFloat nv_apple_text_min_content_width(
    NSAttributedString *attr, NvAppleTextWrap probe, BOOL singleRun, CGFloat (^measure)(NSAttributedString *)) {
  NSString *str = attr.string; const NSUInteger total = str.length;
  if (!total) return CGFLOAT_MAX;
  __block CGFloat widest = 0.0; NSMutableSet<NSString *> *seen = singleRun ? [NSMutableSet new] : nil;
  if (probe == NV_APPLE_TEXT_WRAP_ANYWHERE || probe == NV_APPLE_TEXT_WRAP_BREAK_ALL) {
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

CGSize nv_apple_text_ct_suggest_size(CFAttributedStringRef attr, CGFloat limit, uint32_t maxLines) {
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

static CGFloat nv_ct_measure_word_width(NSAttributedString *sub) {
  if (!sub || sub.length == 0u) return 0.0;
  CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)sub);
  if (!line) return 0.0;
  const double adv = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
  const double ws = CTLineGetTrailingWhitespaceWidth(line);
  CFRelease(line);
  const double vis = adv - ws;
  return vis > 0.0 ? ceil(vis) : 0.0;
}

static CGSize nv_ct_measure_attr(NSAttributedString *attr, NvAppleTextWrap wrap, bool isMin, CGFloat maxW, uint32_t maxLines, BOOL singleRun) {
  if (!attr.length) return CGSizeZero;
  const NvAppleTextWrap probe = isMin ? nv_apple_text_wrap_min_content(wrap) : wrap;
  CGFloat limit = CGFLOAT_MAX;
  if (probe != NV_APPLE_TEXT_WRAP_NONE) {
    if (isMin) limit = nv_apple_text_min_content_width(attr, probe, singleRun, ^CGFloat(NSAttributedString *sub) { return nv_ct_measure_word_width(sub); });
    else if (isfinite(maxW) && maxW > 0.0) limit = maxW;
  }
  return nv_apple_text_ct_suggest_size((__bridge CFAttributedStringRef)attr, limit, maxLines);
}

CGSize nv_apple_text_ct_measure_text(const char *text, size_t len, const NvAppleTextSpec *s, CGFloat maxW) {
  if (!text || len == 0u || !isfinite(s->font_size) || s->font_size <= 0.0) return CGSizeZero;
  @autoreleasepool {
    const bool isMin = (maxW == 0.0);
    CFAttributedStringRef attr = nv_apple_text_create_attributed_string(text, len, s, NULL, isMin, NULL);
    if (!attr) return CGSizeZero;
    const CGSize out = nv_ct_measure_attr(
        (__bridge NSAttributedString *)attr, nv_apple_text_wrap_resolve(s->white_space, s->word_break, s->overflow_wrap), isMin, maxW, s->max_lines, YES);
    CFRelease(attr);
    return out;
  }
}

void nv_apple_text_ct_measure_paragraph(const NvTextParagraphView *p, float maxW, float *outW, float *outH) {
  *outW = 0.0f; *outH = 0.0f;
  if (!p || !p->text.ptr || p->text.len == 0u) return;
  @autoreleasepool {
    const bool isMin = (maxW == 0.0f);
#if NV_HAS_NS_UI
    NSMutableAttributedString *attr = nv_apple_text_ns_paragraph(p, isMin, false, NULL, NULL);
#else
    NSMutableAttributedString *attr = [[NSMutableAttributedString alloc] init];
    if (p->run_count > 0u && p->runs) {
      for (uint32_t i = 0u; i < p->run_count; ++i) {
        const NvTextRun *r = &p->runs[i];
        if (r->text_len == 0u || (size_t)r->text_off + r->text_len > p->text.len) continue;
        const char *fam = (p->font_families_slab.ptr && r->font_family_len > 0u && (size_t)r->font_family_off + r->font_family_len <= p->font_families_slab.len)
                              ? (const char *)(p->font_families_slab.ptr + r->font_family_off) : NULL;
        NvAppleTextSpec s = {fam, fam ? r->font_family_len : 0u, (r->font_size > 0.0f && isfinite(r->font_size)) ? (CGFloat)r->font_size : 16.0,
                              isfinite(r->letter_spacing) ? (CGFloat)r->letter_spacing : 0.0, r->font_weight, r->font_style != NV_FONT_STYLE_NORMAL,
                              r->line_height_unit, p->base_direction, p->white_space, p->word_break, p->overflow_wrap, r->text_decoration_style,
                              isfinite(r->line_height) ? r->line_height : 0.0f, p->max_lines, p->text_align, 0u,
                              nv_apple_text_run_font_settings(p, r), isfinite(r->baseline_shift) ? r->baseline_shift : 0.0};
        CFAttributedStringRef piece = nv_apple_text_create_attributed_string((const char *)(p->text.ptr + r->text_off), r->text_len, &s, NULL, isMin, NULL);
        if (piece) { [attr appendAttributedString:(__bridge NSAttributedString *)piece]; CFRelease(piece); }
      }
    } else {
      NvAppleTextSpec s = {NULL, 0u, 16.0, 0.0, 400u, false, NV_LINE_HEIGHT_AUTO, p->base_direction, p->white_space, p->word_break, p->overflow_wrap, NV_TEXT_DECORATION_STYLE_SOLID, 0.0f, p->max_lines, p->text_align, 0u, {NULL, 0u, NULL, 0u}, 0.0};
      CFAttributedStringRef single = nv_apple_text_create_attributed_string((const char *)p->text.ptr, p->text.len, &s, NULL, isMin, NULL);
      if (single) { [attr appendAttributedString:(__bridge NSAttributedString *)single]; CFRelease(single); }
    }
#endif
    const CGSize sz = nv_ct_measure_attr(
        attr, nv_apple_text_wrap_resolve(p->white_space, p->word_break, p->overflow_wrap), isMin, (CGFloat)maxW, p->max_lines, p->run_count <= 1u);
    *outW = (float)sz.width; *outH = (float)sz.height;
  }
}
