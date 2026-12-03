#import "nve_apple_image_core.h"

#if __has_include(<nve/generated/nve_image_cache_policy.generated.h>)
#include <nve/generated/nve_image_cache_policy.generated.h>
#else
#include "../../../../packages/core/host-cxx/include/nve/generated/nve_image_cache_policy.generated.h"
#endif

#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#include <ctype.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nve_apple_image_decoder.m requires ARC (-fobjc-arc)"
#endif

typedef struct { CGSize nat; int orient; } NveImgProps;
typedef struct { NSString *mime; uint32_t rw, rh; bool hw, hh; NSData *data; } NveDataUri;

static NveImgProps nve_img_props(CGImageSourceRef src) {
  NveImgProps out = {CGSizeZero, 1};
  CFDictionaryRef p = src ? CGImageSourceCopyPropertiesAtIndex(src, 0, NULL) : NULL;
  if (!p) return out;
  double w = 0.0, h = 0.0; int o = 1;
  CFNumberRef nw = (CFNumberRef)CFDictionaryGetValue(p, kCGImagePropertyPixelWidth);
  CFNumberRef nh = (CFNumberRef)CFDictionaryGetValue(p, kCGImagePropertyPixelHeight);
  CFNumberRef no = (CFNumberRef)CFDictionaryGetValue(p, kCGImagePropertyOrientation);
  if (nw) CFNumberGetValue(nw, kCFNumberDoubleType, &w);
  if (nh) CFNumberGetValue(nh, kCFNumberDoubleType, &h);
  if (no) CFNumberGetValue(no, kCFNumberIntType, &o);
  CFRelease(p);
  if (w <= 0.0 || h <= 0.0) return out;
  out.orient = (o >= 1 && o <= 8) ? o : 1;
  out.nat = out.orient >= 5 ? CGSizeMake(h, w) : CGSizeMake(w, h);
  return out;
}

static CGImageSourceRef _Nullable nve_data_src(NSData *d) {
  if (!d.length) return NULL;
  return CGImageSourceCreateWithData((__bridge CFDataRef)d, (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCache : @NO});
}

static CGImageRef _Nullable nve_thumb(CGImageSourceRef src, double maxPx) {
  return CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)@{
    (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways : @YES,
    (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform : @YES,
    (__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES,
    (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize : @(maxPx),
  });
}

static bool nve_decode_cg(CGImageSourceRef src, CGSize target, NveAppleImageFit fit, int32_t expB, NveAppleDecodedImage *out) {
  memset(out, 0, sizeof(*out));
  if (!src) return false;
  const NveImgProps pr = nve_img_props(src);
  const double natMax = fmax(pr.nat.width, pr.nat.height);
  const bool small = natMax > 0.0 && natMax <= (double)NVE_SMALL_ICON_NATURAL_THRESHOLD_PX;
  const uint16_t b = expB >= 0 ? (small ? 0u : nve_apple_image_quantize_bucket((uint32_t)expB))
                               : nve_apple_image_compute_target_bucket(pr.nat, target, fit);
  CGImageRef cg = (b > 0u && (natMax <= 0.0 || (double)b < natMax)) ? nve_thumb(src, (double)b) : NULL;
  if (!cg) {
    cg = (pr.orient != 1 && natMax > 0.0) ? nve_thumb(src, natMax)
         : CGImageSourceCreateImageAtIndex(src, 0, (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES});
  }
  if (!cg) return false;
  const size_t w = CGImageGetWidth(cg), h = CGImageGetHeight(cg);
  if (!w || !h) { CGImageRelease(cg); return false; }
  const CGSize nat = (pr.nat.width > 0.0 && pr.nat.height > 0.0) ? pr.nat : CGSizeMake(w, h);
  const size_t bytes = CGImageGetBytesPerRow(cg) * h;
  const bool isNat = (CGFloat)w >= nat.width && (CGFloat)h >= nat.height;
  *out = (NveAppleDecodedImage){cg, nat, bytes > 0u ? bytes : 1u, isNat ? 0u : b, isNat};
  return true;
}

static bool nve_ci_prefix(const char *s, size_t len, const char *p) {
  const size_t n = strlen(p);
  if (len < n) return false;
  for (size_t i = 0; i < n; ++i) if (tolower((unsigned char)s[i]) != tolower((unsigned char)p[i])) return false;
  return true;
}
static void nve_trim(const char **ptr, size_t *len) {
  const char *p = *ptr; size_t n = *len;
  while (n && isspace((unsigned char)p[0])) { ++p; --n; }
  while (n && isspace((unsigned char)p[n - 1])) --n;
  *ptr = p; *len = n;
}

static bool nve_parse_data_uri(const char *src, size_t len, NveDataUri *out) {
  if (!nve_ci_prefix(src, len, "data:")) return false;
  const char *comma = memchr(src, ',', len);
  if (!comma) return false;
  const size_t ci = (size_t)(comma - src);
  if (ci <= 5u || ci + 1u >= len) return false;
  NSArray<NSString *> *parts = [[[NSString alloc] initWithBytes:src + 5u length:ci - 5u encoding:NSASCIIStringEncoding] componentsSeparatedByString:@";"];
  if (!parts.count) return false;
  NSCharacterSet *ws = NSCharacterSet.whitespaceCharacterSet;
  NSString *mime = [[parts[0] stringByTrimmingCharactersInSet:ws] lowercaseString];
  bool b64 = false, hw = false, hh = false; uint32_t rw = 0u, rh = 0u;
  for (NSUInteger i = 1; i < parts.count; ++i) {
    NSString *tok = [parts[i] stringByTrimmingCharactersInSet:ws];
    if ([tok caseInsensitiveCompare:@"base64"] == NSOrderedSame) { b64 = true; continue; }
    NSRange eq = [tok rangeOfString:@"="];
    if (eq.location == NSNotFound) continue;
    NSString *k = [[[tok substringToIndex:eq.location] stringByTrimmingCharactersInSet:ws] lowercaseString];
    NSScanner *sc = [NSScanner scannerWithString:[[tok substringFromIndex:NSMaxRange(eq)] stringByTrimmingCharactersInSet:ws]];
    int val = 0;
    if ([sc scanInt:&val] && sc.isAtEnd && val > 0) {
      if ([k isEqualToString:@"width"] || [k isEqualToString:@"w"]) { rw = (uint32_t)val; hw = true; }
      else if ([k isEqualToString:@"height"] || [k isEqualToString:@"h"]) { rh = (uint32_t)val; hh = true; }
    }
  }
  if (!b64) return false;
  NSString *s = [[NSString alloc] initWithBytes:src + ci + 1u length:len - (ci + 1u) encoding:NSASCIIStringEncoding];
  NSData *d = s.length ? [[NSData alloc] initWithBase64EncodedString:s options:NSDataBase64DecodingIgnoreUnknownCharacters] : nil;
  if (!d.length) return false;
  *out = (NveDataUri){mime, rw, rh, hw, hh, d};
  return true;
}

uint16_t nve_apple_image_quantize_bucket(uint32_t px) {
  if (!px) return 0u;
  for (size_t i = 0u; i < NVE_IMAGE_DECODE_BUCKETS_COUNT; ++i) if (px <= (uint32_t)NVE_IMAGE_DECODE_BUCKETS[i]) return NVE_IMAGE_DECODE_BUCKETS[i];
  return 0u;
}
uint16_t nve_apple_image_compute_target_bucket(CGSize nat, CGSize target, NveAppleImageFit fit) {
  const double nw = nat.width, nh = nat.height, natMax = fmax(nw, nh);
  if (nw <= 0.0 || nh <= 0.0 || natMax <= (double)NVE_SMALL_ICON_NATURAL_THRESHOLD_PX ||
      fit == NVE_APPLE_IMAGE_FIT_NONE || target.width <= 0.0 || target.height <= 0.0) return 0u;
  const double sx = target.width / nw, sy = target.height / nh;
  const double sc = (fit == NVE_APPLE_IMAGE_FIT_COVER || fit == NVE_APPLE_IMAGE_FIT_FILL) ? fmax(sx, sy) : fmin(sx, sy);
  if (!isfinite(sc) || sc >= 1.0) return 0u;
  const uint32_t need = (uint32_t)ceil(fmax(1.0, natMax * sc));
  return need >= (uint32_t)ceil(natMax) ? 0u : nve_apple_image_quantize_bucket(need);
}
static double nve_bucket_bytes(double nw, double nh, double nm, uint16_t b) {
  if (!b || (double)b >= nm) return nw * nh * 4.0;
  const double s = (double)b / nm; return ceil(nw * s) * ceil(nh * s) * 4.0;
}
uint16_t nve_apple_image_clamp_bucket_to_budget(CGSize nat, uint16_t bucket, size_t maxBytes) {
  const double nw = nat.width, nh = nat.height, nm = fmax(nw, nh);
  if (nm <= 0.0 || nve_bucket_bytes(nw, nh, nm, bucket) <= (double)maxBytes) return bucket;
  for (size_t i = NVE_IMAGE_DECODE_BUCKETS_COUNT; i > 0u; --i) {
    const uint16_t b = NVE_IMAGE_DECODE_BUCKETS[i - 1u];
    if ((!bucket || b < bucket) && (double)b < nm && nve_bucket_bytes(nw, nh, nm, b) <= (double)maxBytes) return b;
  }
  return NVE_IMAGE_DECODE_BUCKETS[0];
}
NveAppleImageFit nve_apple_image_parse_fit(const char *raw, size_t len) {
  if (!raw || !len) return NVE_APPLE_IMAGE_FIT_COVER;
  if (len == 7u && nve_ci_prefix(raw, len, "contain")) return NVE_APPLE_IMAGE_FIT_CONTAIN;
  if ((len == 7u && nve_ci_prefix(raw, len, "stretch")) || (len == 4u && nve_ci_prefix(raw, len, "fill"))) return NVE_APPLE_IMAGE_FIT_FILL;
  if ((len == 6u && nve_ci_prefix(raw, len, "center")) || (len == 4u && nve_ci_prefix(raw, len, "none"))) return NVE_APPLE_IMAGE_FIT_NONE;
  if ((len == 10u && nve_ci_prefix(raw, len, "scale-down")) || (len == 9u && nve_ci_prefix(raw, len, "scaledown"))) return NVE_APPLE_IMAGE_FIT_SCALE_DOWN;
  return NVE_APPLE_IMAGE_FIT_COVER;
}
CGSize nve_apple_image_encoded_natural_size(const uint8_t *bytes, size_t len) {
  if (!bytes || !len) return CGSizeZero;
  @autoreleasepool {
    CGImageSourceRef src = nve_data_src([NSData dataWithBytesNoCopy:(void *)bytes length:len freeWhenDone:NO]);
    if (!src) return CGSizeZero;
    const CGSize nat = nve_img_props(src).nat; CFRelease(src); return nat;
  }
}
bool nve_apple_image_is_tiny_encoded(const uint8_t *bytes, size_t len) {
  if (!bytes || len > NVE_SYNC_INLINE_DECODE_MAX_BYTES) return false;
  const CGSize nat = nve_apple_image_encoded_natural_size(bytes, len);
  return fmax(nat.width, nat.height) <= (CGFloat)NVE_SMALL_ICON_NATURAL_THRESHOLD_PX;
}
bool nve_apple_image_is_tiny_inline_source(const char *src, size_t len) {
  if (!src || !len) return false;
  nve_trim(&src, &len);
  if (!nve_ci_prefix(src, len, "data:") || len > NVE_SYNC_INLINE_DECODE_MAX_BYTES * 4u / 3u + 64u) return false;
  @autoreleasepool {
    NveDataUri u;
    if (!nve_parse_data_uri(src, len, &u) || [u.mime isEqualToString:@"image/rgba"]) return true;
    return nve_apple_image_is_tiny_encoded((const uint8_t *)u.data.bytes, u.data.length);
  }
}
CGImageRef nve_apple_image_create_raw_rgba(const uint8_t *bytes, size_t len, uint32_t w, uint32_t h) {
  const uint64_t exp = (uint64_t)w * (uint64_t)h * 4u;
  if (!bytes || !w || !h || w > NVE_APPLE_IMAGE_MAX_DIMENSION || h > NVE_APPLE_IMAGE_MAX_DIMENSION || exp > NVE_APPLE_IMAGE_MAX_RAW_RGBA_BYTES || len != (size_t)exp) return NULL;
  @autoreleasepool {
    CGDataProviderRef pr = CGDataProviderCreateWithCFData((__bridge CFDataRef)[NSData dataWithBytes:bytes length:len]);
    if (!pr) return NULL;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGImageRef cg = CGImageCreate(w, h, 8, 32, (size_t)w * 4u, cs, (CGBitmapInfo)(kCGBitmapByteOrder32Big | (uint32_t)kCGImageAlphaLast), pr, NULL, true, kCGRenderingIntentDefault);
    CGColorSpaceRelease(cs); CGDataProviderRelease(pr); return cg;
  }
}
bool nve_apple_image_decode_data(const uint8_t *bytes, size_t len, CGSize target, NveAppleImageFit fit, int32_t expB, NveAppleDecodedImage *out) {
  memset(out, 0, sizeof(*out));
  if (!bytes || !len) return false;
  @autoreleasepool {
    CGImageSourceRef src = nve_data_src([NSData dataWithBytesNoCopy:(void *)bytes length:len freeWhenDone:NO]);
    if (!src) return false;
    const bool ok = nve_decode_cg(src, target, fit, expB, out); CFRelease(src); return ok;
  }
}
bool nve_apple_image_decode_source(const char *src, size_t len, CGSize target, NveAppleImageFit fit, int32_t expB, NveAppleDecodedImage *out) {
  memset(out, 0, sizeof(*out));
  if (!src || !len) return false;
  nve_trim(&src, &len);
  if (!len) return false;
  @autoreleasepool {
    if (nve_ci_prefix(src, len, "data:")) {
      NveDataUri u;
      if (!nve_parse_data_uri(src, len, &u)) return false;
      if ([u.mime isEqualToString:@"image/rgba"]) {
        CGImageRef cg = (u.hw && u.hh) ? nve_apple_image_create_raw_rgba((const uint8_t *)u.data.bytes, u.data.length, u.rw, u.rh) : NULL;
        if (!cg) return false;
        const size_t b = CGImageGetBytesPerRow(cg) * CGImageGetHeight(cg);
        *out = (NveAppleDecodedImage){cg, CGSizeMake(u.rw, u.rh), b > 0u ? b : 1u, 0u, true}; return true;
      }
      return [u.mime hasPrefix:@"image/"] && nve_apple_image_decode_data((const uint8_t *)u.data.bytes, u.data.length, target, fit, expB, out);
    }
    if (nve_ci_prefix(src, len, "file://")) {
      NSString *s = [[NSString alloc] initWithBytes:src length:len encoding:NSUTF8StringEncoding];
      NSURL *url = s ? [NSURL URLWithString:s] : nil;
      if (!url || !url.isFileURL) {
        NSString *p = [[NSString alloc] initWithBytes:src + 7u length:len - 7u encoding:NSUTF8StringEncoding];
        if (p) url = [NSURL fileURLWithPath:p.stringByRemovingPercentEncoding ?: p];
      }
      CGImageSourceRef cgSrc = (url && url.isFileURL) ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCache : @NO}) : NULL;
      if (!cgSrc) return false;
      const bool ok = nve_decode_cg(cgSrc, target, fit, expB, out); CFRelease(cgSrc); return ok;
    }
  }
  return false;
}
