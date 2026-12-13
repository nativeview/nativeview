/* Apple (macOS + iOS) `NVAM0001` manifest fallback declarations for `asset://<rel>`.
 *
 * Implementations live in `NativeViewAppleImageCore/remote_asset.m` so no Objective-C
 * `@implementation` is emitted into headers or duplicated across translation units.
 * Objective-C with ARC only. */
#ifndef NV_ASSET_APPLE_REMOTE_H
#define NV_ASSET_APPLE_REMOTE_H

#import <Foundation/Foundation.h>

#include "manifest.h"
#include "path.h"

NS_ASSUME_NONNULL_BEGIN

@interface NvAssetRemoteHttpDelegate : NSObject <NSURLSessionTaskDelegate>
@end

/* Computes SHA-256 over `data` in `CC_LONG` chunks and compares against 32-byte `expected`. */
bool nv_asset_apple_sha256_matches(NSData * _Nullable data, const uint8_t *expected);

/* Validates scheme, userinfo, and non-global IP literals (RFC1918, link-local, loopback unless
 * `allow_loopback`, IPv6 unique-local/link-local/IPv4-mapped). */
bool nv_asset_apple_url_allowed(NSURL * _Nullable url, bool allow_loopback);

/* Shared ephemeral `NSURLSession` enforcing redirect hop limits, SSRF checks, and no
 * `https://` -> `http://` downgrade on redirects. */
NSURLSession *nv_asset_apple_remote_session(void);

/* Resolves a remote-flagged `asset://<rel>` via cached `assets.nvmanifest` beside `root`,
 * verifying `CC_SHA256` and caching atomically under `NSCachesDirectory/nv-assets-cache/<sha256>`. */
NSData * _Nullable nv_asset_apple_read_remote_in_root(NSString * _Nullable root,
                                                      const char * _Nullable uri, size_t len,
                                                      uint64_t max_bytes);

NS_ASSUME_NONNULL_END

#endif /* NV_ASSET_APPLE_REMOTE_H */
