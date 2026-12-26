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

struct BootToken { std::string slot, update_id; uint64_t generation = 0u; };
struct BootSlotResult {
  bool ok = false, is_ota_slot = false, rolled_back = false, activated = false, from_config = false;
  std::string app_data_dir, native_version, native_fingerprint, wasm_path, assets_dir, release_tag;
  BootToken boot_token{};
};
using OtaAppInterfaceLoaderFn = const void* (*)(std::string_view wasm_path, std::string_view assets_dir, std::string_view release_tag);

namespace detail {
inline const uint8_t* u8(std::string_view s) noexcept { return reinterpret_cast<const uint8_t*>(s.data()); }
inline std::string env_var(const char* name) {
#if defined(_WIN32)
  const DWORD n = ::GetEnvironmentVariableA(name, nullptr, 0);
  if (n <= 1u) return {};
  std::string out(n - 1u, '\0');
  out.resize(::GetEnvironmentVariableA(name, out.data(), n));
  return out;
#else
  const char* v = std::getenv(name);
  return (v != nullptr && *v != '\0') ? std::string(v) : std::string{};
#endif
}
inline void set_env_var(const char* name, std::string_view val) noexcept {
#if defined(_WIN32)
  ::_putenv_s(name, std::string(val).c_str());
#else
  if (val.empty()) ::unsetenv(name); else ::setenv(name, std::string(val).c_str(), 1);
#endif
}
inline bool is_safe_app_id(std::string_view id) noexcept {
  if (id.empty() || id.find("..") != std::string_view::npos) return false;
  for (unsigned char c : id) if (c < 0x20u || c == 0x7fu || c == '/' || c == '\\') return false;
  return true;
}
inline std::mutex& slot_mu() noexcept { static std::mutex mu; return mu; }
inline BootSlotResult& slot_store() noexcept { static BootSlotResult slot; return slot; }
inline OtaAppInterfaceLoaderFn& loader_store() noexcept { static OtaAppInterfaceLoaderFn fn = nullptr; return fn; }
}  // namespace detail

inline void register_ota_app_interface_loader(OtaAppInterfaceLoaderFn loader) noexcept {
  std::lock_guard<std::mutex> lk(detail::slot_mu());
  detail::loader_store() = loader;
}

inline const void* load_ota_app_interface() {
  BootSlotResult s;
  OtaAppInterfaceLoaderFn loader = nullptr;
  {
    std::lock_guard<std::mutex> lk(detail::slot_mu());
    s = detail::slot_store();
    loader = detail::loader_store();
  }
  if (!loader || !s.activated || s.wasm_path.empty()) return nullptr;
  return loader(s.wasm_path, s.assets_dir, s.release_tag);
}

inline void sync_frame0_ota_release_env(std::string_view tag) noexcept { detail::set_env_var("NV_ACTIVE_OTA_RELEASE", tag); }

inline std::string default_app_data_dir(std::string_view app_id = {}) {
  if (std::string env = detail::env_var("NV_UPDATER_DATA_DIR"); !env.empty()) return env;
  std::string id(app_id);
  if (id.empty()) id = detail::env_var("NV_APP_ID");
#if defined(__OBJC__)
  if (id.empty()) if (NSString* bid = NSBundle.mainBundle.bundleIdentifier; bid.length > 0 && bid.UTF8String) id = bid.UTF8String;
#endif
  if (id.empty()) id = "nativeview";
  if (!detail::is_safe_app_id(id)) return {};
#if defined(__OBJC__)
  if (NSString* base = NSSearchPathForDirectoriesInDomains(NSApplicationSupportDirectory, NSUserDomainMask, YES).firstObject;
      base.length > 0 && base.UTF8String) return std::string(base.UTF8String) + "/" + id + "/nv_updater";
#endif
#if defined(__APPLE__)
  if (std::string home = detail::env_var("HOME"); !home.empty()) return home + "/Library/Application Support/" + id + "/nv_updater";
#elif defined(_WIN32)
  if (std::string base = detail::env_var("LOCALAPPDATA"); !base.empty()) return base + "\\" + id + "\\nv_updater";
#elif defined(__unix__)
  if (std::string xdg = detail::env_var("XDG_DATA_HOME"); !xdg.empty()) return xdg + "/" + id + "/nv_updater";
  if (std::string home = detail::env_var("HOME"); !home.empty()) return home + "/.local/share/" + id + "/nv_updater";
#endif
  return {};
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
    if (const int n = std::snprintf(buf, sizeof(buf), ":%llu:%llu", static_cast<unsigned long long>(sz), static_cast<unsigned long long>(mt)); n > 0)
      out.append(buf, static_cast<size_t>(n));
  }
#elif defined(__APPLE__) || defined(__unix__)
  struct stat st{};
  if (::stat(std::string(path).c_str(), &st) == 0) {
    char buf[96]{};
#if defined(__APPLE__)
    const long long ms = static_cast<long long>(st.st_mtimespec.tv_sec), mn = static_cast<long long>(st.st_mtimespec.tv_nsec);
#else
    const long long ms = static_cast<long long>(st.st_mtim.tv_sec), mn = static_cast<long long>(st.st_mtim.tv_nsec);
#endif
    if (const int n = std::snprintf(buf, sizeof(buf), ":%lld:%lld.%09lld", static_cast<long long>(st.st_size), ms, mn); n > 0)
      out.append(buf, static_cast<size_t>(n));
  }
#endif
}

inline std::string native_binary_fingerprint(std::string_view extra_binary_path = {}) {
  std::string fp;
#if defined(__APPLE__)
  uint32_t sz = 0u; (void)::_NSGetExecutablePath(nullptr, &sz);
  if (sz > 0u) {
    std::string exe(sz, '\0');
    if (::_NSGetExecutablePath(exe.data(), &sz) == 0) { exe.resize(std::char_traits<char>::length(exe.c_str())); append_file_fingerprint(fp, exe); }
  }
#elif defined(_WIN32)
  char buf[MAX_PATH]{};
  if (const DWORD n = ::GetModuleFileNameA(nullptr, buf, MAX_PATH); n > 0u && n < MAX_PATH) append_file_fingerprint(fp, std::string_view(buf, n));
#elif defined(__unix__)
  char buf[4096]{};
  if (const ssize_t n = ::readlink("/proc/self/exe", buf, sizeof(buf) - 1u); n > 0) append_file_fingerprint(fp, std::string_view(buf, static_cast<size_t>(n)));
#endif
  append_file_fingerprint(fp, extra_binary_path);
  return fp;
}

inline BootSlotResult resolve_boot_slot(std::string_view dir, std::string_view ver, std::string_view fp) {
  BootSlotResult out{};
  if (dir.empty()) return out;
  char wb[2048]{}, ab[2048]{}, sb[32]{}, ub[256]{};
  size_t wl = 0u, al = 0u, sl = 0u, ul = 0u; uint32_t flags = 0u; uint64_t gen = 0u;
  if (nv_updater_boot_resolve_slot_token(detail::u8(dir), dir.size(), detail::u8(ver), ver.size(), detail::u8(fp), fp.size(),
      reinterpret_cast<uint8_t*>(wb), sizeof(wb), &wl, reinterpret_cast<uint8_t*>(ab), sizeof(ab), &al, &flags,
      reinterpret_cast<uint8_t*>(sb), sizeof(sb), &sl, reinterpret_cast<uint8_t*>(ub), sizeof(ub), &ul, &gen) != 0) return out;
  out.ok = true; out.is_ota_slot = (flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT) != 0u; out.rolled_back = (flags & NV_UPDATER_BOOT_FLAG_ROLLED_BACK) != 0u;
  out.app_data_dir.assign(dir); out.native_version.assign(ver); out.native_fingerprint.assign(fp);
  if (wl > 0u && wl <= sizeof(wb)) out.wasm_path.assign(wb, wl);
  if (al > 0u && al <= sizeof(ab)) out.assets_dir.assign(ab, al);
  if (sl > 0u && sl <= sizeof(sb)) out.boot_token.slot.assign(sb, sl);
  if (ul > 0u && ul <= sizeof(ub)) out.boot_token.update_id.assign(ub, ul);
  out.boot_token.generation = gen;
  if (out.is_ota_slot) {
    char tb[512]{}; size_t tl = 0u;
    if (nv_updater_active_ota_release_tag(detail::u8(dir), dir.size(), detail::u8(ver), ver.size(), detail::u8(fp), fp.size(),
        reinterpret_cast<uint8_t*>(tb), sizeof(tb), &tl) == 0 && tl <= sizeof(tb)) out.release_tag.assign(tb, tl);
  }
  return out;
}

inline bool activate_boot_slot(BootSlotResult slot) {
  const bool ok_ota = slot.ok && slot.is_ota_slot &&
      (slot.assets_dir.empty() || nv_updater_activate_boot_assets(detail::u8(slot.assets_dir), slot.assets_dir.size()) == 0);
  if (!ok_ota) (void)nv_updater_activate_boot_assets(nullptr, 0u);
  slot.activated = ok_ota;
  detail::set_env_var("NV_ACTIVE_OTA_WASM", ok_ota ? std::string_view(slot.wasm_path) : std::string_view{});
  detail::set_env_var("NV_ACTIVE_OTA_ASSETS", ok_ota ? std::string_view(slot.assets_dir) : std::string_view{});
  sync_frame0_ota_release_env(ok_ota ? std::string_view(slot.release_tag) : std::string_view{});
  std::lock_guard<std::mutex> lk(detail::slot_mu());
  detail::slot_store() = std::move(slot);
  return ok_ota;
}

inline BootSlotResult active_boot_slot() { std::lock_guard<std::mutex> lk(detail::slot_mu()); return detail::slot_store(); }

inline BootSlotResult resolve_boot_from_config() {
  BootSlotResult out{};
  char wb[2048]{}, ab[2048]{}, tb[512]{}, sb[32]{}, ub[256]{};
  size_t wl = 0u, al = 0u, tl = 0u, sl = 0u, ul = 0u; uint32_t flags = 0u; uint64_t gen = 0u;
  if (nv_updater_boot_resolve_from_config(
          reinterpret_cast<uint8_t*>(wb), sizeof(wb), &wl,
          reinterpret_cast<uint8_t*>(ab), sizeof(ab), &al,
          reinterpret_cast<uint8_t*>(tb), sizeof(tb), &tl,
          reinterpret_cast<uint8_t*>(sb), sizeof(sb), &sl,
          reinterpret_cast<uint8_t*>(ub), sizeof(ub), &ul,
          &gen, &flags) != 0) return out;
  out.ok = true; out.from_config = true;
  out.is_ota_slot = (flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT) != 0u;
  out.rolled_back = (flags & NV_UPDATER_BOOT_FLAG_ROLLED_BACK) != 0u;
  if (wl > 0u && wl <= sizeof(wb)) out.wasm_path.assign(wb, wl);
  if (al > 0u && al <= sizeof(ab)) out.assets_dir.assign(ab, al);
  if (tl > 0u && tl <= sizeof(tb)) out.release_tag.assign(tb, tl);
  if (sl > 0u && sl <= sizeof(sb)) out.boot_token.slot.assign(sb, sl);
  if (ul > 0u && ul <= sizeof(ub)) out.boot_token.update_id.assign(ub, ul);
  out.boot_token.generation = gen;
  return out;
}

inline BootSlotResult boot_resolve_from_env(std::string_view extra_bin = {}, std::string_view ver_in = {}, std::string_view app_id = {}) {
  static std::once_flag once; static BootSlotResult cached{};
  std::call_once(once, [&]() {
    cached = resolve_boot_from_config();
    if (!cached.ok) {
      const std::string dir = default_app_data_dir(app_id);
      if (dir.empty()) return;
      std::string ver(ver_in);
      if (ver.empty()) ver = detail::env_var("NV_APP_VERSION");
#if defined(__OBJC__)
      if (ver.empty()) {
        NSDictionary* i = NSBundle.mainBundle.infoDictionary;
        NSString* s = [NSString stringWithFormat:@"%@+%@", i[@"CFBundleShortVersionString"] ?: @"0.0.0", i[@"CFBundleVersion"] ?: @"0"];
        if (const char* u = s.UTF8String; u != nullptr) ver = u;
      }
#endif
      cached = resolve_boot_slot(dir, ver, native_binary_fingerprint(extra_bin));
    }
    cached.activated = activate_boot_slot(cached);
  });
  return cached;
}

inline void boot_and_log(std::string_view extra_bin, const char* shell_tag) {
  if (const auto ota = boot_resolve_from_env(extra_bin); ota.activated)
    std::fprintf(stderr, "[%s] activated OTA slot %s (%s)\n", shell_tag, ota.boot_token.slot.c_str(), ota.release_tag.c_str());
  else if (ota.rolled_back) std::fprintf(stderr, "[%s] rolled back unstable OTA slot\n", shell_tag);
}

inline bool mark_active_boot_healthy() noexcept {
  const BootSlotResult s = active_boot_slot();
  if (!s.ok) return false;
  if (s.from_config) return nv_updater_boot_mark_healthy() == 0;
  return !s.app_data_dir.empty() && nv_updater_mark_healthy_token(
      detail::u8(s.app_data_dir), s.app_data_dir.size(), detail::u8(s.native_version), s.native_version.size(),
      detail::u8(s.native_fingerprint), s.native_fingerprint.size(), detail::u8(s.boot_token.slot), s.boot_token.slot.size(),
      detail::u8(s.boot_token.update_id), s.boot_token.update_id.size(), s.boot_token.generation) == 0;
}

inline bool mark_boot_healthy(std::string_view dir, std::string_view ver, std::string_view fp) noexcept {
  return !dir.empty() && nv_updater_mark_healthy(detail::u8(dir), dir.size(), detail::u8(ver), ver.size(), detail::u8(fp), fp.size()) == 0;
}

}  // namespace nv::updater
