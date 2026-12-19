// Private channel codec for the Darwin notifications plugin. Spec structs cross the Flutter channel
// as their generated positional wire encoding (`NotificationsHybridWire.generated.h`); values the
// Apple core produces are normalized with the shared `validation.h` rules before encoding.
#pragma once

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_IPHONE
#import <Flutter/Flutter.h>
#else
#import <FlutterMacOS/FlutterMacOS.h>
#endif

#import <nv/notifications/NotificationsHybridWire.generated.h>
#import <nv/notifications/apple/core.h>
#import <nv/notifications/nv_notifications_policy.generated.h>
#import <nv/notifications/validation.h>

#include <stdint.h>

NS_ASSUME_NONNULL_BEGIN

static inline FlutterError *nvFlutterError(int32_t status, NSString *message) {
    return [FlutterError errorWithCode:[NSString stringWithFormat:@"NV_%d", status]
                               message:message
                               details:nil];
}

/* One readable byte so a present-but-empty string never becomes `{NULL, 0}` ("absent"). */
static const uint8_t kNvEmptyUtf8 = 0u;

static inline NvNotificationsAppleStr nvAppleStr(NvC11StrView view) {
    NvNotificationsAppleStr out = {view.ptr != NULL ? view.ptr : &kNvEmptyUtf8, view.len};
    return out;
}

static inline NvNotificationsAppleStr nvAppleOptStr(bool present, NvC11StrView view) {
    if (!present) {
        NvNotificationsAppleStr none = {NULL, 0u};
        return none;
    }
    return nvAppleStr(view);
}

static inline NvC11StrView nvWireStr(NvNotificationsAppleStr s) {
    NvC11StrView out = {s.ptr, s.ptr != NULL ? s.len : 0u};
    return out;
}

static inline NvC11StrView nvWireNSString(NSString *s) {
    NvC11StrView out = {(const uint8_t *)s.UTF8String, [s lengthOfBytesUsingEncoding:NSUTF8StringEncoding]};
    return out;
}

/* Optional core slice kept only when `valid(ptr, len)` accepts it. */
static inline bool nvKeepIf(NvNotificationsAppleStr s, int (*valid)(const uint8_t *, size_t), NvC11StrView *out) {
    if (s.ptr == NULL || !valid(s.ptr, s.len)) return false;
    *out = nvWireStr(s);
    return true;
}

/* Moves a heap-spilled writer buffer into NSData with zero copy (or copies stack-resident
 * inline_buf <= 512 B), frees the writer, and returns nil when encoding failed. */
static inline FlutterStandardTypedData *_Nullable nvFinishWire(NvC11WireWriter *writer, bool ok) {
    FlutterStandardTypedData *out = nil;
    if (ok && nv_c11_writer_ok(writer)) {
        NSData *bytes = nil;
        if (writer->heap && writer->buf != NULL) {
            bytes = [NSData dataWithBytesNoCopy:writer->buf length:writer->len freeWhenDone:YES];
            writer->buf = writer->inline_buf;
            writer->len = 0u;
            writer->cap = NV_C11_WIRE_INLINE_CAP;
            writer->heap = false;
        } else {
            bytes = [NSData dataWithBytes:writer->buf length:writer->len];
        }
        out = [FlutterStandardTypedData typedDataWithBytes:bytes];
    }
    nv_c11_writer_free(writer);
    return out;
}

/* Borrowed byte view of a `FlutterStandardTypedData` (or raw `NSData`) argument; false otherwise. */
static inline bool nvArgBytes(id _Nullable arg, const uint8_t *_Nullable *_Nonnull ptr, size_t *len) {
    NSData *data = nil;
    if ([arg isKindOfClass:[FlutterStandardTypedData class]]) {
        data = ((FlutterStandardTypedData *)arg).data;
    } else if ([arg isKindOfClass:[NSData class]]) {
        data = (NSData *)arg;
    }
    if (data == nil) return false;
    *ptr = data.length > 0u ? (const uint8_t *)data.bytes : NULL;
    *len = (size_t)data.length;
    return true;
}

/* Strict `u32?` parse for `setBadgeCount`: `NSNull` / nil is "clear"; anything else must be an exact
 * integer NSNumber in `0..=UINT32_MAX`. Booleans (`CFBoolean`) and floating-point numbers (even
 * integral ones like `2.0`) are rejected instead of being truncated. */
static inline bool nvParseOptionalU32(id _Nullable value, bool *present, uint32_t *out) {
    *present = false;
    *out = 0u;
    if (value == nil || value == (id)[NSNull null]) return true;
    if (![value isKindOfClass:[NSNumber class]]) return false;
    CFNumberRef number = (__bridge CFNumberRef)value;
    if (CFGetTypeID(number) != CFNumberGetTypeID() || CFNumberIsFloatType(number)) return false;
    int64_t wide = 0;
    if (!CFNumberGetValue(number, kCFNumberSInt64Type, &wide)) return false;
    if (wide < 0 || wide > (int64_t)UINT32_MAX) return false;
    *present = true;
    *out = (uint32_t)wide;
    return true;
}

NS_ASSUME_NONNULL_END
