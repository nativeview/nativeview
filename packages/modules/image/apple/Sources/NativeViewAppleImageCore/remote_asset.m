/* Apple (macOS + iOS) `NVAM0001` remote manifest fallback for `asset://<rel>`.
 *
 * Keeps `@implementation NvAssetRemoteHttpDelegate`, the shared `NSURLSession`, and the per-root
 * mapped `NSData` + parsed `NvAssetManifestView` cache in a single Objective-C translation unit
 * (zero duplicate ObjC class symbols across SwiftPM and CMake). */
#include <nv/assets/apple_remote.h>

#import <CommonCrypto/CommonDigest.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>

#include <arpa/inet.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "remote_asset.m requires ARC (-fobjc-arc)"
#endif

static const uint32_t kNvRemoteAssetMaxRedirects = 5u;
static const NSUInteger kNvRemoteManifestCacheMaxRoots = 16u;

@interface NvCachedAppleManifest : NSObject {
 @public
  NSData * _Nullable _data;
  NvAssetManifestView _view;
  bool _valid;
}
@end

@implementation NvCachedAppleManifest
@end

static bool nv_ipv4_octets_allowed(uint8_t a, uint8_t b, uint8_t c, uint8_t d, bool allow_loopback) {
  (void)d;
  if (a == 127u) return allow_loopback;
  if (a == 0u || a == 10u) return false;
  if (a == 100u && b >= 64u && b <= 127u) return false;
  if (a == 169u && b == 254u) return false;
  if (a == 172u && b >= 16u && b <= 31u) return false;
  if (a == 192u && b == 168u) return false;
  if (a == 192u && b == 0u && (c == 0u || c == 2u)) return false;
  if (a == 198u && (b == 18u || b == 19u)) return false;
  if (a == 198u && b == 51u && c == 100u) return false;
  if (a == 203u && b == 0u && c == 113u) return false;
  if (a >= 224u) return false;
  return true;
}

static bool nv_host_literal_allowed(NSString * _Nullable host, bool allow_loopback) {
  if (host.length == 0u) return false;
  NSString *trimmed = host;
  if (trimmed.length >= 2u && [trimmed hasPrefix:@"["] && [trimmed hasSuffix:@"]"]) {
    trimmed = [trimmed substringWithRange:NSMakeRange(1u, trimmed.length - 2u)];
  }
  if (trimmed.length == 0u) return false;
  if ([trimmed caseInsensitiveCompare:@"localhost"] == NSOrderedSame) {
    return allow_loopback;
  }

  const char *utf8 = trimmed.UTF8String;
  if (utf8 == NULL) return false;

  struct in_addr addr4;
  if (inet_pton(AF_INET, utf8, &addr4) == 1) {
    const uint32_t ip = ntohl(addr4.s_addr);
    return nv_ipv4_octets_allowed((uint8_t)((ip >> 24) & 0xFFu), (uint8_t)((ip >> 16) & 0xFFu),
                                  (uint8_t)((ip >> 8) & 0xFFu), (uint8_t)(ip & 0xFFu),
                                  allow_loopback);
  }

  struct in6_addr addr6;
  if (inet_pton(AF_INET6, utf8, &addr6) == 1) {
    const uint8_t *b = addr6.s6_addr;
    bool all_zero = true;
    for (size_t i = 0u; i < 16u; ++i) {
      if (b[i] != 0u) {
        all_zero = false;
        break;
      }
    }
    if (all_zero) return false; /* :: unspecified */

    bool is_loopback6 = (b[15] == 1u);
    for (size_t i = 0u; i < 15u && is_loopback6; ++i) {
      if (b[i] != 0u) is_loopback6 = false;
    }
    if (is_loopback6) return allow_loopback;

    /* Reject IPv4-mapped (::ffff:0:0/96), unique-local (fc00::/7), link-local (fe80::/10),
     * deprecated site-local (fec0::/10), and multicast (ff00::/8). */
    bool is_v4_mapped = (b[10] == 0xFFu && b[11] == 0xFFu);
    for (size_t i = 0u; i < 10u && is_v4_mapped; ++i) {
      if (b[i] != 0u) is_v4_mapped = false;
    }
    if (is_v4_mapped) return false;
    if ((b[0] & 0xFEu) == 0xFCu) return false;
    if (b[0] == 0xFEu && (b[1] & 0xC0u) == 0x80u) return false;
    if (b[0] == 0xFEu && (b[1] & 0xC0u) == 0xC0u) return false;
    if (b[0] == 0xFFu) return false;
    return true;
  }

  return true;
}

bool nv_asset_apple_sha256_matches(NSData * _Nullable data, const uint8_t *expected) {
  if (data == nil || expected == NULL) return false;
  CC_SHA256_CTX ctx;
  CC_SHA256_Init(&ctx);
  const uint8_t *ptr = (const uint8_t *)data.bytes;
  NSUInteger remaining = data.length;
  while (remaining > 0u) {
    const CC_LONG chunk = remaining > (NSUInteger)UINT32_MAX ? UINT32_MAX : (CC_LONG)remaining;
    CC_SHA256_Update(&ctx, ptr, chunk);
    ptr += chunk;
    remaining -= (NSUInteger)chunk;
  }
  uint8_t digest[CC_SHA256_DIGEST_LENGTH];
  CC_SHA256_Final(digest, &ctx);
  return memcmp(digest, expected, 32u) == 0;
}

bool nv_asset_apple_url_allowed(NSURL * _Nullable url, bool allow_loopback) {
  if (url == nil || url.user != nil || url.password != nil) return false;
  NSString *scheme = url.scheme.lowercaseString;
  if ([scheme isEqualToString:@"https"]) {
    return nv_host_literal_allowed(url.host, allow_loopback);
  }
  if (allow_loopback && [scheme isEqualToString:@"http"]) {
    const char *utf8 = url.absoluteString.UTF8String;
    return utf8 != NULL && nv_asset_manifest_is_loopback_url(utf8, strlen(utf8)) &&
           nv_host_literal_allowed(url.host, true);
  }
  return false;
}

static NSString * _Nullable nv_asset_apple_cache_dir(void) {
  NSArray<NSString *> *paths =
      NSSearchPathForDirectoriesInDomains(NSCachesDirectory, NSUserDomainMask, YES);
  NSString *base = paths.firstObject ?: NSTemporaryDirectory();
  if (base.length == 0u) return nil;
  return [base stringByAppendingPathComponent:@"nv-assets-cache"];
}

static NvCachedAppleManifest *nv_asset_apple_cached_manifest_for_root(NSString *root) {
  static NSMutableDictionary<NSString *, NvCachedAppleManifest *> *cache = nil;
  static NSObject *lock = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    cache = [NSMutableDictionary new];
    lock = [NSObject new];
  });

  @synchronized(lock) {
    NvCachedAppleManifest *existing = cache[root];
    if (existing != nil) return existing;
  }

  NSData *manifest_data = nil;
  NSFileManager *fm = NSFileManager.defaultManager;
  NSString *direct = [root stringByAppendingPathComponent:@"assets.nvmanifest"];
  if ([fm isReadableFileAtPath:direct]) {
    manifest_data = [NSData dataWithContentsOfFile:direct
                                           options:NSDataReadingMappedIfSafe
                                             error:nil];
  } else {
    NSString *parent = root.stringByDeletingLastPathComponent;
    if (parent.length > 0u) {
      NSString *sibling = [parent stringByAppendingPathComponent:@"assets.nvmanifest"];
      if ([fm isReadableFileAtPath:sibling]) {
        manifest_data = [NSData dataWithContentsOfFile:sibling
                                               options:NSDataReadingMappedIfSafe
                                                 error:nil];
      }
    }
  }

  NvCachedAppleManifest *entry = [NvCachedAppleManifest new];
  if (manifest_data.length > 0u &&
      nv_asset_manifest_parse((const uint8_t *)manifest_data.bytes, manifest_data.length,
                              &entry->_view)) {
    entry->_data = manifest_data;
    entry->_valid = true;
  }

  @synchronized(lock) {
    if (cache.count >= kNvRemoteManifestCacheMaxRoots) {
      [cache removeAllObjects];
    }
    cache[root] = entry;
  }
  return entry;
}

@implementation NvAssetRemoteHttpDelegate
- (void)URLSession:(NSURLSession *)session
              task:(NSURLSessionTask *)task
willPerformHTTPRedirection:(NSHTTPURLResponse *)response
        newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest * _Nullable))completionHandler {
  (void)session;
  NSString *prevScheme =
      response.URL.scheme.lowercaseString ?: task.currentRequest.URL.scheme.lowercaseString;
  NSString *nextScheme = request.URL.scheme.lowercaseString;
  if ([prevScheme isEqualToString:@"https"] && ![nextScheme isEqualToString:@"https"]) {
    completionHandler(nil);
    return;
  }
  NSNumber *allowLoopback = objc_getAssociatedObject(task, @selector(taskDescription));
  NSNumber *hops = objc_getAssociatedObject(task, @selector(willPerformHTTPRedirection));
  const uint32_t nextHop = hops ? (hops.unsignedIntValue + 1u) : 1u;
  if (nextHop > kNvRemoteAssetMaxRedirects ||
      !nv_asset_apple_url_allowed(request.URL, allowLoopback.boolValue)) {
    completionHandler(nil);
    return;
  }
  objc_setAssociatedObject(task, @selector(willPerformHTTPRedirection), @(nextHop),
                           OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  completionHandler(request);
}
@end

NSURLSession *nv_asset_apple_remote_session(void) {
  static NSURLSession *session = nil;
  static NvAssetRemoteHttpDelegate *delegate = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
    cfg.timeoutIntervalForRequest = 10.0;
    cfg.timeoutIntervalForResource = 20.0;
    delegate = [NvAssetRemoteHttpDelegate new];
    session = [NSURLSession sessionWithConfiguration:cfg delegate:delegate delegateQueue:nil];
  });
  return session;
}

NSData * _Nullable nv_asset_apple_read_remote_in_root(NSString * _Nullable root,
                                                      const char * _Nullable uri, size_t len,
                                                      uint64_t max_bytes) {
  if (root.length == 0u || uri == NULL || len == 0u) return nil;
  size_t rel_len = 0u;
  const char *rel = nv_asset_strip_scheme(uri, len, &rel_len);
  if (rel == NULL) return nil;
  char *decoded = (char *)malloc(rel_len + 1u);
  if (decoded == NULL) return nil;
  const NvAssetStatus st = nv_asset_decode_relative(rel, rel_len, decoded, rel_len + 1u);
  const size_t decoded_len = (st == NV_ASSET_OK) ? strlen(decoded) : 0u;
  if (st != NV_ASSET_OK || decoded_len == 0u) {
    free(decoded);
    return nil;
  }

  NvCachedAppleManifest *cached_manifest = nv_asset_apple_cached_manifest_for_root(root);
  NvAssetManifestEntryView entry;
  const bool found = cached_manifest->_valid &&
                     nv_asset_manifest_lookup(&cached_manifest->_view, decoded, decoded_len,
                                              &entry);
  free(decoded);
  if (!found || (entry.flags & NV_ASSET_FLAG_REMOTE) == 0u || entry.size > max_bytes) return nil;

  char sha_hex[65];
  nv_asset_manifest_format_sha256_hex(entry.sha256, sha_hex);
  NSString *cache_dir = nv_asset_apple_cache_dir();
  NSString *cache_file =
      cache_dir ? [cache_dir stringByAppendingPathComponent:[NSString stringWithUTF8String:sha_hex]]
                : nil;
  if (cache_file.length > 0u) {
    NSData *cached = [NSData dataWithContentsOfFile:cache_file];
    if (cached.length > 0u && (uint64_t)cached.length <= max_bytes &&
        nv_asset_apple_sha256_matches(cached, entry.sha256)) {
      return cached;
    }
    if (cached != nil) {
      [NSFileManager.defaultManager removeItemAtPath:cache_file error:nil];
    }
  }

  size_t base_len = 0u;
  const char *base_url = nv_asset_manifest_base_url(&cached_manifest->_view, &base_len);
  const bool allow_loopback = nv_asset_manifest_is_loopback_url(base_url, base_len);
  char url_buf[8192];
  size_t url_len = 0u;
  if (!nv_asset_manifest_format_remote_url(&cached_manifest->_view, &entry, url_buf,
                                           sizeof(url_buf), &url_len)) {
    return nil;
  }
  NSString *url_str =
      [[NSString alloc] initWithBytes:url_buf length:url_len encoding:NSUTF8StringEncoding];
  NSURL *url = url_str ? [NSURL URLWithString:url_str] : nil;
  if (!nv_asset_apple_url_allowed(url, allow_loopback)) return nil;

  NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:url
                                                     cachePolicy:NSURLRequestReloadIgnoringLocalCacheData
                                                 timeoutInterval:10.0];
  __block NSData *fetched = nil;
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  NSURLSessionDataTask *task = [nv_asset_apple_remote_session()
      dataTaskWithRequest:req
        completionHandler:^(NSData *data, NSURLResponse *resp, NSError *err) {
          if (!err && [resp isKindOfClass:[NSHTTPURLResponse class]]) {
            NSHTTPURLResponse *http = (NSHTTPURLResponse *)resp;
            if (http.statusCode >= 200 && http.statusCode < 300 && data.length > 0u &&
                (uint64_t)data.length <= max_bytes &&
                nv_asset_apple_sha256_matches(data, entry.sha256)) {
              fetched = data;
            }
          }
          dispatch_semaphore_signal(sem);
        }];
  objc_setAssociatedObject(task, @selector(taskDescription), @(allow_loopback),
                           OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  [task resume];
  if (dispatch_semaphore_wait(
          sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(20.0 * (double)NSEC_PER_SEC))) != 0) {
    [task cancel];
    return nil;
  }

  if (fetched != nil && cache_dir.length > 0u && cache_file.length > 0u) {
    [NSFileManager.defaultManager createDirectoryAtPath:cache_dir
                            withIntermediateDirectories:YES
                                             attributes:nil
                                                  error:nil];
    [fetched writeToFile:cache_file atomically:YES];
  }
  return fetched;
}
