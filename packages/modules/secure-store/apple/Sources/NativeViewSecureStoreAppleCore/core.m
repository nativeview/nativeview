#import "nv/secure_store/apple/core.h"

#if !__has_feature(objc_arc)
#error "core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <TargetConditionals.h>

#include <string.h>
#if !TARGET_OS_IPHONE
#include <pthread.h>

static pthread_mutex_t g_macos_keychain_ui_mu = PTHREAD_MUTEX_INITIALIZER;

typedef struct {
  Boolean prev_allowed;
} NvMacosKeychainGuard;

/*
 * On macOS 10.15+, signed apps with Keychain Sharing / App ID entitlements use the modern
 * Data Protection Keychain (kSecUseDataProtectionKeychain: @YES), which authenticates via
 * Team ID / access-group entitlements instead of per-binary CDHash ACLs so app updates keep
 * seamless access without prompts. Unsigned CLI/dev/test binaries receive errSecMissingEntitlement
 * and automatically fall back to the legacy file-based login.keychain-db.
 *
 * Legacy login.keychain-db ignores both kSecUseAuthenticationUIFail and
 * LAContext.interactionNotAllowed when an unsigned/rebuilt binary hits an ACL mismatch,
 * spawning a blocking SecurityAgent modal dialog that hangs synchronous callers indefinitely.
 * Guard legacy SecItem* calls with a serialized SecKeychainSetUserInteractionAllowed(false) scope
 * so owned items succeed without prompts and ACL mismatches fail immediately with errSecAuthFailed.
 */
static NvMacosKeychainGuard nv_macos_keychain_enter_noninteractive(void) {
  pthread_mutex_lock(&g_macos_keychain_ui_mu);
  NvMacosKeychainGuard guard = {.prev_allowed = true};
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  (void)SecKeychainGetUserInteractionAllowed(&guard.prev_allowed);
  (void)SecKeychainSetUserInteractionAllowed(false);
#pragma clang diagnostic pop
  return guard;
}

static void nv_macos_keychain_leave_noninteractive(NvMacosKeychainGuard guard) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  (void)SecKeychainSetUserInteractionAllowed(guard.prev_allowed);
#pragma clang diagnostic pop
  pthread_mutex_unlock(&g_macos_keychain_ui_mu);
}
#endif

static NSString * _Nullable sec_key_to_nsstring(
    const uint8_t * _Nullable bytes,
    size_t len,
    int32_t *out_err) {
  if (bytes == NULL || len == 0u || memchr(bytes, 0, len) != NULL) {
    *out_err = NV_SECURE_STORE_APPLE_INVALID_ARG;
    return nil;
  }
  NSString *str = [[NSString alloc] initWithBytes:bytes
                                           length:(NSUInteger)len
                                         encoding:NSUTF8StringEncoding];
  if (str == nil) {
    *out_err = NV_SECURE_STORE_APPLE_INVALID_ARG;
    return nil;
  }
  *out_err = NV_SECURE_STORE_APPLE_OK;
  return str;
}

static int32_t map_sec_status(OSStatus status, int32_t *out_os_status) {
  if (out_os_status != NULL) {
    *out_os_status = (int32_t)status;
  }
  switch (status) {
    case errSecItemNotFound:
      return NV_SECURE_STORE_APPLE_NOT_FOUND;
    case errSecAuthFailed:
    case errSecInteractionNotAllowed:
    case errSecMissingEntitlement:
      return NV_SECURE_STORE_APPLE_PERMISSION_DENIED;
    case errSecParam:
      return NV_SECURE_STORE_APPLE_INVALID_ARG;
    case errSecUserCanceled:
      return NV_SECURE_STORE_APPLE_CANCELLED;
    default:
      return NV_SECURE_STORE_APPLE_IO_ERROR;
  }
}

static NSMutableDictionary *nv_sec_base_query(
    NSString *ns_service,
    NSString *ns_account,
    BOOL use_data_protection) {
  NSMutableDictionary *query = [NSMutableDictionary dictionaryWithDictionary:@{
    (__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
    (__bridge id)kSecAttrService : ns_service,
    (__bridge id)kSecAttrAccount : ns_account,
  }];
#if TARGET_OS_IPHONE
  (void)use_data_protection;
#else
  if (use_data_protection) {
    if (@available(macOS 10.15, *)) {
      query[(__bridge id)kSecUseDataProtectionKeychain] = @YES;
    }
  }
#endif
  return query;
}

static int32_t nv_deliver_sec_data(
    CFTypeRef _Nullable result,
    nv_secure_store_apple_bytes_cb on_bytes,
    void *ctx) {
  if (result == NULL) {
    return NV_SECURE_STORE_APPLE_OK_NONE;
  }
  NSData *data = CFBridgingRelease(result);
  if (![data isKindOfClass:[NSData class]]) {
    return NV_SECURE_STORE_APPLE_INTERNAL_ERROR;
  }
  static const uint8_t kEmpty = 0u;
  const NSUInteger len = data.length;
  const uint8_t *ptr = (len > 0u && data.bytes != NULL) ? (const uint8_t *)data.bytes : &kEmpty;
  on_bytes(ctx, ptr, (size_t)len);
  return NV_SECURE_STORE_APPLE_OK;
}

static OSStatus nv_sec_item_set_in_domain(
    NSString *ns_service,
    NSString *ns_account,
    NSData *ns_secret,
    BOOL use_data_protection) {
  NSMutableDictionary *add_attrs = nv_sec_base_query(ns_service, ns_account, use_data_protection);
  add_attrs[(__bridge id)kSecValueData] = ns_secret;
#if TARGET_OS_IPHONE
  add_attrs[(__bridge id)kSecAttrAccessible] =
      (__bridge id)kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
#else
  if (use_data_protection) {
    if (@available(macOS 10.15, *)) {
      add_attrs[(__bridge id)kSecAttrAccessible] =
          (__bridge id)kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
    }
  }
#endif

  const OSStatus status = SecItemAdd((__bridge CFDictionaryRef)add_attrs, NULL);
  if (status == errSecSuccess) {
    return errSecSuccess;
  }
  if (status == errSecDuplicateItem) {
    NSMutableDictionary *query = nv_sec_base_query(ns_service, ns_account, use_data_protection);
#if !TARGET_OS_IPHONE
    /*
     * Legacy macOS login.keychain-db silently ignores 0-length kSecValueData in SecItemUpdate,
     * returning errSecSuccess while leaving the previous secret intact. Replace via delete + add.
     */
    if (!use_data_protection && ns_secret.length == 0u) {
      const OSStatus del = SecItemDelete((__bridge CFDictionaryRef)query);
      if (del != errSecSuccess && del != errSecItemNotFound) {
        return del;
      }
      return SecItemAdd((__bridge CFDictionaryRef)add_attrs, NULL);
    }
#endif
    NSDictionary *update = @{
      (__bridge id)kSecValueData : ns_secret,
    };
    const OSStatus upd =
        SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)update);
    if (upd == errSecSuccess) {
      return errSecSuccess;
    }
    /* Retry SecItemAdd once if a concurrent deleter removed the item between Add and Update. */
    if (upd == errSecItemNotFound) {
      return SecItemAdd((__bridge CFDictionaryRef)add_attrs, NULL);
    }
    return upd;
  }
  return status;
}

int32_t nv_secure_store_apple_get(
    const uint8_t *service,
    size_t service_len,
    const uint8_t *account,
    size_t account_len,
    nv_secure_store_apple_bytes_cb on_bytes,
    void *ctx,
    int32_t *out_os_status) {
  if (out_os_status != NULL) *out_os_status = 0;
  if (on_bytes == NULL) return NV_SECURE_STORE_APPLE_INVALID_ARG;

  @autoreleasepool {
    int32_t err = NV_SECURE_STORE_APPLE_OK;
    NSString *ns_service = sec_key_to_nsstring(service, service_len, &err);
    if (err != NV_SECURE_STORE_APPLE_OK) return err;
    NSString *ns_account = sec_key_to_nsstring(account, account_len, &err);
    if (err != NV_SECURE_STORE_APPLE_OK) return err;

#if TARGET_OS_IPHONE
    NSMutableDictionary *query = nv_sec_base_query(ns_service, ns_account, NO);
    query[(__bridge id)kSecReturnData] = @YES;
    query[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;
    CFTypeRef result = NULL;
    const OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
    if (status == errSecItemNotFound) {
      if (result != NULL) CFRelease(result);
      return NV_SECURE_STORE_APPLE_OK_NONE;
    }
    if (status != errSecSuccess) {
      if (result != NULL) CFRelease(result);
      return map_sec_status(status, out_os_status);
    }
    return nv_deliver_sec_data(result, on_bytes, ctx);
#else
    if (@available(macOS 10.15, *)) {
      NSMutableDictionary *dp_query = nv_sec_base_query(ns_service, ns_account, YES);
      dp_query[(__bridge id)kSecReturnData] = @YES;
      dp_query[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;
      CFTypeRef dp_result = NULL;
      const OSStatus dp_status =
          SecItemCopyMatching((__bridge CFDictionaryRef)dp_query, &dp_result);
      if (dp_status == errSecSuccess) {
        return nv_deliver_sec_data(dp_result, on_bytes, ctx);
      }
      if (dp_result != NULL) CFRelease(dp_result);
      /* Fall through on absent item (supports legacy->DP migration) or unentitled CLI/dev binary. */
      if (dp_status != errSecItemNotFound && dp_status != errSecMissingEntitlement) {
        return map_sec_status(dp_status, out_os_status);
      }
    }

    NSMutableDictionary *legacy_query = nv_sec_base_query(ns_service, ns_account, NO);
    legacy_query[(__bridge id)kSecReturnData] = @YES;
    legacy_query[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;
    CFTypeRef legacy_result = NULL;
    const NvMacosKeychainGuard kc_guard = nv_macos_keychain_enter_noninteractive();
    const OSStatus legacy_status =
        SecItemCopyMatching((__bridge CFDictionaryRef)legacy_query, &legacy_result);
    nv_macos_keychain_leave_noninteractive(kc_guard);
    if (legacy_status == errSecItemNotFound) {
      if (legacy_result != NULL) CFRelease(legacy_result);
      return NV_SECURE_STORE_APPLE_OK_NONE;
    }
    if (legacy_status != errSecSuccess) {
      if (legacy_result != NULL) CFRelease(legacy_result);
      return map_sec_status(legacy_status, out_os_status);
    }
    return nv_deliver_sec_data(legacy_result, on_bytes, ctx);
#endif
  }
}

int32_t nv_secure_store_apple_set(
    const uint8_t *service,
    size_t service_len,
    const uint8_t *account,
    size_t account_len,
    const uint8_t *secret,
    size_t secret_len,
    int32_t *out_os_status) {
  if (out_os_status != NULL) *out_os_status = 0;
  if (secret == NULL && secret_len > 0u) return NV_SECURE_STORE_APPLE_INVALID_ARG;

  @autoreleasepool {
    int32_t err = NV_SECURE_STORE_APPLE_OK;
    NSString *ns_service = sec_key_to_nsstring(service, service_len, &err);
    if (err != NV_SECURE_STORE_APPLE_OK) return err;
    NSString *ns_account = sec_key_to_nsstring(account, account_len, &err);
    if (err != NV_SECURE_STORE_APPLE_OK) return err;

    NSData *ns_secret = (secret_len == 0u)
                            ? [NSData data]
                            : [NSData dataWithBytes:secret length:(NSUInteger)secret_len];

#if TARGET_OS_IPHONE
    const OSStatus status = nv_sec_item_set_in_domain(ns_service, ns_account, ns_secret, YES);
    if (status == errSecSuccess) {
      return NV_SECURE_STORE_APPLE_OK;
    }
    return map_sec_status(status, out_os_status);
#else
    if (@available(macOS 10.15, *)) {
      const OSStatus dp_status = nv_sec_item_set_in_domain(ns_service, ns_account, ns_secret, YES);
      if (dp_status == errSecSuccess) {
        return NV_SECURE_STORE_APPLE_OK;
      }
      if (dp_status != errSecMissingEntitlement) {
        return map_sec_status(dp_status, out_os_status);
      }
    }

    const NvMacosKeychainGuard kc_guard = nv_macos_keychain_enter_noninteractive();
    const OSStatus legacy_status =
        nv_sec_item_set_in_domain(ns_service, ns_account, ns_secret, NO);
    nv_macos_keychain_leave_noninteractive(kc_guard);
    if (legacy_status == errSecSuccess) {
      return NV_SECURE_STORE_APPLE_OK;
    }
    return map_sec_status(legacy_status, out_os_status);
#endif
  }
}

int32_t nv_secure_store_apple_delete(
    const uint8_t *service,
    size_t service_len,
    const uint8_t *account,
    size_t account_len,
    uint8_t *out_deleted,
    int32_t *out_os_status) {
  if (out_os_status != NULL) *out_os_status = 0;
  if (out_deleted == NULL) return NV_SECURE_STORE_APPLE_INVALID_ARG;
  *out_deleted = 0u;

  @autoreleasepool {
    int32_t err = NV_SECURE_STORE_APPLE_OK;
    NSString *ns_service = sec_key_to_nsstring(service, service_len, &err);
    if (err != NV_SECURE_STORE_APPLE_OK) return err;
    NSString *ns_account = sec_key_to_nsstring(account, account_len, &err);
    if (err != NV_SECURE_STORE_APPLE_OK) return err;

#if TARGET_OS_IPHONE
    NSMutableDictionary *query = nv_sec_base_query(ns_service, ns_account, NO);
    const OSStatus status = SecItemDelete((__bridge CFDictionaryRef)query);
    if (status == errSecSuccess) {
      *out_deleted = 1u;
      return NV_SECURE_STORE_APPLE_OK;
    }
    if (status == errSecItemNotFound) {
      *out_deleted = 0u;
      return NV_SECURE_STORE_APPLE_OK;
    }
    return map_sec_status(status, out_os_status);
#else
    BOOL dp_deleted = NO;
    if (@available(macOS 10.15, *)) {
      NSMutableDictionary *dp_query = nv_sec_base_query(ns_service, ns_account, YES);
      const OSStatus dp_status = SecItemDelete((__bridge CFDictionaryRef)dp_query);
      if (dp_status == errSecSuccess) {
        dp_deleted = YES;
      } else if (dp_status != errSecItemNotFound && dp_status != errSecMissingEntitlement) {
        return map_sec_status(dp_status, out_os_status);
      }
    }

    /* Also purge any legacy login.keychain-db copy so migrated secrets cannot resurrect on delete. */
    NSMutableDictionary *legacy_query = nv_sec_base_query(ns_service, ns_account, NO);
    const NvMacosKeychainGuard kc_guard = nv_macos_keychain_enter_noninteractive();
    const OSStatus legacy_status = SecItemDelete((__bridge CFDictionaryRef)legacy_query);
    nv_macos_keychain_leave_noninteractive(kc_guard);
    if (legacy_status == errSecSuccess) {
      *out_deleted = 1u;
      return NV_SECURE_STORE_APPLE_OK;
    }
    if (legacy_status == errSecItemNotFound || dp_deleted) {
      *out_deleted = dp_deleted ? 1u : 0u;
      return NV_SECURE_STORE_APPLE_OK;
    }
    return map_sec_status(legacy_status, out_os_status);
#endif
  }
}
