/* Header-only Apple (macOS + iOS) `NVAM0001` manifest fallback for `asset://<rel>`:
 * on local bundle miss, looks up `assets.nvmanifest` in `root` or its parent directory,
 * checks `NSCachesDirectory/nv-assets-cache/<sha256_hex>` (re-verifying `CC_SHA256`), else
 * fetches `<base_url>/<sha256_hex>/<rel>` via `NSURLSession` (HTTPS-only except loopback dev,
 * enforced across redirects), verifies `CC_SHA256`, and writes atomically to `NSCachesDirectory`.
 * Objective-C with ARC only. */
#ifndef NV_ASSET_APPLE_REMOTE_H
#define NV_ASSET_APPLE_REMOTE_H

#import <CommonCrypto/CommonDigest.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>

#include "manifest.h"
#include "path.h"

NS_ASSUME_NONNULL_BEGIN

static inline bool nv_asset_apple_sha256_matches(NSData * _Nullable data, const uint8_t *expected) {
  if (data == nil) return false;
  uint8_t digest[CC_SHA256_DIGEST_LENGTH];
  CC_SHA256(data.bytes, (CC_LONG)data.length, digest);
  return memcmp(digest, expected, 32u) == 0;
}

static inline bool nv_asset_apple_url_allowed(NSURL * _Nullable url, bool allow_loopback) {
  if (url == nil) return false;
  NSString *scheme = url.scheme.lowercaseString;
  if ([scheme isEqualToString:@"https"]) return true;
  if (allow_loopback && [scheme isEqualToString:@"http"]) {
    const char *utf8 = url.absoluteString.UTF8String;
    return utf8 != NULL && nv_asset_manifest_is_loopback_url(utf8, strlen(utf8));
  }
  return false;
}

static inline NSString * _Nullable nv_asset_apple_cache_dir(void) {
  NSArray<NSString *> *paths = NSSearchPathForDirectoriesInDomains(NSCachesDirectory, NSUserDomainMask, YES);
  NSString *base = paths.firstObject ?: NSTemporaryDirectory();
  if (base.length == 0u) return nil;
  return [base stringByAppendingPathComponent:@"nv-assets-cache"];
}

static inline NSData * _Nullable nv_asset_apple_load_manifest_for_root(NSString * _Nullable root) {
  if (root.length == 0u) return nil;
  NSFileManager *fm = NSFileManager.defaultManager;
  NSString *direct = [root stringByAppendingPathComponent:@"assets.nvmanifest"];
  if ([fm isReadableFileAtPath:direct]) {
    return [NSData dataWithContentsOfFile:direct options:NSDataReadingMappedIfSafe error:nil];
  }
  NSString *parent = root.stringByDeletingLastPathComponent;
  if (parent.length > 0u) {
    NSString *sibling = [parent stringByAppendingPathComponent:@"assets.nvmanifest"];
    if ([fm isReadableFileAtPath:sibling]) {
      return [NSData dataWithContentsOfFile:sibling options:NSDataReadingMappedIfSafe error:nil];
    }
  }
  return nil;
}

@interface NvAssetRemoteHttpDelegate : NSObject <NSURLSessionTaskDelegate>
@end

#ifndef NV_ASSET_APPLE_REMOTE_DELEGATE_DEFINED
#define NV_ASSET_APPLE_REMOTE_DELEGATE_DEFINED
@implementation NvAssetRemoteHttpDelegate
- (void)URLSession:(NSURLSession *)session
              task:(NSURLSessionTask *)task
willPerformHTTPRedirection:(NSHTTPURLResponse *)response
        newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest * _Nullable))completionHandler {
  (void)session;
  (void)response;
  NSNumber *allowLoopback = objc_getAssociatedObject(task, @selector(taskDescription));
  NSNumber *hops = objc_getAssociatedObject(task, @selector(willPerformHTTPRedirection));
  const uint32_t nextHop = hops ? (hops.unsignedIntValue + 1u) : 1u;
  if (nextHop > 5u || !nv_asset_apple_url_allowed(request.URL, allowLoopback.boolValue)) {
    completionHandler(nil);
    return;
  }
  objc_setAssociatedObject(task, @selector(willPerformHTTPRedirection), @(nextHop),
                           OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  completionHandler(request);
}
@end
#endif

static inline NSURLSession *nv_asset_apple_remote_session(void) {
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

/* Resolves a remote-flagged `asset://<rel>` via `assets.nvmanifest` beside `root`, verifying
 * `CC_SHA256` and caching atomically under `NSCachesDirectory/nv-assets-cache/<sha256_hex>`. */
static inline NSData * _Nullable nv_asset_apple_read_remote_in_root(NSString * _Nullable root,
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

  NSData *manifest_data = nv_asset_apple_load_manifest_for_root(root);
  NvAssetManifestView view;
  NvAssetManifestEntryView entry;
  const bool found = manifest_data.length > 0u &&
                     nv_asset_manifest_parse((const uint8_t *)manifest_data.bytes, manifest_data.length, &view) &&
                     nv_asset_manifest_lookup(&view, decoded, decoded_len, &entry);
  free(decoded);
  if (!found || (entry.flags & NV_ASSET_FLAG_REMOTE) == 0u || entry.size > max_bytes) return nil;

  char sha_hex[65];
  nv_asset_manifest_format_sha256_hex(entry.sha256, sha_hex);
  NSString *cache_dir = nv_asset_apple_cache_dir();
  NSString *cache_file = cache_dir ? [cache_dir stringByAppendingPathComponent:[NSString stringWithUTF8String:sha_hex]] : nil;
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
  const char *base_url = nv_asset_manifest_base_url(&view, &base_len);
  const bool allow_loopback = nv_asset_manifest_is_loopback_url(base_url, base_len);
  char url_buf[8192];
  size_t url_len = 0u;
  if (!nv_asset_manifest_format_remote_url(&view, &entry, url_buf, sizeof(url_buf), &url_len)) return nil;
  NSString *url_str = [[NSString alloc] initWithBytes:url_buf length:url_len encoding:NSUTF8StringEncoding];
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
  if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(20.0 * (double)NSEC_PER_SEC))) != 0) {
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

NS_ASSUME_NONNULL_END

#endif /* NV_ASSET_APPLE_REMOTE_H */
