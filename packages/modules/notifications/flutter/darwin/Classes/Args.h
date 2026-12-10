// Private MethodChannel argument validation for the Darwin notifications plugin, delegating
// every rule to the shared C11 `validation.h` / `nv_notifications_policy.generated.h` policy.
#pragma once

#import <Foundation/Foundation.h>

#import <nv/notifications/NotificationsHybridAbi.generated.h>
#import <nv/notifications/nv_notifications_policy.generated.h>
#import <nv/notifications/validation.h>

static inline BOOL nvIsBooleanNumber(id value) {
    return [value isKindOfClass:[NSNumber class]] &&
           CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID();
}

static inline NSData *nvUtf8DataStrict(NSString *str) {
    if (str == nil) return nil;
    return [str dataUsingEncoding:NSUTF8StringEncoding allowLossyConversion:NO];
}

static inline BOOL nvIsValidIdentifier(NSString *value, size_t maxBytes) {
    NSData *utf8 = nvUtf8DataStrict(value);
    if (utf8 == nil) return NO;
    return nv_notif_validate_identifier((const uint8_t *)utf8.bytes, (size_t)utf8.length, maxBytes) != 0;
}

static inline NSData *nvValidateAndSanitizeText(
    NSString *value,
    size_t maxBytes,
    BOOL requireVisible,
    BOOL allowBodyBreaks) {
    NSData *utf8 = nvUtf8DataStrict(value);
    if (utf8 == nil) return nil;
    const uint8_t *src = utf8.length > 0u ? (const uint8_t *)utf8.bytes : NULL;
    size_t srcLen = (size_t)utf8.length;
    if (!nv_notif_validate_text(src, srcLen, maxBytes, requireVisible ? 1 : 0)) {
        return nil;
    }
    if (srcLen == 0u) return [NSData data];
    NSMutableData *out = [NSMutableData dataWithLength:srcLen];
    size_t outLen = 0u;
    int ok = allowBodyBreaks
                 ? nv_notif_sanitize_body(src, srcLen, (uint8_t *)out.mutableBytes, srcLen, &outLen)
                 : nv_notif_sanitize_single_line(src, srcLen, (uint8_t *)out.mutableBytes, srcLen, &outLen);
    if (!ok) return nil;
    out.length = (NSUInteger)outLen;
    return out;
}

static inline BOOL nvIsNullish(id value) {
    return value == nil || [value isKindOfClass:[NSNull class]];
}

/// Validates optional action text (`inputPlaceholder` / `submitLabel`): NSNull/nil or a string of
/// at most `NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES` UTF-8 bytes without NUL.
static inline BOOL nvIsValidOptionalActionText(id value) {
    if (nvIsNullish(value)) return YES;
    if (![value isKindOfClass:[NSString class]]) return NO;
    return nvValidateAndSanitizeText(
               (NSString *)value, (size_t)NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, NO, NO) != nil;
}

/// Parses one `actions` entry (`{id, label, kind, destructive, foreground, inputPlaceholder,
/// submitLabel}`) per the shared `NotificationAction` contract, returning the sanitized label
/// UTF-8 (the Apple core renders labels; ids are positional) or nil when invalid.
static inline NSData *nvParseActionLabel(id entry, NSMutableSet<NSString *> *seenIds) {
    if (![entry isKindOfClass:[NSDictionary class]]) return nil;
    NSDictionary *action = (NSDictionary *)entry;
    id rawId = action[@"id"];
    if (![rawId isKindOfClass:[NSString class]] ||
        !nvIsValidIdentifier((NSString *)rawId, (size_t)NV_MAX_NOTIFICATION_ACTION_ID_BYTES) ||
        [seenIds containsObject:(NSString *)rawId]) {
        return nil;
    }
    [seenIds addObject:(NSString *)rawId];
    id rawKind = action[@"kind"];
    NSInteger kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_BUTTON;
    if (!nvIsNullish(rawKind)) {
        if (![rawKind isKindOfClass:[NSNumber class]] || nvIsBooleanNumber(rawKind)) return nil;
        kind = [(NSNumber *)rawKind integerValue];
        if (kind != NV_HYBRID_NOTIFICATION_ACTION_KIND_BUTTON &&
            kind != NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT) {
            return nil;
        }
    }
    for (NSString *flag in @[ @"destructive", @"foreground" ]) {
        id rawFlag = action[flag];
        if (!nvIsNullish(rawFlag) && !nvIsBooleanNumber(rawFlag)) return nil;
    }
    id placeholder = action[@"inputPlaceholder"];
    id submit = action[@"submitLabel"];
    if (!nvIsValidOptionalActionText(placeholder) || !nvIsValidOptionalActionText(submit)) {
        return nil;
    }
    if (kind == NV_HYBRID_NOTIFICATION_ACTION_KIND_BUTTON &&
        (!nvIsNullish(placeholder) || !nvIsNullish(submit))) {
        return nil;
    }
    id rawLabel = action[@"label"];
    if (![rawLabel isKindOfClass:[NSString class]]) return nil;
    return nvValidateAndSanitizeText(
        (NSString *)rawLabel, (size_t)NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, YES, NO);
}
