#import "nv/clipboard/apple/core.h"
#if defined(__has_include) && __has_include("../../../cxx/include/nv/clipboard/nv_clipboard_policy.generated.h")
#include "../../../cxx/include/nv/clipboard/nv_clipboard_policy.generated.h"
#else
#include "nv_clipboard_policy.generated.h"
#endif

#if !__has_feature(objc_arc)
#error "core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import <UIKit/UIKit.h>
#define NV_CLIP_HAS_UIPASTEBOARD 1
#endif

#include <stdlib.h>
#include <string.h>

#if defined(__has_include) && __has_include(<nv/generated/nv_wire_c11.generated.h>)
#include <nv/generated/nv_wire_c11.generated.h>
#elif defined(__OBJC__)
@import CNvAbi;
#else
#include <nv/generated/nv_wire_c11.generated.h>
#endif

#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)

static NSString * _Nullable nsstring_from_utf8_no_nul(
    const uint8_t * _Nullable bytes, size_t len, int32_t *out_err) {
  if (bytes == NULL && len > 0u) {
    *out_err = NV_CLIP_APPLE_INVALID_ARG;
    return nil;
  }
  if (len == 0u) {
    *out_err = NV_CLIP_APPLE_OK;
    return @"";
  }
  if (memchr(bytes, 0, len) != NULL) {
    *out_err = NV_CLIP_APPLE_INVALID_ARG;
    return nil;
  }
  NSString *str = [[NSString alloc] initWithBytes:bytes
                                           length:(NSUInteger)len
                                         encoding:NSUTF8StringEncoding];
  if (str == nil) {
    *out_err = NV_CLIP_APPLE_INVALID_ARG;
    return nil;
  }
  *out_err = NV_CLIP_APPLE_OK;
  return str;
}

#if TARGET_OS_OSX
static NSPasteboard * _Nullable resolve_pasteboard(
    const uint8_t * _Nullable pb_name, size_t pb_name_len, int32_t *out_err) {
  if (pb_name != NULL && pb_name_len > 0u) {
    NSString *ns_name = nsstring_from_utf8_no_nul(pb_name, pb_name_len, out_err);
    if (*out_err != NV_CLIP_APPLE_OK) return nil;
    NSPasteboard *pb = [NSPasteboard pasteboardWithName:ns_name];
    if (pb == nil) *out_err = NV_CLIP_APPLE_UNSUPPORTED;
    return pb;
  }
  *out_err = NV_CLIP_APPLE_OK;
  NSPasteboard *pb = [NSPasteboard generalPasteboard];
  if (pb == nil) *out_err = NV_CLIP_APPLE_UNSUPPORTED;
  return pb;
}
#else
static UIPasteboard * _Nullable resolve_pasteboard(
    const uint8_t * _Nullable pb_name, size_t pb_name_len, int32_t *out_err) {
  if (pb_name != NULL && pb_name_len > 0u) {
    NSString *ns_name = nsstring_from_utf8_no_nul(pb_name, pb_name_len, out_err);
    if (*out_err != NV_CLIP_APPLE_OK) return nil;
    UIPasteboard *pb = [UIPasteboard pasteboardWithName:ns_name create:YES];
    if (pb == nil) *out_err = NV_CLIP_APPLE_UNSUPPORTED;
    return pb;
  }
  *out_err = NV_CLIP_APPLE_OK;
  UIPasteboard *pb = [UIPasteboard generalPasteboard];
  if (pb == nil) *out_err = NV_CLIP_APPLE_UNSUPPORTED;
  return pb;
}
#endif

static int32_t emit_nsstring_utf8(
    NSString * _Nonnull str, nv_clip_apple_bytes_cb _Nonnull on_bytes, void * _Nullable ctx) {
  if (str.length == 0u) {
    static const uint8_t kEmpty = 0u;
    on_bytes(ctx, &kEmpty, 0u);
    return NV_CLIP_APPLE_OK;
  }
  const NSUInteger byte_len = [str lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
  if (byte_len == 0u) {
    return NV_CLIP_APPLE_CODEC;
  }

  uint8_t stack_buf[4096];
  uint8_t *buf = stack_buf;
  uint8_t *heap_buf = NULL;
  if (byte_len > sizeof(stack_buf)) {
    heap_buf = (uint8_t *)malloc((size_t)byte_len);
    if (heap_buf == NULL) {
      return NV_CLIP_APPLE_INTERNAL_ERROR;
    }
    buf = heap_buf;
  }

  NSUInteger used = 0u;
  NSRange remaining = NSMakeRange(0u, 0u);
  const BOOL ok = [str getBytes:buf
                      maxLength:byte_len
                     usedLength:&used
                       encoding:NSUTF8StringEncoding
                        options:0
                          range:NSMakeRange(0u, str.length)
                 remainingRange:&remaining];
  if (!ok || remaining.length != 0u) {
    free(heap_buf);
    return NV_CLIP_APPLE_CODEC;
  }

  on_bytes(ctx, buf, (size_t)used);
  free(heap_buf);
  return NV_CLIP_APPLE_OK;
}

#endif /* TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD) */

int32_t nv_clip_apple_read_text(
    const uint8_t *pb_name, size_t pb_name_len, nv_clip_apple_bytes_cb on_bytes, void *ctx) {
  if (on_bytes == NULL) return NV_CLIP_APPLE_INVALID_ARG;
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSString *str = [pb stringForType:NSPasteboardTypeString];
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    if (!pb.hasStrings) return NV_CLIP_APPLE_OK_NONE;
    NSString *str = pb.string;
#endif
    if (str == nil) return NV_CLIP_APPLE_OK_NONE;
    return emit_nsstring_utf8(str, on_bytes, ctx);
  }
#else
  (void)pb_name; (void)pb_name_len; (void)ctx;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_write_text(
    const uint8_t *pb_name, size_t pb_name_len, const uint8_t *text, size_t text_len) {
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
    NSString *ns = nsstring_from_utf8_no_nul(text, text_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    [pb clearContents];
    return [pb setString:ns forType:NSPasteboardTypeString] ? NV_CLIP_APPLE_OK : NV_CLIP_APPLE_IO_ERROR;
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    pb.string = ns;
    return NV_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len; (void)text; (void)text_len;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_has_text(const uint8_t *pb_name, size_t pb_name_len, uint8_t *out_has) {
  if (out_has == NULL) return NV_CLIP_APPLE_INVALID_ARG;
  *out_has = 0u;
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSString *str = [pb stringForType:NSPasteboardTypeString];
    *out_has = (str != nil && str.length > 0u) ? 1u : 0u;
    return NV_CLIP_APPLE_OK;
#else
    /* Use `hasStrings` ONLY on iOS/visionOS: reading `pb.string` triggers the iOS 16+ paste prompt. */
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    *out_has = (pb.hasStrings == YES) ? 1u : 0u;
    return NV_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_clear(const uint8_t *pb_name, size_t pb_name_len) {
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    [pb clearContents];
    return NV_CLIP_APPLE_OK;
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    pb.items = @[];
    return NV_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

void nv_clip_apple_release_named(const uint8_t *pb_name, size_t pb_name_len) {
#if TARGET_OS_OSX
  if (pb_name == NULL || pb_name_len == 0u) return;
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err == NV_CLIP_APPLE_OK && pb != nil) [pb releaseGlobally];
  }
#else
  (void)pb_name; (void)pb_name_len;
#endif
}

#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)

static NSString * _Nullable uti_for_format(uint8_t format) {
  switch (format) {
    case NV_CLIP_APPLE_FMT_PLAIN_TEXT:
#if TARGET_OS_OSX
      return NSPasteboardTypeString;
#else
      return @"public.utf8-plain-text";
#endif
    case NV_CLIP_APPLE_FMT_HTML:
#if TARGET_OS_OSX
      return NSPasteboardTypeHTML;
#else
      return @"public.html";
#endif
    case NV_CLIP_APPLE_FMT_RTF:
#if TARGET_OS_OSX
      return NSPasteboardTypeRTF;
#else
      return @"public.rtf";
#endif
    case NV_CLIP_APPLE_FMT_IMAGE_PNG:
#if TARGET_OS_OSX
      return NSPasteboardTypePNG;
#else
      return @"public.png";
#endif
    case NV_CLIP_APPLE_FMT_FILE_LIST:
#if TARGET_OS_OSX
      return NSPasteboardTypeFileURL;
#else
      return @"public.file-url";
#endif
    default:
      return nil;
  }
}

size_t nv_clip_apple_max_file_list_count(void) {
  return (size_t)NV_CLIPBOARD_MAX_FILE_LIST_COUNT;
}

static int is_valid_png_bytes(const uint8_t * _Nullable bytes, size_t len) {
  return bytes != NULL && len >= (size_t)NV_CLIPBOARD_PNG_SIGNATURE_COUNT &&
         len <= (size_t)NV_CLIPBOARD_MAX_IMAGE_PNG_BYTES &&
         memcmp(bytes, NV_CLIPBOARD_PNG_SIGNATURE, (size_t)NV_CLIPBOARD_PNG_SIGNATURE_COUNT) == 0;
}

static int is_strict_file_uri_bytes(const uint8_t *s, size_t len) {
  for (size_t i = 0u; i < len; ++i) {
    const uint8_t c = s[i];
    if (c <= 0x20u || c >= 0x7Fu) return 0;
    if (c == '%') {
      if (i + 2u >= len || !nv_c11_is_ascii_hex(s[i + 1u]) || !nv_c11_is_ascii_hex(s[i + 2u])) {
        return 0;
      }
      if (s[i + 1u] == '0' && s[i + 2u] == '0') return 0;
      i += 2u;
    }
  }
  return 1;
}

static int32_t append_file_url_path(NSURL * _Nullable url, NSMutableData * _Nonnull buf, NSUInteger * _Nonnull count) {
  if (url == nil || !url.isFileURL) return NV_CLIP_APPLE_OK;
  NSString *host = url.host;
  if (host.length > 0u && [host caseInsensitiveCompare:@"localhost"] != NSOrderedSame) {
    return NV_CLIP_APPLE_CODEC;
  }
  if ([url.absoluteString rangeOfString:@"%00"].length > 0u) return NV_CLIP_APPLE_CODEC;
  NSString *path = [url.path precomposedStringWithCanonicalMapping];
  if (path == nil || path.length == 0u) return NV_CLIP_APPLE_OK;
  if (++(*count) > (NSUInteger)NV_CLIPBOARD_MAX_FILE_LIST_COUNT) return NV_CLIP_APPLE_CODEC;
  NSData *utf8 = [path dataUsingEncoding:NSUTF8StringEncoding];
  if (utf8 == nil || utf8.length == 0u || memchr(utf8.bytes, 0, (size_t)utf8.length) != NULL) {
    return NV_CLIP_APPLE_CODEC;
  }
  [buf appendData:utf8];
  const uint8_t nul = 0u;
  [buf appendBytes:&nul length:1u];
  return NV_CLIP_APPLE_OK;
}

static int32_t emit_nsdata_bytes(
    NSData * _Nonnull data, nv_clip_apple_bytes_cb _Nonnull on_bytes, void * _Nullable ctx) {
  const NSUInteger len = data.length;
  if (len == 0u) {
    static const uint8_t kEmpty = 0u;
    on_bytes(ctx, &kEmpty, 0u);
    return NV_CLIP_APPLE_OK;
  }
  on_bytes(ctx, (const uint8_t *)data.bytes, (size_t)len);
  return NV_CLIP_APPLE_OK;
}

#endif

int32_t nv_clip_apple_read_format(
    const uint8_t *pb_name, size_t pb_name_len, uint8_t format, nv_clip_apple_bytes_cb on_bytes, void *ctx) {
  if (on_bytes == NULL) return NV_CLIP_APPLE_INVALID_ARG;
  if (format == NV_CLIP_APPLE_FMT_PLAIN_TEXT) {
    return nv_clip_apple_read_text(pb_name, pb_name_len, on_bytes, ctx);
  }
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  NSString *uti = uti_for_format(format);
  if (uti == nil) return NV_CLIP_APPLE_INVALID_ARG;
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    if (format == NV_CLIP_APPLE_FMT_HTML) {
      NSString *str = [pb stringForType:uti];
      if (str != nil) return emit_nsstring_utf8(str, on_bytes, ctx);
    }
    NSData *data = [pb dataForType:uti];
    if (data == nil) return NV_CLIP_APPLE_OK_NONE;
    return emit_nsdata_bytes(data, on_bytes, ctx);
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSData *data = [pb dataForPasteboardType:uti];
    if (data != nil) return emit_nsdata_bytes(data, on_bytes, ctx);
    id val = [pb valueForPasteboardType:uti];
    if ([val isKindOfClass:[NSString class]]) {
      return emit_nsstring_utf8((NSString *)val, on_bytes, ctx);
    }
    return NV_CLIP_APPLE_OK_NONE;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len; (void)format; (void)ctx;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_write_rich(
    const uint8_t *pb_name, size_t pb_name_len,
    const uint8_t *plain, size_t plain_len, uint8_t has_plain,
    const uint8_t *html, size_t html_len, uint8_t has_html,
    const uint8_t *rtf, size_t rtf_len, uint8_t has_rtf) {
  if (!has_plain && !has_html && !has_rtf) return NV_CLIP_APPLE_INVALID_ARG;
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
    NSString *ns_plain = has_plain ? nsstring_from_utf8_no_nul(plain, plain_len, &err) : nil;
    if (err != NV_CLIP_APPLE_OK) return err;
    NSString *ns_html = has_html ? nsstring_from_utf8_no_nul(html, html_len, &err) : nil;
    if (err != NV_CLIP_APPLE_OK) return err;
    NSString *ns_rtf = has_rtf ? nsstring_from_utf8_no_nul(rtf, rtf_len, &err) : nil;
    if (err != NV_CLIP_APPLE_OK) return err;
    (void)ns_rtf;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSPasteboardItem *item = [[NSPasteboardItem alloc] init];
    if (has_plain && ![item setString:ns_plain forType:NSPasteboardTypeString]) return NV_CLIP_APPLE_IO_ERROR;
    if (has_html && ![item setString:ns_html forType:NSPasteboardTypeHTML]) return NV_CLIP_APPLE_IO_ERROR;
    if (has_rtf) {
      /* macOS `NSPasteboardItem` + `writeObjects:` serializes synchronously to `pboard`. */
      NSData *rtf_data = (rtf_len > 0u && rtf != NULL)
          ? [NSData dataWithBytesNoCopy:(void *)rtf length:(NSUInteger)rtf_len freeWhenDone:NO] : [NSData data];
      if (![item setData:rtf_data forType:NSPasteboardTypeRTF]) return NV_CLIP_APPLE_IO_ERROR;
    }
    [pb clearContents];
    return [pb writeObjects:@[ item ]] ? NV_CLIP_APPLE_OK : NV_CLIP_APPLE_IO_ERROR;
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSMutableDictionary<NSString *, id> *dict = [NSMutableDictionary dictionaryWithCapacity:3];
    if (has_plain) dict[@"public.utf8-plain-text"] = ns_plain;
    if (has_html) {
      dict[@"public.html"] = (html_len > 0u && html != NULL)
          ? [NSData dataWithBytes:html length:(NSUInteger)html_len] : [NSData data];
    }
    if (has_rtf) {
      dict[@"public.rtf"] = (rtf_len > 0u && rtf != NULL)
          ? [NSData dataWithBytes:rtf length:(NSUInteger)rtf_len] : [NSData data];
    }
    (void)ns_html;
    pb.items = @[ dict ];
    return NV_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len; (void)plain; (void)plain_len;
  (void)html; (void)html_len; (void)rtf; (void)rtf_len;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_has_format(
    const uint8_t *pb_name, size_t pb_name_len, uint8_t format, uint8_t *out_has) {
  if (out_has == NULL) return NV_CLIP_APPLE_INVALID_ARG;
  *out_has = 0u;
  if (format == NV_CLIP_APPLE_FMT_PLAIN_TEXT) {
    return nv_clip_apple_has_text(pb_name, pb_name_len, out_has);
  }
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  NSString *uti = uti_for_format(format);
  if (uti == nil) return NV_CLIP_APPLE_INVALID_ARG;
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    if (format == NV_CLIP_APPLE_FMT_IMAGE_PNG) {
      *out_has = ([pb availableTypeFromArray:@[ NSPasteboardTypePNG ]] != nil) ? 1u : 0u;
      return NV_CLIP_APPLE_OK;
    }
    if (format == NV_CLIP_APPLE_FMT_FILE_LIST) {
      *out_has = [pb canReadObjectForClasses:@[ [NSURL class] ]
                                     options:@{NSPasteboardURLReadingFileURLsOnlyKey : @YES}]
          ? 1u : 0u;
      return NV_CLIP_APPLE_OK;
    }
    NSData *data = [pb dataForType:uti];
    *out_has = (data != nil && data.length > 0u) ? 1u : 0u;
    return NV_CLIP_APPLE_OK;
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    if (format == NV_CLIP_APPLE_FMT_IMAGE_PNG) {
      *out_has = (pb.hasImages || [pb containsPasteboardTypes:@[ @"public.png" ]]) ? 1u : 0u;
      return NV_CLIP_APPLE_OK;
    }
    *out_has = [pb containsPasteboardTypes:@[ uti ]] ? 1u : 0u;
    return NV_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len; (void)format;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_read_image_png(
    const uint8_t *pb_name, size_t pb_name_len, nv_clip_apple_bytes_cb on_bytes, void *ctx) {
  if (on_bytes == NULL) return NV_CLIP_APPLE_INVALID_ARG;
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSData *data = [pb dataForType:NSPasteboardTypePNG];
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSData *data = [pb dataForPasteboardType:@"public.png"];
    if (data == nil && pb.image != nil) data = UIImagePNGRepresentation(pb.image);
#endif
    if (data == nil) return NV_CLIP_APPLE_OK_NONE;
    if (!is_valid_png_bytes((const uint8_t *)data.bytes, (size_t)data.length)) {
      return NV_CLIP_APPLE_CODEC;
    }
    return emit_nsdata_bytes(data, on_bytes, ctx);
  }
#else
  (void)pb_name; (void)pb_name_len; (void)ctx;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_write_image_png(
    const uint8_t *pb_name, size_t pb_name_len, const uint8_t *png, size_t png_len) {
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  if (!is_valid_png_bytes(png, png_len)) return NV_CLIP_APPLE_INVALID_ARG;
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    /* macOS `[NSPasteboard setData:forType:]` serializes to `pboard` synchronously — borrow without copy. */
    NSData *data = [NSData dataWithBytesNoCopy:(void *)png length:(NSUInteger)png_len freeWhenDone:NO];
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    [pb clearContents];
    return [pb setData:data forType:NSPasteboardTypePNG] ? NV_CLIP_APPLE_OK : NV_CLIP_APPLE_IO_ERROR;
#else
    /* iOS `UIPasteboard.items` may retain across XPC serialization; copy is forced here. */
    NSData *data = [NSData dataWithBytes:png length:(NSUInteger)png_len];
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    pb.items = @[ @{@"public.png" : data} ];
    return NV_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len; (void)png; (void)png_len;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_read_files(
    const uint8_t *pb_name, size_t pb_name_len, nv_clip_apple_bytes_cb on_bytes, void *ctx) {
  if (on_bytes == NULL) return NV_CLIP_APPLE_INVALID_ARG;
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NV_CLIP_APPLE_OK;
    NSMutableData *buf = [NSMutableData data];
    NSUInteger count = 0u;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSArray *objs = [pb readObjectsForClasses:@[ [NSURL class] ]
                                      options:@{NSPasteboardURLReadingFileURLsOnlyKey : @YES}];
    for (id obj in objs) {
      if (![obj isKindOfClass:[NSURL class]]) continue;
      int32_t st = append_file_url_path((NSURL *)obj, buf, &count);
      if (st != NV_CLIP_APPLE_OK) return st;
    }
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    for (NSDictionary<NSString *, id> *item in pb.items) {
      id val = item[@"public.file-url"];
      NSURL *url = nil;
      if ([val isKindOfClass:[NSURL class]]) {
        url = (NSURL *)val;
      } else if ([val isKindOfClass:[NSData class]]) {
        NSString *s = [[NSString alloc] initWithData:(NSData *)val encoding:NSUTF8StringEncoding];
        if (s != nil) url = [NSURL URLWithString:s];
      } else if ([val isKindOfClass:[NSString class]]) {
        url = [NSURL URLWithString:(NSString *)val];
      }
      int32_t st = append_file_url_path(url, buf, &count);
      if (st != NV_CLIP_APPLE_OK) return st;
    }
#endif
    if (count == 0u) return NV_CLIP_APPLE_OK_NONE;
    return emit_nsdata_bytes(buf, on_bytes, ctx);
  }
#else
  (void)pb_name; (void)pb_name_len; (void)ctx;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_clip_apple_write_files(
    const uint8_t *pb_name, size_t pb_name_len, const uint8_t *nul_paths, size_t total_len) {
  if (nul_paths == NULL || total_len == 0u) return NV_CLIP_APPLE_INVALID_ARG;
#if TARGET_OS_OSX || defined(NV_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    NSMutableArray<NSURL *> *urls = [NSMutableArray array];
    size_t i = 0u;
    while (i < total_len) {
      const uint8_t *nul = (const uint8_t *)memchr(nul_paths + i, 0, total_len - i);
      const size_t end = (nul != NULL) ? (size_t)(nul - nul_paths) : total_len;
      const size_t seg_len = end - i;
      if (seg_len == 0u || urls.count >= (NSUInteger)NV_CLIPBOARD_MAX_FILE_LIST_COUNT) {
        return NV_CLIP_APPLE_INVALID_ARG;
      }
      int32_t err = NV_CLIP_APPLE_OK;
      NSString *entry = nsstring_from_utf8_no_nul(nul_paths + i, seg_len, &err);
      if (err != NV_CLIP_APPLE_OK || entry == nil) return NV_CLIP_APPLE_INVALID_ARG;
      NSURL *url = nil;
      if (entry.length >= 7u &&
          [entry compare:@"file://" options:NSCaseInsensitiveSearch range:NSMakeRange(0u, 7u)] == NSOrderedSame) {
        if (!is_strict_file_uri_bytes(nul_paths + i, seg_len)) return NV_CLIP_APPLE_INVALID_ARG;
        url = [NSURL URLWithString:entry];
        NSString *host = url.host;
        NSData *p_utf8 = url.path != nil ? [url.path dataUsingEncoding:NSUTF8StringEncoding] : nil;
        if (url == nil || !url.isFileURL || p_utf8 == nil || p_utf8.length == 0u ||
            (host.length > 0u && [host caseInsensitiveCompare:@"localhost"] != NSOrderedSame) ||
            memchr(p_utf8.bytes, 0, (size_t)p_utf8.length) != NULL) {
          return NV_CLIP_APPLE_INVALID_ARG;
        }
      } else {
        url = [NSURL fileURLWithPath:entry];
        if (url == nil) return NV_CLIP_APPLE_INVALID_ARG;
      }
      [urls addObject:url];
      i = (end < total_len) ? (end + 1u) : total_len;
    }
    if (urls.count == 0u) return NV_CLIP_APPLE_INVALID_ARG;
    int32_t err = NV_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    [pb clearContents];
    return [pb writeObjects:urls] ? NV_CLIP_APPLE_OK : NV_CLIP_APPLE_IO_ERROR;
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NV_CLIP_APPLE_OK) return err;
    NSMutableArray<NSDictionary<NSString *, id> *> *items =
        [NSMutableArray arrayWithCapacity:urls.count];
    for (NSURL *url in urls) {
      NSData *d = [url.absoluteString dataUsingEncoding:NSUTF8StringEncoding];
      if (d != nil) [items addObject:@{@"public.file-url" : d}];
    }
    pb.items = items;
    return NV_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name; (void)pb_name_len;
  return NV_CLIP_APPLE_UNSUPPORTED;
#endif
}
