#include "NveSecureStoreQt.hpp"

#include <nve/secure_store/secure_store_validate.hpp>

#if defined(__APPLE__)
#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
#include <cstring>
#elif defined(_WIN32)
#include <windows/NveSecureStoreWin.hpp>
#elif defined(NVE_SECURE_STORE_QT_HAS_GIO)
#include <gtk/NveSecureStoreGtk.hpp>
#endif

namespace nve::secure_store_qt {

#if defined(__APPLE__)
namespace {

struct CfGuard {
  CFTypeRef ref = nullptr;
  CfGuard() = default;
  explicit CfGuard(CFTypeRef r) noexcept : ref(r) {}
  ~CfGuard() {
    if (ref != nullptr) CFRelease(ref);
  }
  CfGuard(const CfGuard&) = delete;
  CfGuard& operator=(const CfGuard&) = delete;
};

CfGuard make_cf_string(std::string_view s) {
  CFStringRef str = CFStringCreateWithBytes(
      kCFAllocatorDefault, reinterpret_cast<const UInt8*>(s.data()),
      static_cast<CFIndex>(s.size()), kCFStringEncodingUTF8, false);
  if (str == nullptr) {
    throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "CFStringCreateWithBytes failed");
  }
  return CfGuard(str);
}

CfGuard make_cf_data(std::span<const uint8_t> bytes) {
  CFDataRef data = CFDataCreate(
      kCFAllocatorDefault, bytes.empty() ? nullptr : bytes.data(),
      static_cast<CFIndex>(bytes.size()));
  if (data == nullptr) {
    throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "CFDataCreate failed");
  }
  return CfGuard(data);
}

CfGuard make_cf_dict(CFIndex cap) {
  CFMutableDictionaryRef dict = CFDictionaryCreateMutable(
      kCFAllocatorDefault, cap, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
  if (dict == nullptr) {
    throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "CFDictionaryCreateMutable failed");
  }
  return CfGuard(dict);
}

[[noreturn]] void throw_os_status(OSStatus status) {
  switch (status) {
    case errSecAuthFailed:
    case errSecInteractionNotAllowed:
      throw nve::host::DirectError(NVE_MOD_PERMISSION_DENIED, "Keychain access denied or locked");
    case errSecUserCanceled:
      throw nve::host::DirectError(NVE_MOD_CANCELLED, "Keychain operation cancelled by user");
    default:
      throw nve::host::DirectError(
          NVE_MOD_IO_ERROR, "Security.framework OSStatus " + std::to_string(status));
  }
}

}  // namespace

std::optional<std::vector<uint8_t>> QtSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  const CfGuard svc = make_cf_string(service);
  const CfGuard acc = make_cf_string(account);
  const CfGuard query = make_cf_dict(5);
  auto* dict = static_cast<CFMutableDictionaryRef>(const_cast<void*>(query.ref));
  CFDictionarySetValue(dict, kSecClass, kSecClassGenericPassword);
  CFDictionarySetValue(dict, kSecAttrService, svc.ref);
  CFDictionarySetValue(dict, kSecAttrAccount, acc.ref);
  CFDictionarySetValue(dict, kSecReturnData, kCFBooleanTrue);
  CFDictionarySetValue(dict, kSecMatchLimit, kSecMatchLimitOne);

  CFTypeRef out = nullptr;
  const OSStatus st = SecItemCopyMatching(static_cast<CFDictionaryRef>(query.ref), &out);
  if (st == errSecItemNotFound) return std::nullopt;
  if (st != errSecSuccess) throw_os_status(st);
  const CfGuard data_guard(out);
  if (out == nullptr || CFGetTypeID(out) != CFDataGetTypeID()) return std::nullopt;
  auto* data = static_cast<CFDataRef>(out);
  const CFIndex len = CFDataGetLength(data);
  if (len <= 0) return std::vector<uint8_t>{};
  const UInt8* ptr = CFDataGetBytePtr(data);
  if (ptr == nullptr) return std::vector<uint8_t>{};
  std::vector<uint8_t> bytes(static_cast<size_t>(len));
  std::memcpy(bytes.data(), ptr, static_cast<size_t>(len));
  return bytes;
}

void QtSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  const CfGuard svc = make_cf_string(service);
  const CfGuard acc = make_cf_string(account);
  const CfGuard data = make_cf_data(secret);

  const CfGuard add = make_cf_dict(4);
  auto* add_dict = static_cast<CFMutableDictionaryRef>(const_cast<void*>(add.ref));
  CFDictionarySetValue(add_dict, kSecClass, kSecClassGenericPassword);
  CFDictionarySetValue(add_dict, kSecAttrService, svc.ref);
  CFDictionarySetValue(add_dict, kSecAttrAccount, acc.ref);
  CFDictionarySetValue(add_dict, kSecValueData, data.ref);

  const OSStatus st = SecItemAdd(static_cast<CFDictionaryRef>(add.ref), nullptr);
  if (st == errSecSuccess) return;
  if (st == errSecDuplicateItem) {
    const CfGuard query = make_cf_dict(3);
    auto* qdict = static_cast<CFMutableDictionaryRef>(const_cast<void*>(query.ref));
    CFDictionarySetValue(qdict, kSecClass, kSecClassGenericPassword);
    CFDictionarySetValue(qdict, kSecAttrService, svc.ref);
    CFDictionarySetValue(qdict, kSecAttrAccount, acc.ref);

    const CfGuard update = make_cf_dict(1);
    auto* udict = static_cast<CFMutableDictionaryRef>(const_cast<void*>(update.ref));
    CFDictionarySetValue(udict, kSecValueData, data.ref);

    const OSStatus upd = SecItemUpdate(
        static_cast<CFDictionaryRef>(query.ref), static_cast<CFDictionaryRef>(update.ref));
    if (upd == errSecSuccess) return;
    throw_os_status(upd);
  }
  throw_os_status(st);
}

bool QtSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  const CfGuard svc = make_cf_string(service);
  const CfGuard acc = make_cf_string(account);
  const CfGuard query = make_cf_dict(3);
  auto* qdict = static_cast<CFMutableDictionaryRef>(const_cast<void*>(query.ref));
  CFDictionarySetValue(qdict, kSecClass, kSecClassGenericPassword);
  CFDictionarySetValue(qdict, kSecAttrService, svc.ref);
  CFDictionarySetValue(qdict, kSecAttrAccount, acc.ref);

  const OSStatus st = SecItemDelete(static_cast<CFDictionaryRef>(query.ref));
  if (st == errSecSuccess) return true;
  if (st == errSecItemNotFound) return false;
  throw_os_status(st);
}

#elif defined(_WIN32)

std::optional<std::vector<uint8_t>> QtSecureStoreHost::get(
    NveSurfaceToken surface, std::string_view service, std::string_view account) {
  nve::secure_store_win::WinSecureStoreHost win;
  return win.get(surface, service, account);
}

void QtSecureStoreHost::set(
    NveSurfaceToken surface,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  nve::secure_store_win::WinSecureStoreHost win;
  win.set(surface, service, account, secret);
}

bool QtSecureStoreHost::delete_(
    NveSurfaceToken surface, std::string_view service, std::string_view account) {
  nve::secure_store_win::WinSecureStoreHost win;
  return win.delete_(surface, service, account);
}

#elif defined(NVE_SECURE_STORE_QT_HAS_GIO)

std::optional<std::vector<uint8_t>> QtSecureStoreHost::get(
    NveSurfaceToken surface, std::string_view service, std::string_view account) {
  nve::secure_store_gtk::GtkSecureStoreHost freedesktop;
  return freedesktop.get(surface, service, account);
}

void QtSecureStoreHost::set(
    NveSurfaceToken surface,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  nve::secure_store_gtk::GtkSecureStoreHost freedesktop;
  freedesktop.set(surface, service, account, secret);
}

bool QtSecureStoreHost::delete_(
    NveSurfaceToken surface, std::string_view service, std::string_view account) {
  nve::secure_store_gtk::GtkSecureStoreHost freedesktop;
  return freedesktop.delete_(surface, service, account);
}

#else

std::optional<std::vector<uint8_t>> QtSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "no OS secure store backend available");
}

void QtSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> /*secret*/) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "no OS secure store backend available");
}

bool QtSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "no OS secure store backend available");
}

#endif

}  // namespace nve::secure_store_qt
