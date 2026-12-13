#import "nv/assets/apple/core.h"

#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import "../../../cxx/include/nv/assets/apple.h"

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

int32_t nv_assets_apple_root(nv_assets_apple_bytes_cb on_root, void *ctx) {
  if (on_root == NULL) return NV_ASSET_INVALID_URI;
  @autoreleasepool {
    NSString *root = nv_asset_apple_root();
    const char *utf8 = root.UTF8String;
    if (utf8 == NULL) return NV_ASSET_NOT_FOUND;
    on_root(ctx, (const uint8_t *)utf8, strlen(utf8));
    return NV_ASSET_OK;
  }
}

int32_t nv_assets_apple_read(const char *root, size_t root_len, const char *uri, size_t uri_len, uint64_t max_bytes,
                             uint64_t *size_out, nv_assets_apple_bytes_cb on_bytes, void *ctx) {
  if (on_bytes == NULL || uri == NULL) return NV_ASSET_INVALID_URI;
  @autoreleasepool {
    NSString *base = root ? [[NSString alloc] initWithBytes:root length:root_len encoding:NSUTF8StringEncoding]
                          : nv_asset_apple_root();
    NvAssetStatus status = NV_ASSET_OK;
    NSData *data = nv_asset_apple_read_in_root(base, uri, uri_len, max_bytes, &status, size_out);
    if (data == nil) return status;
    on_bytes(ctx, (const uint8_t *)data.bytes, data.length);
    return NV_ASSET_OK;
  }
}

int32_t nv_assets_apple_register_font_bytes(const uint8_t *bytes, size_t len) {
  if (bytes == NULL || len == 0u) return 0;
  @autoreleasepool {
    NSData *data = [NSData dataWithBytes:bytes length:len];
    CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)data);
    if (provider == NULL) return 0;
    CGFontRef font = CGFontCreateWithDataProvider(provider);
    CGDataProviderRelease(provider);
    if (font == NULL) return 0;
    CFErrorRef err = NULL;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    const bool ok = CTFontManagerRegisterGraphicsFont(font, &err);
#pragma clang diagnostic pop
    CGFontRelease(font);
    if (ok) return 1;
    bool already_registered = false;
    if (err != NULL) {
      already_registered = (CFErrorGetCode(err) == kCTFontManagerErrorAlreadyRegistered);
      CFRelease(err);
    }
    return already_registered ? 1 : 0;
  }
}
