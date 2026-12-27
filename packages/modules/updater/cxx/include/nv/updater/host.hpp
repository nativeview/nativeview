#pragma once
#include <nv/updater/policy.h>
#if defined(NV_HAS_OTA_GUEST) && NV_HAS_OTA_GUEST
#include <nv/guest_wasm/ota_bridge.h>
#endif
#if defined(__has_include)
#if defined(__OBJC__) && __has_include(<nv/assets/apple.h>)
#import <nv/assets/apple.h>
#define NV_UPDATER_HAS_APPLE_ASSETS_OVERRIDE 1
#elif __has_include(<nv/assets/file.hpp>)
#include <nv/assets/file.hpp>
#define NV_UPDATER_HAS_CXX_ASSETS_OVERRIDE 1
#endif
#endif
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <string_view>
#if defined(_WIN32)
#include <windows.h>
#else
#if defined(__APPLE__)
#include <TargetConditionals.h>
#endif
#include <dlfcn.h>
#include <unistd.h>
#endif

namespace nv::updater {

using NvOtaGetInterfaceFn = const void* (*)(uint32_t);
using OtaAppInterfaceLoaderFn = NvOtaGetInterfaceFn (*)(
    std::string_view wasm_path, std::string_view assets_dir, std::string_view release_tag,
    std::string_view expected_wasm_sha256, std::string_view expected_assets_manifest_sha256);

struct BootSlotResult {
  bool ok = false, is_ota_slot = false, rolled_back = false, activated = false;
  uint64_t boot_token = 0u;
  int32_t native_boot_status = NV_UPDATER_NATIVE_BOOT_CLEAN;
  std::string relaunch_executable;
  std::string wasm_path, assets_dir, release_tag, expected_wasm_sha256, expected_assets_manifest_sha256;
  std::string prev_release_env;
};

namespace detail {
inline const uint8_t* u8(std::string_view s) noexcept { return reinterpret_cast<const uint8_t*>(s.data()); }
inline std::string get_env_var(const char* name) {
  const char* v = std::getenv(name); return v ? std::string(v) : std::string{};
}
inline void set_env_var(const char* name, std::string_view val) noexcept {
#if defined(_WIN32)
  ::_putenv_s(name, std::string(val).c_str());
#else
  if (val.empty()) ::unsetenv(name); else ::setenv(name, std::string(val).c_str(), 1);
#endif
}
inline std::mutex& slot_mu() noexcept { static std::mutex mu; return mu; }
inline BootSlotResult& slot_store() noexcept { static BootSlotResult slot; return slot; }
inline OtaAppInterfaceLoaderFn& loader_store() noexcept { static OtaAppInterfaceLoaderFn fn = nullptr; return fn; }

inline void try_relaunch_restored_executable(const std::string& exe_path) noexcept {
  if (exe_path.empty() || get_env_var("NV_UPDATER_NO_RELAUNCH") == "1") return;
#if defined(_WIN32)
  const int wlen = ::MultiByteToWideChar(CP_UTF8, 0, exe_path.c_str(), -1, nullptr, 0);
  if (wlen <= 1) return;
  std::wstring wexe(static_cast<size_t>(wlen), L'\0');
  if (::MultiByteToWideChar(CP_UTF8, 0, exe_path.c_str(), -1, wexe.data(), wlen) <= 0) return;
  STARTUPINFOW si{}; si.cb = sizeof(si);
  PROCESS_INFORMATION pi{};
  if (::CreateProcessW(wexe.c_str(), nullptr, nullptr, nullptr, FALSE, 0, nullptr, nullptr, &si, &pi)) {
    ::CloseHandle(pi.hThread); ::CloseHandle(pi.hProcess); ::_exit(0);
  }
#elif !defined(TARGET_OS_IPHONE) || !TARGET_OS_IPHONE
  std::string mut = exe_path;
  char* argv[] = { mut.data(), nullptr };
  (void)::execv(mut.c_str(), argv);
#endif
}

#if defined(NV_UPDATER_HAS_CXX_ASSETS_OVERRIDE)
inline NvAssetStatus ota_asset_override_cxx(std::string_view uri, uint64_t max_bytes,
                                            std::vector<uint8_t>& out_bytes, uint64_t& out_size) {
  uint8_t* ptr = nullptr; size_t len = 0u; uint64_t sz = 0u;
  const int32_t rc = nv_updater_read_verified_ota_asset(u8(uri), uri.size(), max_bytes, &ptr, &len, &sz);
  out_size = sz;
  if (rc == NV_ASSET_OK) {
    if (ptr != nullptr && len > 0u) { out_bytes.assign(ptr, ptr + len); nv_updater_free_buffer(ptr, len); }
    return NV_ASSET_OK;
  }
  if (ptr != nullptr) nv_updater_free_buffer(ptr, len);
  return static_cast<NvAssetStatus>(rc);
}
#endif

#if defined(NV_UPDATER_HAS_APPLE_ASSETS_OVERRIDE)
inline NSData* ota_asset_override_apple(const char* uri, size_t uri_len, uint64_t max_bytes,
                                        NvAssetStatus* status, uint64_t* size_out) {
  uint8_t* ptr = nullptr; size_t len = 0u; uint64_t sz = 0u;
  const int32_t rc = nv_updater_read_verified_ota_asset(
      reinterpret_cast<const uint8_t*>(uri), uri_len, max_bytes, &ptr, &len, &sz);
  if (status != nullptr) *status = static_cast<NvAssetStatus>(rc);
  if (size_out != nullptr) *size_out = sz;
  if (rc != NV_ASSET_OK) {
    if (ptr != nullptr) nv_updater_free_buffer(ptr, len);
    return nil;
  }
  if (ptr == nullptr || len == 0u) return [NSData data];
  return [[NSData alloc] initWithBytesNoCopy:ptr length:len deallocator:^(void* p, NSUInteger l) {
    nv_updater_free_buffer(static_cast<uint8_t*>(p), static_cast<size_t>(l));
  }];
}
#endif

inline void install_asset_override_hook(bool enable) noexcept {
#if defined(NV_UPDATER_HAS_APPLE_ASSETS_OVERRIDE)
  nv_asset_apple_set_override_resolver(enable ? &ota_asset_override_apple : NULL);
#elif defined(NV_UPDATER_HAS_CXX_ASSETS_OVERRIDE)
  nv::assets::set_override_resolver(enable ? &ota_asset_override_cxx : nullptr);
#else
  (void)enable;
#endif
}

inline NvOtaGetInterfaceFn invoke_default_ota_guest_loader(
    std::string_view wasm, std::string_view assets, std::string_view tag,
    std::string_view wasm_sha, std::string_view assets_sha) noexcept {
#if defined(NV_HAS_OTA_GUEST) && NV_HAS_OTA_GUEST
  return ::nv_ota_guest_open_interface(u8(wasm), wasm.size(), u8(assets), assets.size(), u8(tag), tag.size(),
                                       u8(wasm_sha), wasm_sha.size(), u8(assets_sha), assets_sha.size());
#else
  using OpenFn = NvOtaGetInterfaceFn (*)(const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t,
                                         const uint8_t*, size_t, const uint8_t*, size_t);
#if defined(_WIN32)
  auto* open = reinterpret_cast<OpenFn>(::GetProcAddress(::GetModuleHandleW(nullptr), "nv_ota_guest_open_interface"));
#else
  auto* open = reinterpret_cast<OpenFn>(::dlsym(RTLD_DEFAULT, "nv_ota_guest_open_interface"));
#endif
  return open ? open(u8(wasm), wasm.size(), u8(assets), assets.size(), u8(tag), tag.size(),
                     u8(wasm_sha), wasm_sha.size(), u8(assets_sha), assets_sha.size()) : nullptr;
#endif
}
}  // namespace detail

inline void sync_frame0_ota_release_env(std::string_view tag) noexcept { detail::set_env_var("NV_ACTIVE_OTA_RELEASE", tag); }
inline void register_ota_app_interface_loader(OtaAppInterfaceLoaderFn loader) noexcept {
  std::lock_guard<std::mutex> lk(detail::slot_mu()); detail::loader_store() = loader;
}
inline BootSlotResult active_boot_slot() {
  std::lock_guard<std::mutex> lk(detail::slot_mu()); return detail::slot_store();
}

inline BootSlotResult resolve_boot_from_config() {
  BootSlotResult out{};
  char rb[2048]{}; size_t rl = 0u;
  out.native_boot_status = nv_updater_reconcile_native_boot_ex(reinterpret_cast<uint8_t*>(rb), sizeof(rb), &rl);
  if (rl > 0u && rl <= sizeof(rb)) out.relaunch_executable.assign(rb, rl);
  if (out.native_boot_status == NV_UPDATER_NATIVE_BOOT_ROLLED_BACK && !out.relaunch_executable.empty()) {
    detail::try_relaunch_restored_executable(out.relaunch_executable);
  }
  out.prev_release_env = detail::get_env_var("NV_ACTIVE_OTA_RELEASE");
  char wb[2048]{}, ab[2048]{}, tb[512]{}, ws[96]{}, as[96]{};
  size_t wl = 0u, al = 0u, tl = 0u, wsl = 0u, asl = 0u;
  uint32_t flags = 0u; uint64_t tok = 0u;
  if (nv_updater_prepare_ota_boot(
          &tok, reinterpret_cast<uint8_t*>(wb), sizeof(wb), &wl, reinterpret_cast<uint8_t*>(ab), sizeof(ab), &al,
          reinterpret_cast<uint8_t*>(tb), sizeof(tb), &tl, reinterpret_cast<uint8_t*>(ws), sizeof(ws), &wsl,
          reinterpret_cast<uint8_t*>(as), sizeof(as), &asl, &flags) != 0) return out;
  out.ok = true; out.boot_token = tok;
  out.is_ota_slot = (flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT) != 0u;
  out.rolled_back = (flags & NV_UPDATER_BOOT_FLAG_ROLLED_BACK) != 0u;
  if (wl > 0u && wl <= sizeof(wb)) out.wasm_path.assign(wb, wl);
  if (al > 0u && al <= sizeof(ab)) out.assets_dir.assign(ab, al);
  if (tl > 0u && tl <= sizeof(tb)) out.release_tag.assign(tb, tl);
  if (wsl > 0u && wsl <= sizeof(ws)) out.expected_wasm_sha256.assign(ws, wsl);
  if (asl > 0u && asl <= sizeof(as)) out.expected_assets_manifest_sha256.assign(as, asl);
  return out;
}

inline BootSlotResult boot_resolve_from_env(std::string_view = {}, std::string_view = {}, std::string_view = {}) {
  static std::once_flag once;
  static BootSlotResult cached{};
  std::call_once(once, [&]() {
    cached = resolve_boot_from_config();
    std::lock_guard<std::mutex> lk(detail::slot_mu());
    detail::slot_store() = cached;
  });
  return cached;
}

inline void abort_prepared_ota_boot() noexcept {
  uint64_t tok = 0u; std::string prev_rel;
  { std::lock_guard<std::mutex> lk(detail::slot_mu());
    auto& st = detail::slot_store();
    tok = st.boot_token; prev_rel = st.prev_release_env;
    st.boot_token = 0u; st.activated = false; st.is_ota_slot = false; st.rolled_back = true; }
  detail::install_asset_override_hook(false);
  detail::set_env_var("NV_ACTIVE_OTA_WASM", {}); detail::set_env_var("NV_ACTIVE_OTA_ASSETS", {});
  detail::set_env_var("NV_ACTIVE_OTA_RELEASE", prev_rel);
  if (tok != 0u) (void)nv_updater_abort_ota_boot(tok);
}

inline bool commit_prepared_ota_boot() noexcept {
  BootSlotResult s;
  { std::lock_guard<std::mutex> lk(detail::slot_mu()); s = detail::slot_store(); }
  if (!s.ok || !s.is_ota_slot || s.boot_token == 0u) return false;
  if (nv_updater_commit_ota_boot(s.boot_token) != 0) { abort_prepared_ota_boot(); return false; }
  detail::install_asset_override_hook(true);
  detail::set_env_var("NV_ACTIVE_OTA_WASM", s.wasm_path);
  detail::set_env_var("NV_ACTIVE_OTA_ASSETS", s.assets_dir);
  sync_frame0_ota_release_env(s.release_tag);
  { std::lock_guard<std::mutex> lk(detail::slot_mu()); detail::slot_store().activated = true; }
  return true;
}

inline NvOtaGetInterfaceFn load_ota_app_interface() {
  BootSlotResult s; OtaAppInterfaceLoaderFn loader = nullptr;
  { std::lock_guard<std::mutex> lk(detail::slot_mu()); s = detail::slot_store(); loader = detail::loader_store(); }
  if (!s.ok || !s.is_ota_slot || s.boot_token == 0u || s.wasm_path.empty() || s.expected_wasm_sha256.empty()) return nullptr;
  NvOtaGetInterfaceFn iface = loader
      ? loader(s.wasm_path, s.assets_dir, s.release_tag, s.expected_wasm_sha256, s.expected_assets_manifest_sha256)
      : detail::invoke_default_ota_guest_loader(
            s.wasm_path, s.assets_dir, s.release_tag, s.expected_wasm_sha256, s.expected_assets_manifest_sha256);
  if (iface == nullptr) { abort_prepared_ota_boot(); return nullptr; }
  return iface;
}

inline void boot_and_log(std::string_view extra_bin, const char* shell_tag) {
  const auto ota = boot_resolve_from_env(extra_bin);
#ifdef NV_HOST_SHELL_SESSION_TX_HOOKS
  nv::host::set_launch_interface_tx_hooks(&commit_prepared_ota_boot, &abort_prepared_ota_boot);
#endif
  if (ota.native_boot_status == NV_UPDATER_NATIVE_BOOT_ROLLED_BACK)
    std::fprintf(stderr, "[%s] native rollback restored previous release before OTA boot\n", shell_tag);
  if (!ota.ok) std::fprintf(stderr, "[%s] updater config unavailable; booting embedded native app\n", shell_tag);
  else if (ota.is_ota_slot) std::fprintf(stderr, "[%s] prepared OTA slot (%s) pending module attach\n", shell_tag, ota.release_tag.c_str());
  else if (ota.rolled_back) std::fprintf(stderr, "[%s] rolled back unstable OTA slot\n", shell_tag);
}

inline bool mark_active_boot_healthy() noexcept {
  const BootSlotResult s = active_boot_slot();
  return s.ok && s.activated && s.boot_token != 0u && nv_updater_mark_ota_boot_healthy(s.boot_token) == 0;
}

}  // namespace nv::updater
