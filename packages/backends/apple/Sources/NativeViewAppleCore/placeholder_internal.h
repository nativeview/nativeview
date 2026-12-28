#pragma once

#import <CoreText/CoreText.h>
#import <Foundation/Foundation.h>
#include <math.h>
#include <stdlib.h>

enum { kNvTextRunFlagPlaceholder = 1u << 0u };

typedef struct {
  CGFloat width;
  CGFloat ascent;
  CGFloat descent;
} NvApplePlaceholderBox;

static void nv_apple_ph_dealloc(void *_Nullable ref) { free(ref); }
static CGFloat nv_apple_ph_ascent(void *_Nullable ref) { return ref ? ((const NvApplePlaceholderBox *)ref)->ascent : 0.0; }
static CGFloat nv_apple_ph_descent(void *_Nullable ref) { return ref ? ((const NvApplePlaceholderBox *)ref)->descent : 0.0; }
static CGFloat nv_apple_ph_width(void *_Nullable ref) { return ref ? ((const NvApplePlaceholderBox *)ref)->width : 0.0; }

static CTRunDelegateRef _Nullable nv_apple_placeholder_delegate(float rawW, float rawH, uint8_t verticalAlign) {
  const CGFloat w = (isfinite(rawW) && rawW > 0.0f) ? (CGFloat)rawW : 0.0;
  const CGFloat h = (isfinite(rawH) && rawH > 0.0f) ? (CGFloat)rawH : 0.0;
  CGFloat asc = h, desc = 0.0;
  switch (verticalAlign) {
    case 2u: /* Middle */ asc = h * 0.65; desc = h - asc; break;
    case 3u: case 4u: case 7u: /* Bottom / Sub / TextBottom */ asc = h * 0.80; desc = h - asc; break;
    case 1u: case 5u: case 6u: /* Top / Super / TextTop */ asc = h * 0.85; desc = h - asc; break;
    default: /* Baseline */ asc = h; desc = 0.0; break;
  }
  NvApplePlaceholderBox *box = (NvApplePlaceholderBox *)malloc(sizeof(NvApplePlaceholderBox));
  if (!box) return NULL;
  box->width = w;
  box->ascent = asc;
  box->descent = desc;
  CTRunDelegateCallbacks cb = {kCTRunDelegateCurrentVersion, nv_apple_ph_dealloc, nv_apple_ph_ascent, nv_apple_ph_descent, nv_apple_ph_width};
  CTRunDelegateRef del = CTRunDelegateCreate(&cb, box);
  if (!del) free(box);
  return del;
}

static void nv_apple_append_placeholder_run(
    NSMutableAttributedString *_Nonnull out, id _Nullable paraStyle, float rawW, float rawH, uint8_t verticalAlign, id _Nullable clearColor) {
  CTRunDelegateRef del = nv_apple_placeholder_delegate(rawW, rawH, verticalAlign);
  NSMutableDictionary *a = [NSMutableDictionary dictionaryWithCapacity:4u];
  if (paraStyle) a[(__bridge NSString *)kCTParagraphStyleAttributeName] = paraStyle;
  if (del) a[(__bridge NSString *)kCTRunDelegateAttributeName] = (__bridge_transfer id)del;
  a[@"nv.text.placeholder"] = @YES;
  if (clearColor) a[(__bridge NSString *)kCTForegroundColorAttributeName] = clearColor;
  [out appendAttributedString:[[NSAttributedString alloc] initWithString:@"\uFFFC" attributes:a]];
}

static CGFloat nv_ct_measure_word_width(NSAttributedString *_Nullable sub) {
  if (!sub || sub.length == 0u) return 0.0;
  CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)sub);
  if (!line) return 0.0;
  const double adv = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
  const double ws = CTLineGetTrailingWhitespaceWidth(line);
  CFRelease(line);
  const double vis = adv - ws;
  return vis > 0.0 ? ceil(vis) : 0.0;
}

static CGSize nv_ct_measure_attr(NSAttributedString *_Nonnull attr, NvAppleTextWrap wrap, bool isMin,
                                 CGFloat maxW, uint32_t maxLines, BOOL singleRun) {
  if (!attr.length) return CGSizeZero;
  const NvAppleTextWrap probe = isMin ? nv_apple_text_wrap_min_content(wrap) : wrap;
  CGFloat limit = CGFLOAT_MAX;
  if (probe != NV_APPLE_TEXT_WRAP_NONE) {
    if (isMin) limit = nv_apple_text_min_content_width(attr, probe, singleRun, ^CGFloat(NSAttributedString *sub) { return nv_ct_measure_word_width(sub); });
    else if (isfinite(maxW) && maxW > 0.0) limit = maxW;
  }
  return nv_apple_text_ct_suggest_size((__bridge CFAttributedStringRef)attr, limit, maxLines);
}
