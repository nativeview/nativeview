#pragma once

#include <nv/updater/policy.h>

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <mutex>
#include <string>
#include <string_view>

#if defined(__APPLE__)
#include <mach-o/dyld.h>
#include <sys/stat.h>
#elif defined(_WIN32)
#include <windows.h>
#elif defined(__unix__)
#include <sys/stat.h>
#include <unistd.h>
#endif

namespace nv::updater {

struct BootSlotResult {
  bool ok = false;
  bool is_ota_slot = false;
  bool rolled_back = false;
  std::string wasm_path;
  std::string assets_dir;
  std::string release_tag;
};

inline void sync_frame0_ota_release_env(std::string_view tag) noexcept {
#if defined(_WIN32)
  ::_putenv_s("NV_ACTIVE_OTA_RELEASE", std::string(tag).c_str());
#else
  if (tag.empty()) {
    ::unsetenv("NV_ACTIVE_OTA_RELEASE");
  } else {
    ::setenv("NV_ACTIVE_OTA_RELEASE", std::string(tag).c_str(), 1);
  }
#endif
}

inline void append_file_fingerprint(std::string& out, std::string_view path) {
  if (path.empty()) return;
  if (!out.empty()) out.push_back('|');
  out.append(path);
#if defined(_WIN32)
  WIN32_FILE_ATTRIBUTE_DATA fad{};
  if (::GetFileAttributesExA(std::string(path).c_str(), GetFileExInfoStandard, &fad) != FALSE) {
    char buf[64]{};
    const uint64_t sz = (static_cast<uint64_t>(fad.nFileSizeHigh) << 32) | fad.nFileSizeLow;
    const uint64_t mt = (static_cast<uint64_t>(fad.ftLastWriteTime.dwHighDateTime) << 32) | fad.ftLastWriteTime.dwLowDateTime;
    const int n = std::snprintf(buf, sizeof(buf), ":%llu:%llu", static_cast<unsigned long long>(sz), static_cast<unsigned long long>(mt));
    if (n > 0) out.append(buf, static_cast<size_t>(n));
  }
#elif defined(__APPLE__) || defined(__unix__)
  struct stat st{};
  if (::stat(std::string(path).c_str(), &st) == 0) {
    char buf[96]{};
#if defined(__APPLE__)
    const long long m_nsec = static_cast<long long>(st.st_mtimespec.tv_nsec);
    const long long m_sec = static_cast<long long>(st.st_mtimespec.tv_sec);
#else
    const long long m_nsec = static_cast<long long>(st.st_mtim.tv_nsec);
    const long long m_sec = static_cast<long long>(st.st_mtim.tv_sec);
#endif
    const int n = std::snprintf(buf, sizeof(buf), ":%lld:%lld.%09lld", static_cast<long long>(st.st_size), m_sec, m_nsec);
    if (n > 0) out.append(buf, static_cast<size_t>(n));
  }
#endif
}

/// Builds a native binary fingerprint from the running executable's path + size + mtime
/// (plus any bundled `extra_binary_path`) so native upgrades at the same path invalidate OTA slots.
inline std::string native_binary_fingerprint(std::string_view extra_binary_path = {}) {
  std::string fp;
#if defined(__APPLE__)
  uint32_t sz = 0u;
  (void)::_NSGetExecutablePath(nullptr, &sz);
  if (sz > 0u) {
    std::string exe(sz, '\0');
    if (::_NSGetExecutablePath(exe.data(), &sz) == 0) {
      exe.resize(std::char_traits<char>::length(exe.c_str()));
      append_file_fingerprint(fp, exe);
    }
  }
#elif defined(_WIN32)
  char buf[MAX_PATH]{};
  const DWORD n = ::GetModuleFileNameA(nullptr, buf, MAX_PATH);
  if (n > 0u && n < MAX_PATH) append_file_fingerprint(fp, std::string_view(buf, n));
#elif defined(__unix__)
  char buf[4096]{};
  const ssize_t n = ::readlink("/proc/self/exe", buf, sizeof(buf) - 1u);
  if (n > 0) append_file_fingerprint(fp, std::string_view(buf, static_cast<size_t>(n)));
#endif
  append_file_fingerprint(fp, extra_binary_path);
  return fp;
}

/// Thin C++20 boot helper called by native host shells (`#ifdef NV_HAS_UPDATER`).
/// Resolves the active/pending OTA slot and updates `NV_ACTIVE_OTA_RELEASE` so `Frame0Cache`
/// automatically invalidates whenever the active OTA release changes.
inline BootSlotResult resolve_boot_slot(
    std::string_view app_data_dir,
    std::string_view native_version,
    std::string_view native_fingerprint) {
  BootSlotResult out{};
  if (app_data_dir.empty()) return out;
  char wasm_buf[2048]{};
  char assets_buf[2048]{};
  size_t wasm_len = 0u;
  size_t assets_len = 0u;
  uint32_t flags = 0u;
  const int32_t rc = nv_updater_boot_resolve_slot(
      reinterpret_cast<const uint8_t*>(app_data_dir.data()), app_data_dir.size(),
      reinterpret_cast<const uint8_t*>(native_version.data()), native_version.size(),
      reinterpret_cast<const uint8_t*>(native_fingerprint.data()), native_fingerprint.size(),
      reinterpret_cast<uint8_t*>(wasm_buf), sizeof(wasm_buf), &wasm_len,
      reinterpret_cast<uint8_t*>(assets_buf), sizeof(assets_buf), &assets_len,
      &flags);
  if (rc != 0) return out;
  out.ok = true;
  out.is_ota_slot = (flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT) != 0u;
  out.rolled_back = (flags & NV_UPDATER_BOOT_FLAG_ROLLED_BACK) != 0u;
  if (wasm_len > 0u && wasm_len <= sizeof(wasm_buf)) out.wasm_path.assign(wasm_buf, wasm_len);
  if (assets_len > 0u && assets_len <= sizeof(assets_buf)) out.assets_dir.assign(assets_buf, assets_len);

  char tag_buf[512]{};
  size_t tag_len = 0u;
  if (nv_updater_active_ota_release_tag(
          reinterpret_cast<const uint8_t*>(app_data_dir.data()), app_data_dir.size(),
          reinterpret_cast<const uint8_t*>(native_version.data()), native_version.size(),
          reinterpret_cast<const uint8_t*>(native_fingerprint.data()), native_fingerprint.size(),
          reinterpret_cast<uint8_t*>(tag_buf), sizeof(tag_buf), &tag_len) == 0 &&
      tag_len <= sizeof(tag_buf)) {
    out.release_tag.assign(tag_buf, tag_len);
    sync_frame0_ota_release_env(out.release_tag);
  }
  return out;
}

/// Process-once boot hook: computes a real executable + optional dylib fingerprint and resolves
/// the OTA slot at most once per process (safe on multi-scene iPadOS and main-thread init).
inline BootSlotResult boot_resolve_from_env(
    std::string_view extra_binary_path = {},
    std::string_view native_version = {}) {
  static std::once_flag once;
  static BootSlotResult cached{};
  std::call_once(once, [&]() {
    if (const char* dir = std::getenv("NV_UPDATER_DATA_DIR"); dir != nullptr && *dir != '\0') {
      std::string ver(native_version);
      if (ver.empty()) {
        if (const char* env_v = std::getenv("NV_APP_VERSION"); env_v != nullptr && *env_v != '\0') ver = env_v;
#if defined(__OBJC__)
        if (ver.empty()) {
          NSDictionary* info = NSBundle.mainBundle.infoDictionary;
          NSString* s = [NSString stringWithFormat:@"%@+%@", info[@"CFBundleShortVersionString"] ?: @"0.0.0", info[@"CFBundleVersion"] ?: @"0"];
          if (const char* u = s.UTF8String; u != nullptr) ver = u;
        }
#endif
      }
      cached = resolve_boot_slot(dir, ver, native_binary_fingerprint(extra_binary_path));
    }
  });
  return cached;
}

inline bool mark_boot_healthy(
    std::string_view app_data_dir,
    std::string_view native_version,
    std::string_view native_fingerprint) noexcept {
  if (app_data_dir.empty()) return false;
  return nv_updater_mark_healthy(
             reinterpret_cast<const uint8_t*>(app_data_dir.data()), app_data_dir.size(),
             reinterpret_cast<const uint8_t*>(native_version.data()), native_version.size(),
             reinterpret_cast<const uint8_t*>(native_fingerprint.data()),
             native_fingerprint.size()) == 0;
}

}  // namespace nv::updater
