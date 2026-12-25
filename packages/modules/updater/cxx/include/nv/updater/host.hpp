#pragma once

#include <nv/updater/policy.h>

#include <cstdint>
#include <cstdlib>
#include <string>
#include <string_view>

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

inline BootSlotResult boot_resolve_from_env(
    std::string_view native_fingerprint,
    std::string_view native_version = {}) {
  if (const char* dir = std::getenv("NV_UPDATER_DATA_DIR"); dir != nullptr && *dir != '\0') {
    return resolve_boot_slot(dir, native_version, native_fingerprint);
  }
  return {};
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
