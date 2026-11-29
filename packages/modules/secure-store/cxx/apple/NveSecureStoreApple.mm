#import "NveSecureStoreApple.h"

#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <TargetConditionals.h>

#include <cstring>
#include <string>

namespace nve::secure_store::apple {

namespace {

void validate_key(std::string_view service, std::string_view account) {
  if (service.empty()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store service must not be empty");
  }
  if (account.empty()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store account must not be empty");
  }
}

NSString *nsstring_from_utf8(std::string_view sv) {
  NSString *s = [[NSString alloc] initWithBytes:sv.data() length:sv.size() encoding:NSUTF8StringEncoding];
  if (s == nil) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "secure store key is not valid UTF-8");
  }
  return s;
}

int32_t map_os_status(OSStatus status) noexcept {
  switch (status) {
    case errSecItemNotFound:
      return NVE_MOD_NOT_FOUND;
    case errSecAuthFailed:
      return NVE_MOD_PERMISSION_DENIED;
    case errSecUserCanceled:
      return NVE_MOD_CANCELLED;
    default:
      return NVE_MOD_IO_ERROR;
  }
}

[[noreturn]] void throw_os_status(const char *op, OSStatus status) {
  throw nve::host::DirectError(
      map_os_status(status),
      std::string(op) + " failed with OSStatus " + std::to_string(static_cast<int>(status)));
}

}  // namespace

std::optional<std::vector<uint8_t>> AppleSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  validate_key(service, account);
  @autoreleasepool {
    NSString *ns_service = nsstring_from_utf8(service);
    NSString *ns_account = nsstring_from_utf8(account);
    NSDictionary *query = @{
      (__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
      (__bridge id)kSecAttrService : ns_service,
      (__bridge id)kSecAttrAccount : ns_account,
      (__bridge id)kSecReturnData : @YES,
      (__bridge id)kSecMatchLimit : (__bridge id)kSecMatchLimitOne,
    };
    CFTypeRef result = nullptr;
    const OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
    if (status == errSecItemNotFound) {
      return std::nullopt;
    }
    if (status != errSecSuccess) {
      throw_os_status("SecItemCopyMatching", status);
    }
    if (result == nullptr) {
      return std::nullopt;
    }
    NSData *data = CFBridgingRelease(result);
    if (![data isKindOfClass:[NSData class]]) {
      throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "SecItemCopyMatching returned non-NSData");
    }
    std::vector<uint8_t> out(data.length);
    if (data.length > 0u) {
      std::memcpy(out.data(), data.bytes, data.length);
    }
    return out;
  }
}

void AppleSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  validate_key(service, account);
  @autoreleasepool {
    NSString *ns_service = nsstring_from_utf8(service);
    NSString *ns_account = nsstring_from_utf8(account);
    NSData *ns_secret = secret.empty()
                            ? [NSData data]
                            : [NSData dataWithBytes:secret.data() length:secret.size()];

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

    const OSStatus status = SecItemAdd((__bridge CFDictionaryRef)add_attrs, nullptr);
    if (status == errSecSuccess) {
      return;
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
      const OSStatus upd = SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)update);
      if (upd == errSecSuccess) {
        return;
      }
      throw_os_status("SecItemUpdate", upd);
    }
    throw_os_status("SecItemAdd", status);
  }
}

bool AppleSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  validate_key(service, account);
  @autoreleasepool {
    NSString *ns_service = nsstring_from_utf8(service);
    NSString *ns_account = nsstring_from_utf8(account);
    NSDictionary *query = @{
      (__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
      (__bridge id)kSecAttrService : ns_service,
      (__bridge id)kSecAttrAccount : ns_account,
    };
    const OSStatus status = SecItemDelete((__bridge CFDictionaryRef)query);
    if (status == errSecSuccess) return true;
    if (status == errSecItemNotFound) return false;
    throw_os_status("SecItemDelete", status);
  }
}

}  // namespace nve::secure_store::apple
