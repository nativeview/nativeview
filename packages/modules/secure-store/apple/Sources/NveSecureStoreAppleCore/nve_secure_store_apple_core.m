#import "nve_secure_store_apple_core.h"

#if !__has_feature(objc_arc)
#error "nve_secure_store_apple_core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <TargetConditionals.h>

#include <string.h>

static NSString * _Nullable sec_key_to_nsstring(
    const uint8_t * _Nullable bytes,
    size_t len,
    int32_t *out_err) {
  if (bytes == NULL || len == 0u || memchr(bytes, 0, len) != NULL) {
    *out_err = NVE_SECURE_STORE_APPLE_INVALID_ARG;
    return nil;
  }
  NSString *str = [[NSString alloc] initWithBytes:bytes
                                           length:(NSUInteger)len
                                         encoding:NSUTF8StringEncoding];
  if (str == nil) {
    *out_err = NVE_SECURE_STORE_APPLE_INVALID_ARG;
    return nil;
  }
  *out_err = NVE_SECURE_STORE_APPLE_OK;
  return str;
}

static int32_t map_sec_status(OSStatus status, int32_t *out_os_status) {
  if (out_os_status != NULL) {
    *out_os_status = (int32_t)status;
  }
  switch (status) {
    case errSecItemNotFound:
      return NVE_SECURE_STORE_APPLE_NOT_FOUND;
    case errSecAuthFailed:
    case errSecInteractionNotAllowed:
    case errSecMissingEntitlement:
      return NVE_SECURE_STORE_APPLE_PERMISSION_DENIED;
    case errSecParam:
      return NVE_SECURE_STORE_APPLE_INVALID_ARG;
    case errSecUserCanceled:
      return NVE_SECURE_STORE_APPLE_CANCELLED;
    default:
      return NVE_SECURE_STORE_APPLE_IO_ERROR;
  }
}

int32_t nve_secure_store_apple_get(
    const uint8_t *service,
    size_t service_len,
    const uint8_t *account,
    size_t account_len,
    nve_secure_store_apple_bytes_cb on_bytes,
    void *ctx,
    int32_t *out_os_status) {
  if (out_os_status != NULL) *out_os_status = 0;
  if (on_bytes == NULL) return NVE_SECURE_STORE_APPLE_INVALID_ARG;

  @autoreleasepool {
    int32_t err = NVE_SECURE_STORE_APPLE_OK;
    NSString *ns_service = sec_key_to_nsstring(service, service_len, &err);
    if (err != NVE_SECURE_STORE_APPLE_OK) return err;
    NSString *ns_account = sec_key_to_nsstring(account, account_len, &err);
    if (err != NVE_SECURE_STORE_APPLE_OK) return err;

    NSDictionary *query = @{
      (__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
      (__bridge id)kSecAttrService : ns_service,
      (__bridge id)kSecAttrAccount : ns_account,
      (__bridge id)kSecReturnData : @YES,
      (__bridge id)kSecMatchLimit : (__bridge id)kSecMatchLimitOne,
    };

    CFTypeRef result = NULL;
    const OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
    if (status == errSecItemNotFound) {
      return NVE_SECURE_STORE_APPLE_OK_NONE;
    }
    if (status != errSecSuccess) {
      return map_sec_status(status, out_os_status);
    }
    if (result == NULL) {
      return NVE_SECURE_STORE_APPLE_OK_NONE;
    }
    NSData *data = CFBridgingRelease(result);
    if (![data isKindOfClass:[NSData class]]) {
      return NVE_SECURE_STORE_APPLE_INTERNAL_ERROR;
    }
    static const uint8_t kEmpty = 0u;
    const NSUInteger len = data.length;
    const uint8_t *ptr = (len > 0u && data.bytes != NULL) ? (const uint8_t *)data.bytes : &kEmpty;
    on_bytes(ctx, ptr, (size_t)len);
    return NVE_SECURE_STORE_APPLE_OK;
  }
}

int32_t nve_secure_store_apple_set(
    const uint8_t *service,
    size_t service_len,
    const uint8_t *account,
    size_t account_len,
    const uint8_t *secret,
    size_t secret_len,
    int32_t *out_os_status) {
  if (out_os_status != NULL) *out_os_status = 0;
  if (secret == NULL && secret_len > 0u) return NVE_SECURE_STORE_APPLE_INVALID_ARG;

  @autoreleasepool {
    int32_t err = NVE_SECURE_STORE_APPLE_OK;
    NSString *ns_service = sec_key_to_nsstring(service, service_len, &err);
    if (err != NVE_SECURE_STORE_APPLE_OK) return err;
    NSString *ns_account = sec_key_to_nsstring(account, account_len, &err);
    if (err != NVE_SECURE_STORE_APPLE_OK) return err;

    NSData *ns_secret = (secret_len == 0u)
                            ? [NSData data]
                            : [NSData dataWithBytes:secret length:(NSUInteger)secret_len];

    NSMutableDictionary *add_attrs = [NSMutableDictionary dictionaryWithDictionary:@{
      (__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
      (__bridge id)kSecAttrService : ns_service,
      (__bridge id)kSecAttrAccount : ns_account,
      (__bridge id)kSecValueData : ns_secret,
    }];
#if TARGET_OS_IPHONE
    add_attrs[(__bridge id)kSecAttrAccessible] =
        (__bridge id)kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
#endif

    OSStatus status = SecItemAdd((__bridge CFDictionaryRef)add_attrs, NULL);
    if (status == errSecSuccess) {
      return NVE_SECURE_STORE_APPLE_OK;
    }
    if (status == errSecDuplicateItem) {
      NSDictionary *query = @{
        (__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
        (__bridge id)kSecAttrService : ns_service,
        (__bridge id)kSecAttrAccount : ns_account,
      };
      NSDictionary *update = @{
        (__bridge id)kSecValueData : ns_secret,
      };
      const OSStatus upd =
          SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)update);
      if (upd == errSecSuccess) {
        return NVE_SECURE_STORE_APPLE_OK;
      }
      /* Retry SecItemAdd once if a concurrent deleter removed the item between Add and Update. */
      if (upd == errSecItemNotFound) {
        status = SecItemAdd((__bridge CFDictionaryRef)add_attrs, NULL);
        if (status == errSecSuccess) {
          return NVE_SECURE_STORE_APPLE_OK;
        }
        return map_sec_status(status, out_os_status);
      }
      return map_sec_status(upd, out_os_status);
    }
    return map_sec_status(status, out_os_status);
  }
}

int32_t nve_secure_store_apple_delete(
    const uint8_t *service,
    size_t service_len,
    const uint8_t *account,
    size_t account_len,
    uint8_t *out_deleted,
    int32_t *out_os_status) {
  if (out_os_status != NULL) *out_os_status = 0;
  if (out_deleted == NULL) return NVE_SECURE_STORE_APPLE_INVALID_ARG;
  *out_deleted = 0u;

  @autoreleasepool {
    int32_t err = NVE_SECURE_STORE_APPLE_OK;
    NSString *ns_service = sec_key_to_nsstring(service, service_len, &err);
    if (err != NVE_SECURE_STORE_APPLE_OK) return err;
    NSString *ns_account = sec_key_to_nsstring(account, account_len, &err);
    if (err != NVE_SECURE_STORE_APPLE_OK) return err;

    NSDictionary *query = @{
      (__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
      (__bridge id)kSecAttrService : ns_service,
      (__bridge id)kSecAttrAccount : ns_account,
    };
    const OSStatus status = SecItemDelete((__bridge CFDictionaryRef)query);
    if (status == errSecSuccess) {
      *out_deleted = 1u;
      return NVE_SECURE_STORE_APPLE_OK;
    }
    if (status == errSecItemNotFound) {
      *out_deleted = 0u;
      return NVE_SECURE_STORE_APPLE_OK;
    }
    return map_sec_status(status, out_os_status);
  }
}
