#import "nv/image/apple/core.h"

#include <nv/assets/apple.h>
#include <nv/assets/apple_remote.h>
#include <nv/image/nv_image_cache_policy.generated.h>

#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <objc/runtime.h>
#include <ctype.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "decoder.m requires ARC (-fobjc-arc)"
#endif

typedef struct { CGSize nat; int orient; } NvImgProps;
typedef struct { NSString *mime; uint32_t rw, rh; bool hw, hh; NSData *data; } NvDataUri;

static NvImgProps nv_img_props(CGImageSourceRef src) {
  NvImgProps out = {CGSizeZero, 1};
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

static CGImageSourceRef _Nullable nv_data_src(NSData *d) {
  if (!d.length) return NULL;
  return CGImageSourceCreateWithData((__bridge CFDataRef)d, (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCache : @NO});
}

static CGImageRef _Nullable nv_thumb(CGImageSourceRef src, double maxPx) {
  return CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)@{
    (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways : @YES,
    (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform : @YES,
    (__bridge NSString *)kCGImageSourceShouldCache : @YES,
    (__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES,
    (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize : @(maxPx),
  });
}

static bool nv_decode_cg(CGImageSourceRef src, CGSize target, NvAppleImageFit fit, int32_t expB, NvAppleDecodedImage *out) {
  memset(out, 0, sizeof(*out));
  if (!src) return false;
  const NvImgProps pr = nv_img_props(src);
  const double natMax = fmax(pr.nat.width, pr.nat.height);
  const bool small = natMax > 0.0 && natMax <= (double)NV_SMALL_ICON_NATURAL_THRESHOLD_PX;
  const uint16_t b = expB >= 0 ? (small ? 0u : nv_apple_image_quantize_bucket((uint32_t)expB))
                               : nv_apple_image_compute_target_bucket(pr.nat, target, fit);
  CGImageRef cg = (b > 0u && (natMax <= 0.0 || (double)b < natMax)) ? nv_thumb(src, (double)b) : NULL;
  if (!cg) {
    cg = (pr.orient != 1 && natMax > 0.0) ? nv_thumb(src, natMax)
         : CGImageSourceCreateImageAtIndex(src, 0, (__bridge CFDictionaryRef)@{
             (__bridge NSString *)kCGImageSourceShouldCache : @YES,
             (__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES,
           });
  }
  if (!cg) return false;
  const size_t w = CGImageGetWidth(cg), h = CGImageGetHeight(cg);
  if (!w || !h) { CGImageRelease(cg); return false; }
  const CGSize nat = (pr.nat.width > 0.0 && pr.nat.height > 0.0) ? pr.nat : CGSizeMake(w, h);
  const size_t bytes = CGImageGetBytesPerRow(cg) * h;
  const bool isNat = (CGFloat)w >= nat.width && (CGFloat)h >= nat.height;
  *out = (NvAppleDecodedImage){cg, nat, bytes > 0u ? bytes : 1u, isNat ? 0u : b, isNat};
  return true;
}

static bool nv_ci_prefix(const char *s, size_t len, const char *p) {
  const size_t n = strlen(p);
  if (len < n) return false;
  for (size_t i = 0; i < n; ++i) if (tolower((unsigned char)s[i]) != tolower((unsigned char)p[i])) return false;
  return true;
}
static void nv_trim(const char **ptr, size_t *len) {
  const char *p = *ptr; size_t n = *len;
  while (n && isspace((unsigned char)p[0])) { ++p; --n; }
  while (n && isspace((unsigned char)p[n - 1])) --n;
  *ptr = p; *len = n;
}

static bool nv_parse_data_uri(const char *src, size_t len, NvDataUri *out) {
  if (!nv_ci_prefix(src, len, "data:")) return false;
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
  *out = (NvDataUri){mime, rw, rh, hw, hh, d};
  return true;
}

static const uint32_t kNvHttpMaxRedirects = 5u;
static const NSUInteger kNvHttpMemCacheBytes = 8u * 1024u * 1024u;
static const NSUInteger kNvHttpDiskCacheBytes = 128u * 1024u * 1024u;
static const NSTimeInterval kNvHttpConnectTimeoutS = 10.0;
static const NSTimeInterval kNvHttpReadTimeoutS = 15.0;

@interface NvImgHttpDelegate : NSObject <NSURLSessionTaskDelegate>
@end

@implementation NvImgHttpDelegate
- (void)URLSession:(NSURLSession *)session
              task:(NSURLSessionTask *)task
willPerformHTTPRedirection:(NSHTTPURLResponse *)response
        newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest * _Nullable))completionHandler {
  (void)session; (void)response;
  NSString *scheme = request.URL.scheme.lowercaseString;
  const bool okScheme = [scheme isEqualToString:@"http"] || [scheme isEqualToString:@"https"];
  NSNumber *hops = objc_getAssociatedObject(task, @selector(willPerformHTTPRedirection));
  const uint32_t nextHop = hops ? (hops.unsignedIntValue + 1u) : 1u;
  if (!okScheme || nextHop > kNvHttpMaxRedirects) {
    completionHandler(nil);
    return;
  }
  objc_setAssociatedObject(task, @selector(willPerformHTTPRedirection), @(nextHop), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  completionHandler(request);
}
@end

static NSURLSession *nv_image_http_session(void) {
  static NSURLSession *session = nil;
  static NvImgHttpDelegate *delegate = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration defaultSessionConfiguration];
    cfg.URLCache = [[NSURLCache alloc] initWithMemoryCapacity:kNvHttpMemCacheBytes
                                                 diskCapacity:kNvHttpDiskCacheBytes
                                                     diskPath:@"nv-image-http-cache"];
    cfg.requestCachePolicy = NSURLRequestUseProtocolCachePolicy;
    cfg.timeoutIntervalForRequest = kNvHttpConnectTimeoutS;
    cfg.timeoutIntervalForResource = kNvHttpReadTimeoutS;
    delegate = [NvImgHttpDelegate new];
    session = [NSURLSession sessionWithConfiguration:cfg delegate:delegate delegateQueue:nil];
  });
  return session;
}

void nv_apple_image_http_cache_clear(void) {
  @autoreleasepool {
    [nv_image_http_session().configuration.URLCache removeAllCachedResponses];
  }
}

static NSData * _Nullable nv_apple_fetch_http_image(const char *src, size_t len) {
  if (!src || !len || len > NV_MAX_IMAGE_URL_BYTES) return nil;
  NSString *urlStr = [[NSString alloc] initWithBytes:src length:len encoding:NSUTF8StringEncoding];
  NSURL *url = urlStr ? [NSURL URLWithString:urlStr] : nil;
  NSString *scheme = url.scheme.lowercaseString;
  if (!url || (![scheme isEqualToString:@"http"] && ![scheme isEqualToString:@"https"])) return nil;
  NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:url
                                                     cachePolicy:NSURLRequestUseProtocolCachePolicy
                                                 timeoutInterval:kNvHttpConnectTimeoutS];
  [req setValue:@"image/*,*/*;q=0.5" forHTTPHeaderField:@"Accept"];
  NSURLCache *cache = nv_image_http_session().configuration.URLCache;
  NSCachedURLResponse *cached = [cache cachedResponseForRequest:req];
  if (cached.data.length > 0u && cached.data.length <= NV_ASSET_DEFAULT_MAX_BYTES) {
    return cached.data;
  }
  __block NSData *result = nil;
  __block NSURLResponse *finalResp = nil;
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  NSURLSessionDataTask *task = [nv_image_http_session()
      dataTaskWithRequest:req
        completionHandler:^(NSData *data, NSURLResponse *resp, NSError *err) {
          if (!err && [resp isKindOfClass:[NSHTTPURLResponse class]]) {
            NSHTTPURLResponse *http = (NSHTTPURLResponse *)resp;
            NSString *mime = http.MIMEType.lowercaseString;
            const bool isHtml = mime && [mime hasPrefix:@"text/html"];
            if (http.statusCode >= 200 && http.statusCode < 300 && !isHtml &&
                data.length > 0u && data.length <= NV_ASSET_DEFAULT_MAX_BYTES) {
              result = data;
              finalResp = resp;
            }
          }
          dispatch_semaphore_signal(sem);
        }];
  [task resume];
  if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(kNvHttpReadTimeoutS * (double)NSEC_PER_SEC))) != 0) {
    [task cancel];
    return nil;
  }
  if (result && finalResp && cache) {
    NSCachedURLResponse *entry = [[NSCachedURLResponse alloc] initWithResponse:finalResp
                                                                          data:result
                                                                      userInfo:nil
                                                                 storagePolicy:NSURLCacheStorageAllowed];
    [cache storeCachedResponse:entry forRequest:req];
  }
  return result;
}

float nv_apple_image_clamp_resize_multiplier(float mult) {
  if (!isfinite(mult) || mult <= 0.0f) return 1.0f;
  return fminf(4.0f, fmaxf(0.25f, mult));
}

uint16_t nv_apple_image_quantize_bucket(uint32_t px) {
  if (!px) return 0u;
  for (size_t i = 0u; i < NV_IMAGE_DECODE_BUCKETS_COUNT; ++i) if (px <= (uint32_t)NV_IMAGE_DECODE_BUCKETS[i]) return NV_IMAGE_DECODE_BUCKETS[i];
  return 0u;
}
uint16_t nv_apple_image_compute_target_bucket(CGSize nat, CGSize target, NvAppleImageFit fit) {
  return nv_apple_image_compute_target_bucket_scaled(nat, target, fit, 1.0f);
}
uint16_t nv_apple_image_compute_target_bucket_scaled(CGSize nat, CGSize target, NvAppleImageFit fit, float mult) {
  const double m = (double)nv_apple_image_clamp_resize_multiplier(mult);
  const double nw = nat.width, nh = nat.height, natMax = fmax(nw, nh);
  if (nw <= 0.0 || nh <= 0.0 || natMax <= (double)NV_SMALL_ICON_NATURAL_THRESHOLD_PX ||
      fit == NV_APPLE_IMAGE_FIT_NONE || target.width <= 0.0 || target.height <= 0.0) return 0u;
  const double sx = (target.width * m) / nw, sy = (target.height * m) / nh;
  const double sc = (fit == NV_APPLE_IMAGE_FIT_COVER || fit == NV_APPLE_IMAGE_FIT_FILL) ? fmax(sx, sy) : fmin(sx, sy);
  if (!isfinite(sc) || sc >= 1.0) return 0u;
  const uint32_t need = (uint32_t)ceil(fmax(1.0, natMax * sc));
  return need >= (uint32_t)ceil(natMax) ? 0u : nv_apple_image_quantize_bucket(need);
}
static double nv_bucket_bytes(double nw, double nh, double nm, uint16_t b) {
  if (!b || (double)b >= nm) return nw * nh * 4.0;
  const double s = (double)b / nm; return ceil(nw * s) * ceil(nh * s) * 4.0;
}
uint16_t nv_apple_image_clamp_bucket_to_budget(CGSize nat, uint16_t bucket, size_t maxBytes) {
  const double nw = nat.width, nh = nat.height, nm = fmax(nw, nh);
  if (nm <= 0.0 || nv_bucket_bytes(nw, nh, nm, bucket) <= (double)maxBytes) return bucket;
  for (size_t i = NV_IMAGE_DECODE_BUCKETS_COUNT; i > 0u; --i) {
    const uint16_t b = NV_IMAGE_DECODE_BUCKETS[i - 1u];
    if ((!bucket || b < bucket) && (double)b < nm && nv_bucket_bytes(nw, nh, nm, b) <= (double)maxBytes) return b;
  }
  return NV_IMAGE_DECODE_BUCKETS[0];
}
NvAppleImageFit nv_apple_image_parse_fit(const char *raw, size_t len) {
  if (!raw || !len) return NV_APPLE_IMAGE_FIT_COVER;
  if (len == 7u && nv_ci_prefix(raw, len, "contain")) return NV_APPLE_IMAGE_FIT_CONTAIN;
  if ((len == 7u && nv_ci_prefix(raw, len, "stretch")) || (len == 4u && nv_ci_prefix(raw, len, "fill"))) return NV_APPLE_IMAGE_FIT_FILL;
  if ((len == 6u && nv_ci_prefix(raw, len, "center")) || (len == 4u && nv_ci_prefix(raw, len, "none"))) return NV_APPLE_IMAGE_FIT_NONE;
  if ((len == 10u && nv_ci_prefix(raw, len, "scale-down")) || (len == 9u && nv_ci_prefix(raw, len, "scaledown"))) return NV_APPLE_IMAGE_FIT_SCALE_DOWN;
  return NV_APPLE_IMAGE_FIT_COVER;
}
CGSize nv_apple_image_encoded_natural_size(const uint8_t *bytes, size_t len) {
  if (!bytes || !len) return CGSizeZero;
  @autoreleasepool {
    CGImageSourceRef src = nv_data_src([NSData dataWithBytesNoCopy:(void *)bytes length:len freeWhenDone:NO]);
    if (!src) return CGSizeZero;
    const CGSize nat = nv_img_props(src).nat; CFRelease(src); return nat;
  }
}
bool nv_apple_image_is_tiny_encoded(const uint8_t *bytes, size_t len) {
  if (!bytes || len > NV_SYNC_INLINE_DECODE_MAX_BYTES) return false;
  const CGSize nat = nv_apple_image_encoded_natural_size(bytes, len);
  return fmax(nat.width, nat.height) <= (CGFloat)NV_SMALL_ICON_NATURAL_THRESHOLD_PX;
}
bool nv_apple_image_is_tiny_inline_source(const char *src, size_t len) {
  if (!src || !len) return false;
  nv_trim(&src, &len);
  if (!nv_ci_prefix(src, len, "data:") || len > NV_SYNC_INLINE_DECODE_MAX_BYTES * 4u / 3u + 64u) return false;
  @autoreleasepool {
    NvDataUri u;
    if (!nv_parse_data_uri(src, len, &u) || [u.mime isEqualToString:@"image/rgba"]) return true;
    return nv_apple_image_is_tiny_encoded((const uint8_t *)u.data.bytes, u.data.length);
  }
}
static CGImageRef _Nullable nv_create_raw_rgba_cfdata(CFDataRef data, uint32_t w, uint32_t h) {
  const uint64_t exp = (uint64_t)w * (uint64_t)h * 4u;
  if (!data || !w || !h || w > NV_APPLE_IMAGE_MAX_DIMENSION || h > NV_APPLE_IMAGE_MAX_DIMENSION ||
      exp > NV_APPLE_IMAGE_MAX_RAW_RGBA_BYTES || (size_t)CFDataGetLength(data) != (size_t)exp) {
    return NULL;
  }
  CGDataProviderRef pr = CGDataProviderCreateWithCFData(data);
  if (!pr) return NULL;
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  CGImageRef cg = CGImageCreate(w, h, 8, 32, (size_t)w * 4u, cs,
                                (CGBitmapInfo)(kCGBitmapByteOrder32Big | (uint32_t)kCGImageAlphaLast),
                                pr, NULL, true, kCGRenderingIntentDefault);
  CGColorSpaceRelease(cs);
  CGDataProviderRelease(pr);
  return cg;
}
CGImageRef nv_apple_image_create_raw_rgba(const uint8_t *bytes, size_t len, uint32_t w, uint32_t h) {
  const uint64_t exp = (uint64_t)w * (uint64_t)h * 4u;
  if (!bytes || !w || !h || w > NV_APPLE_IMAGE_MAX_DIMENSION || h > NV_APPLE_IMAGE_MAX_DIMENSION || exp > NV_APPLE_IMAGE_MAX_RAW_RGBA_BYTES || len != (size_t)exp) return NULL;
  @autoreleasepool {
    return nv_create_raw_rgba_cfdata((__bridge CFDataRef)[NSData dataWithBytes:bytes length:len], w, h);
  }
}
bool nv_apple_image_decode_cfdata(CFDataRef data, CGSize target, NvAppleImageFit fit, int32_t expB, NvAppleDecodedImage *out) {
  memset(out, 0, sizeof(*out));
  if (!data || CFDataGetLength(data) <= 0) return false;
  @autoreleasepool {
    /* Zero-copy retain: `CGImageSourceCreateImageAtIndex` may retain the backing `CFDataRef`
     * for the lifetime of the returned `CGImageRef` (even with `ShouldCacheImmediately: @YES`),
     * so passing an owned immutable `CFDataRef` avoids copying while remaining memory-safe. */
    CGImageSourceRef src = nv_data_src((__bridge NSData *)data);
    if (!src) return false;
    const bool ok = nv_decode_cg(src, target, fit, expB, out); CFRelease(src); return ok;
  }
}
bool nv_apple_image_decode_data(const uint8_t *bytes, size_t len, CGSize target, NvAppleImageFit fit, int32_t expB, NvAppleDecodedImage *out) {
  memset(out, 0, sizeof(*out));
  if (!bytes || !len) return false;
  @autoreleasepool {
    /* Raw borrowed pointer: ImageIO can retain the CFData past `CFRelease(src)`, so a single
     * owning `NSData` copy is forced here. Callers that already hold `NSData`/`CFData` must use
     * `nv_apple_image_decode_cfdata` for zero-copy decode. */
    NSData *owned = [NSData dataWithBytes:bytes length:len];
    return nv_apple_image_decode_cfdata((__bridge CFDataRef)owned, target, fit, expB, out);
  }
}
bool nv_apple_image_decode_source(const char *src, size_t len, CGSize target, NvAppleImageFit fit, int32_t expB, NvAppleDecodedImage *out) {
  memset(out, 0, sizeof(*out));
  if (!src || !len) return false;
  nv_trim(&src, &len);
  if (!len) return false;
  @autoreleasepool {
    if (nv_ci_prefix(src, len, "data:")) {
      NvDataUri u;
      if (!nv_parse_data_uri(src, len, &u)) return false;
      if ([u.mime isEqualToString:@"image/rgba"]) {
        /* `u.data` is already a freshly owned NSData from base64 decode — avoid a 2nd copy. */
        CGImageRef cg = (u.hw && u.hh) ? nv_create_raw_rgba_cfdata((__bridge CFDataRef)u.data, u.rw, u.rh) : NULL;
        if (!cg) return false;
        const size_t b = CGImageGetBytesPerRow(cg) * CGImageGetHeight(cg);
        *out = (NvAppleDecodedImage){cg, CGSizeMake(u.rw, u.rh), b > 0u ? b : 1u, 0u, true}; return true;
      }
      return [u.mime hasPrefix:@"image/"] && nv_apple_image_decode_cfdata((__bridge CFDataRef)u.data, target, fit, expB, out);
    }
    if (nv_ci_prefix(src, len, "file://")) {
      NSString *s = [[NSString alloc] initWithBytes:src length:len encoding:NSUTF8StringEncoding];
      NSURL *url = s ? [NSURL URLWithString:s] : nil;
      if (!url || !url.isFileURL) {
        NSString *p = [[NSString alloc] initWithBytes:src + 7u length:len - 7u encoding:NSUTF8StringEncoding];
        if (p) url = [NSURL fileURLWithPath:p.stringByRemovingPercentEncoding ?: p];
      }
      CGImageSourceRef cgSrc = (url && url.isFileURL) ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCache : @NO}) : NULL;
      if (!cgSrc) return false;
      const bool ok = nv_decode_cg(cgSrc, target, fit, expB, out); CFRelease(cgSrc); return ok;
    }
    if (nv_ci_prefix(src, len, "asset://")) {
      // Bundled resources (`nativeview-assets` policy): NSBundle root, traversal/symlink containment, byte cap,
      // with automatic `NVAM0001` manifest CDN fallback on `NV_ASSET_NOT_FOUND` only.
      NSString *root = nv_asset_apple_root();
      NvAssetStatus status = NV_ASSET_OK;
      NSData *bytes = nv_asset_apple_read_in_root(root, src, len, NV_ASSET_DEFAULT_MAX_BYTES, &status, NULL);
      if (!bytes.length && status == NV_ASSET_NOT_FOUND) {
        bytes = nv_asset_apple_read_remote_in_root(root, src, len, NV_ASSET_DEFAULT_MAX_BYTES);
      }
      return bytes.length && nv_apple_image_decode_cfdata((__bridge CFDataRef)bytes, target, fit, expB, out);
    }
    if (nv_ci_prefix(src, len, "http://") || nv_ci_prefix(src, len, "https://")) {
      NSData *bytes = nv_apple_fetch_http_image(src, len);
      return bytes.length && nv_apple_image_decode_cfdata((__bridge CFDataRef)bytes, target, fit, expB, out);
    }
  }
  return false;
}
