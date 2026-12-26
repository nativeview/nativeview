#pragma once
#include <nv/updater/policy.h>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <mutex>
#include <string>
#include <string_view>
#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

#if defined(NV_HAS_OTA_GUEST) && NV_HAS_OTA_GUEST
extern "C" const void* (*nv_ota_guest_open_interface(
    const uint8_t* wasm_path_ptr, size_t wasm_path_len,
    const uint8_t* assets_dir_ptr, size_t assets_dir_len,
    const uint8_t* release_tag_ptr, size_t release_tag_len,
    const uint8_t* expected_wasm_sha256_ptr, size_t expected_wasm_sha256_len,
    const uint8_t* expected_assets_manifest_sha256_ptr, size_t expected_assets_manifest_sha256_len))(uint32_t);
#endif

namespace nv::updater {

using NvOtaGetInterfaceFn = const void* (*)(uint32_t);
using OtaAppInterfaceLoaderFn = NvOtaGetInterfaceFn (*)(
    std::string_view wasm_path, std::string_view assets_dir, std::string_view release_tag,
    std::string_view expected_wasm_sha256, std::string_view expected_assets_manifest_sha256);

struct BootToken { std::string slot, update_id; uint64_t generation = 0u; };
struct BootSlotResult {
  bool ok = false, is_ota_slot = false, rolled_back = false, activated = false, from_config = false;
  std::string app_data_dir, native_version, native_fingerprint, wasm_path, assets_dir, release_tag;
  std::string expected_wasm_sha256, expected_assets_manifest_sha256;
  BootToken boot_token{};
};

namespace detail {
inline const uint8_t* u8(std::string_view s) noexcept { return reinterpret_cast<const uint8_t*>(s.data()); }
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
inline void clear_ota_env_and_assets() noexcept {
  (void)nv_updater_activate_boot_assets(nullptr, 0u);
  set_env_var("NV_ACTIVE_OTA_WASM", {}); set_env_var("NV_ACTIVE_OTA_ASSETS", {}); set_env_var("NV_ACTIVE_OTA_RELEASE", {});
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
  char wb[2048]{}, ab[2048]{}, tb[512]{}, sb[32]{}, ub[256]{}, ws[96]{}, as[96]{};
  size_t wl = 0u, al = 0u, tl = 0u, sl = 0u, ul = 0u, wsl = 0u, asl = 0u;
  uint32_t flags = 0u; uint64_t gen = 0u;
  if (nv_updater_boot_resolve_from_config(
          reinterpret_cast<uint8_t*>(wb), sizeof(wb), &wl, reinterpret_cast<uint8_t*>(ab), sizeof(ab), &al,
          reinterpret_cast<uint8_t*>(tb), sizeof(tb), &tl, reinterpret_cast<uint8_t*>(sb), sizeof(sb), &sl,
          reinterpret_cast<uint8_t*>(ub), sizeof(ub), &ul, &gen, &flags) != 0) return out;
  out.ok = true; out.from_config = true;
  out.is_ota_slot = (flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT) != 0u;
  out.rolled_back = (flags & NV_UPDATER_BOOT_FLAG_ROLLED_BACK) != 0u;
  if (wl > 0u && wl <= sizeof(wb)) out.wasm_path.assign(wb, wl);
  if (al > 0u && al <= sizeof(ab)) out.assets_dir.assign(ab, al);
  if (tl > 0u && tl <= sizeof(tb)) out.release_tag.assign(tb, tl);
  if (sl > 0u && sl <= sizeof(sb)) out.boot_token.slot.assign(sb, sl);
  if (ul > 0u && ul <= sizeof(ub)) out.boot_token.update_id.assign(ub, ul);
  out.boot_token.generation = gen;
  if (out.is_ota_slot && nv_updater_boot_expected_digests(
          reinterpret_cast<uint8_t*>(ws), sizeof(ws), &wsl, reinterpret_cast<uint8_t*>(as), sizeof(as), &asl) == 0) {
    if (wsl > 0u && wsl <= sizeof(ws)) out.expected_wasm_sha256.assign(ws, wsl);
    if (asl > 0u && asl <= sizeof(as)) out.expected_assets_manifest_sha256.assign(as, asl);
  }
  return out;
}

inline BootSlotResult boot_resolve_from_env(std::string_view = {}, std::string_view = {}, std::string_view = {}) {
  static std::once_flag once;
  static BootSlotResult cached{};
  std::call_once(once, [&]() {
    cached = resolve_boot_from_config();
    detail::clear_ota_env_and_assets();
    std::lock_guard<std::mutex> lk(detail::slot_mu());
    detail::slot_store() = cached;
  });
  return cached;
}

inline NvOtaGetInterfaceFn load_ota_app_interface() {
  BootSlotResult s; OtaAppInterfaceLoaderFn loader = nullptr;
  { std::lock_guard<std::mutex> lk(detail::slot_mu()); s = detail::slot_store(); loader = detail::loader_store(); }
  if (!s.ok || !s.is_ota_slot || s.wasm_path.empty() || s.expected_wasm_sha256.empty()) return nullptr;
  NvOtaGetInterfaceFn iface = loader
      ? loader(s.wasm_path, s.assets_dir, s.release_tag, s.expected_wasm_sha256, s.expected_assets_manifest_sha256)
      : detail::invoke_default_ota_guest_loader(
            s.wasm_path, s.assets_dir, s.release_tag, s.expected_wasm_sha256, s.expected_assets_manifest_sha256);
  const bool assets_ok = iface != nullptr &&
      (s.assets_dir.empty() || nv_updater_activate_boot_assets(detail::u8(s.assets_dir), s.assets_dir.size()) == 0);
  if (!assets_ok) {
    detail::clear_ota_env_and_assets();
    if (s.from_config) (void)nv_updater_boot_rollback();
    std::lock_guard<std::mutex> lk(detail::slot_mu());
    detail::slot_store().activated = false; detail::slot_store().rolled_back = true;
    return nullptr;
  }
  detail::set_env_var("NV_ACTIVE_OTA_WASM", s.wasm_path);
  detail::set_env_var("NV_ACTIVE_OTA_ASSETS", s.assets_dir);
  sync_frame0_ota_release_env(s.release_tag);
  { std::lock_guard<std::mutex> lk(detail::slot_mu()); detail::slot_store().activated = true; }
  return iface;
}

inline void boot_and_log(std::string_view extra_bin, const char* shell_tag) {
  const auto ota = boot_resolve_from_env(extra_bin);
  if (!ota.ok) std::fprintf(stderr, "[%s] updater config unavailable; booting embedded native app\n", shell_tag);
  else if (ota.is_ota_slot) std::fprintf(stderr, "[%s] resolved OTA slot %s (%s) pending guest init\n", shell_tag, ota.boot_token.slot.c_str(), ota.release_tag.c_str());
  else if (ota.rolled_back) std::fprintf(stderr, "[%s] rolled back unstable OTA slot\n", shell_tag);
}

inline bool mark_active_boot_healthy() noexcept {
  const BootSlotResult s = active_boot_slot();
  if (!s.ok || !s.activated) return false;
  if (s.from_config) return nv_updater_boot_mark_healthy() == 0;
  return !s.app_data_dir.empty() && nv_updater_mark_healthy_token(
      detail::u8(s.app_data_dir), s.app_data_dir.size(), detail::u8(s.native_version), s.native_version.size(),
      detail::u8(s.native_fingerprint), s.native_fingerprint.size(), detail::u8(s.boot_token.slot), s.boot_token.slot.size(),
      detail::u8(s.boot_token.update_id), s.boot_token.update_id.size(), s.boot_token.generation) == 0;
}

}  // namespace nv::updater
