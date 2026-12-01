#import "nve_clipboard_apple_core.h"

#if !__has_feature(objc_arc)
#error "nve_clipboard_apple_core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import <UIKit/UIKit.h>
#define NVE_CLIP_HAS_UIPASTEBOARD 1
#endif

#include <stdlib.h>
#include <string.h>

#if TARGET_OS_OSX || defined(NVE_CLIP_HAS_UIPASTEBOARD)

static NSString * _Nullable nsstring_from_utf8_no_nul(
    const uint8_t * _Nullable bytes,
    size_t len,
    int32_t *out_err) {
  if (bytes == NULL && len > 0u) {
    *out_err = NVE_CLIP_APPLE_INVALID_ARG;
    return nil;
  }
  if (len == 0u) {
    *out_err = NVE_CLIP_APPLE_OK;
    return @"";
  }
  if (memchr(bytes, 0, len) != NULL) {
    *out_err = NVE_CLIP_APPLE_INVALID_ARG;
    return nil;
  }
  NSString *str = [[NSString alloc] initWithBytes:bytes
                                           length:(NSUInteger)len
                                         encoding:NSUTF8StringEncoding];
  if (str == nil) {
    *out_err = NVE_CLIP_APPLE_INVALID_ARG;
    return nil;
  }
  *out_err = NVE_CLIP_APPLE_OK;
  return str;
}

#if TARGET_OS_OSX
static NSPasteboard * _Nullable resolve_pasteboard(
    const uint8_t * _Nullable pb_name,
    size_t pb_name_len,
    int32_t *out_err) {
  if (pb_name != NULL && pb_name_len > 0u) {
    NSString *ns_name = nsstring_from_utf8_no_nul(pb_name, pb_name_len, out_err);
    if (*out_err != NVE_CLIP_APPLE_OK) return nil;
    NSPasteboard *pb = [NSPasteboard pasteboardWithName:ns_name];
    if (pb == nil) *out_err = NVE_CLIP_APPLE_UNSUPPORTED;
    return pb;
  }
  *out_err = NVE_CLIP_APPLE_OK;
  NSPasteboard *pb = [NSPasteboard generalPasteboard];
  if (pb == nil) *out_err = NVE_CLIP_APPLE_UNSUPPORTED;
  return pb;
}
#else
static UIPasteboard * _Nullable resolve_pasteboard(
    const uint8_t * _Nullable pb_name,
    size_t pb_name_len,
    int32_t *out_err) {
  if (pb_name != NULL && pb_name_len > 0u) {
    NSString *ns_name = nsstring_from_utf8_no_nul(pb_name, pb_name_len, out_err);
    if (*out_err != NVE_CLIP_APPLE_OK) return nil;
    UIPasteboard *pb = [UIPasteboard pasteboardWithName:ns_name create:YES];
    if (pb == nil) *out_err = NVE_CLIP_APPLE_UNSUPPORTED;
    return pb;
  }
  *out_err = NVE_CLIP_APPLE_OK;
  UIPasteboard *pb = [UIPasteboard generalPasteboard];
  if (pb == nil) *out_err = NVE_CLIP_APPLE_UNSUPPORTED;
  return pb;
}
#endif

static int32_t emit_nsstring_utf8(
    NSString * _Nonnull str,
    nve_clip_apple_bytes_cb _Nonnull on_bytes,
    void * _Nullable ctx) {
  if (str.length == 0u) {
    static const uint8_t kEmpty = 0u;
    on_bytes(ctx, &kEmpty, 0u);
    return NVE_CLIP_APPLE_OK;
  }
  const NSUInteger byte_len = [str lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
  if (byte_len == 0u) {
    return NVE_CLIP_APPLE_CODEC;
  }

  uint8_t stack_buf[4096];
  uint8_t *buf = stack_buf;
  uint8_t *heap_buf = NULL;
  if (byte_len > sizeof(stack_buf)) {
    heap_buf = (uint8_t *)malloc((size_t)byte_len);
    if (heap_buf == NULL) {
      return NVE_CLIP_APPLE_INTERNAL_ERROR;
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
    return NVE_CLIP_APPLE_CODEC;
  }

  on_bytes(ctx, buf, (size_t)used);
  free(heap_buf);
  return NVE_CLIP_APPLE_OK;
}

#endif /* TARGET_OS_OSX || defined(NVE_CLIP_HAS_UIPASTEBOARD) */

int32_t nve_clip_apple_read_text(
    const uint8_t *pb_name,
    size_t pb_name_len,
    nve_clip_apple_bytes_cb on_bytes,
    void *ctx) {
  if (on_bytes == NULL) return NVE_CLIP_APPLE_INVALID_ARG;
#if TARGET_OS_OSX || defined(NVE_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NVE_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    NSString *str = [pb stringForType:NSPasteboardTypeString];
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    if (!pb.hasStrings) return NVE_CLIP_APPLE_OK_NONE;
    NSString *str = pb.string;
#endif
    if (str == nil) return NVE_CLIP_APPLE_OK_NONE;
    return emit_nsstring_utf8(str, on_bytes, ctx);
  }
#else
  (void)pb_name;
  (void)pb_name_len;
  (void)ctx;
  return NVE_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_clip_apple_write_text(
    const uint8_t *pb_name,
    size_t pb_name_len,
    const uint8_t *text,
    size_t text_len) {
#if TARGET_OS_OSX || defined(NVE_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NVE_CLIP_APPLE_OK;
    NSString *ns = nsstring_from_utf8_no_nul(text, text_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    [pb clearContents];
    if (![pb setString:ns forType:NSPasteboardTypeString]) {
      return NVE_CLIP_APPLE_IO_ERROR;
    }
    return NVE_CLIP_APPLE_OK;
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    pb.string = ns;
    return NVE_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name;
  (void)pb_name_len;
  (void)text;
  (void)text_len;
  return NVE_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_clip_apple_has_text(
    const uint8_t *pb_name,
    size_t pb_name_len,
    uint8_t *out_has) {
  if (out_has == NULL) return NVE_CLIP_APPLE_INVALID_ARG;
  *out_has = 0u;
#if TARGET_OS_OSX || defined(NVE_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NVE_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    NSString *str = [pb stringForType:NSPasteboardTypeString];
    *out_has = (str != nil && str.length > 0u) ? 1u : 0u;
    return NVE_CLIP_APPLE_OK;
#else
    /* Use `hasStrings` ONLY on iOS/visionOS: reading `pb.string` triggers the iOS 16+ paste prompt. */
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    *out_has = (pb.hasStrings == YES) ? 1u : 0u;
    return NVE_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name;
  (void)pb_name_len;
  return NVE_CLIP_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_clip_apple_clear(const uint8_t *pb_name, size_t pb_name_len) {
#if TARGET_OS_OSX || defined(NVE_CLIP_HAS_UIPASTEBOARD)
  @autoreleasepool {
    int32_t err = NVE_CLIP_APPLE_OK;
#if TARGET_OS_OSX
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    [pb clearContents];
    return NVE_CLIP_APPLE_OK;
#else
    UIPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err != NVE_CLIP_APPLE_OK) return err;
    pb.items = @[];
    return NVE_CLIP_APPLE_OK;
#endif
  }
#else
  (void)pb_name;
  (void)pb_name_len;
  return NVE_CLIP_APPLE_UNSUPPORTED;
#endif
}

void nve_clip_apple_release_named(const uint8_t *pb_name, size_t pb_name_len) {
#if TARGET_OS_OSX
  if (pb_name == NULL || pb_name_len == 0u) return;
  @autoreleasepool {
    int32_t err = NVE_CLIP_APPLE_OK;
    NSPasteboard *pb = resolve_pasteboard(pb_name, pb_name_len, &err);
    if (err == NVE_CLIP_APPLE_OK && pb != nil) {
      [pb releaseGlobally];
    }
  }
#else
  (void)pb_name;
  (void)pb_name_len;
#endif
}
