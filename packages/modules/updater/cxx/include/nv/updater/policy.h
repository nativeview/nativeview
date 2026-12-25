/* Single-source C11 policy accessors and boot/platform bridge declarations for `updater`. */
#ifndef NV_UPDATER_POLICY_H
#define NV_UPDATER_POLICY_H

#include <stddef.h>
#include <stdint.h>

#include "nv_updater_policy.generated.h"

#ifdef __cplusplus
extern "C" {
#endif

static inline uint32_t nv_updater_max_manifest_bytes(void) {
  return (uint32_t)NV_MAX_MANIFEST_BYTES;
}

static inline uint32_t nv_updater_max_wasm_bytes(void) {
  return (uint32_t)NV_MAX_WASM_BYTES;
}

static inline uint32_t nv_updater_max_ota_asset_bytes(void) {
  return (uint32_t)NV_MAX_OTA_ASSET_BYTES;
}

static inline uint32_t nv_updater_max_state_file_bytes(void) {
  return (uint32_t)NV_MAX_STATE_FILE_BYTES;
}

static inline uint32_t nv_updater_max_boot_attempts(void) {
  return (uint32_t)NV_MAX_BOOT_ATTEMPTS;
}

static inline uint32_t nv_updater_max_blacklist_entries(void) {
  return (uint32_t)NV_MAX_BLACKLIST_ENTRIES;
}

static inline uint32_t nv_updater_progress_min_interval_ms(void) {
  return (uint32_t)NV_PROGRESS_MIN_INTERVAL_MS;
}

static inline uint32_t nv_updater_progress_min_bytes_delta(void) {
  return (uint32_t)NV_PROGRESS_MIN_BYTES_DELTA;
}

static inline uint32_t nv_updater_default_health_watchdog_ms(void) {
  return (uint32_t)NV_DEFAULT_HEALTH_WATCHDOG_MS;
}

static inline uint32_t nv_updater_min_check_interval_ms(void) {
  return (uint32_t)NV_MIN_CHECK_INTERVAL_MS;
}

/* C ABI boot hook: resolves the active or pending OTA slot before guest launch. */
int32_t nv_updater_boot_resolve_slot(
    const uint8_t* app_data_dir_ptr,
    size_t app_data_dir_len,
    const uint8_t* native_version_ptr,
    size_t native_version_len,
    const uint8_t* native_fingerprint_ptr,
    size_t native_fingerprint_len,
    uint8_t* out_wasm_path_buf,
    size_t out_wasm_path_cap,
    size_t* out_wasm_path_len,
    uint8_t* out_assets_dir_buf,
    size_t out_assets_dir_cap,
    size_t* out_assets_dir_len,
    uint32_t* out_flags);

/* C ABI boot hook: promotes the booted pending OTA slot to healthy. */
int32_t nv_updater_mark_healthy(
    const uint8_t* app_data_dir_ptr,
    size_t app_data_dir_len,
    const uint8_t* native_version_ptr,
    size_t native_version_len,
    const uint8_t* native_fingerprint_ptr,
    size_t native_fingerprint_len);

/* C vtable registered by thin Wave 2 OS store leaves. */
typedef struct NvUpdatePlatformBridge {
  void* ctx;
  int32_t (*check_store_update)(void* ctx);
  int32_t (*present_store_sheet)(void* ctx);
  int32_t (*verify_os_signature)(void* ctx, const uint8_t* path_ptr, size_t path_len);
} NvUpdatePlatformBridge;

#ifdef __cplusplus
}
#endif

#endif /* NV_UPDATER_POLICY_H */
