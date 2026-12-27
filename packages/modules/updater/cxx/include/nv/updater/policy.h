/* Single-source C11 policy accessors and boot/platform bridge declarations for `updater`. */
#ifndef NV_UPDATER_POLICY_H
#define NV_UPDATER_POLICY_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#if defined(__has_include) && __has_include("nv_updater_policy.generated.h")
#include "nv_updater_policy.generated.h"
#define NV_UPDATER_HAS_GENERATED_POLICY 1
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define NV_UPDATER_BOOT_FLAG_OTA_SLOT    (1u << 0)
#define NV_UPDATER_BOOT_FLAG_ROLLED_BACK (1u << 1)
#define NV_UPDATER_NATIVE_BOOT_CLEAN           0
#define NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH 1
#define NV_UPDATER_NATIVE_BOOT_CONFIRMED       2
#define NV_UPDATER_NATIVE_BOOT_ROLLED_BACK     3
#define NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT   4
#define NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED 5
#define NV_UPDATER_PLATFORM_COMPLETION_OK        0
#define NV_UPDATER_PLATFORM_COMPLETION_CANCELLED 1
#define NV_UPDATER_PLATFORM_COMPLETION_FAILED   (-1)

#if defined(NV_UPDATER_HAS_GENERATED_POLICY)
static inline uint32_t nv_updater_max_manifest_bytes(void) { return (uint32_t)NV_MAX_MANIFEST_BYTES; }
static inline uint32_t nv_updater_max_wasm_bytes(void) { return (uint32_t)NV_MAX_WASM_BYTES; }
static inline uint32_t nv_updater_max_ota_asset_bytes(void) { return (uint32_t)NV_MAX_OTA_ASSET_BYTES; }
static inline uint32_t nv_updater_max_state_file_bytes(void) { return (uint32_t)NV_MAX_STATE_FILE_BYTES; }
static inline uint32_t nv_updater_max_boot_attempts(void) { return (uint32_t)NV_MAX_BOOT_ATTEMPTS; }
static inline uint32_t nv_updater_max_blacklist_entries(void) { return (uint32_t)NV_MAX_BLACKLIST_ENTRIES; }
static inline uint32_t nv_updater_progress_min_interval_ms(void) { return (uint32_t)NV_PROGRESS_MIN_INTERVAL_MS; }
static inline uint32_t nv_updater_progress_min_bytes_delta(void) { return (uint32_t)NV_PROGRESS_MIN_BYTES_DELTA; }
static inline uint32_t nv_updater_default_health_watchdog_ms(void) { return (uint32_t)NV_DEFAULT_HEALTH_WATCHDOG_MS; }
static inline uint32_t nv_updater_min_check_interval_ms(void) { return (uint32_t)NV_MIN_CHECK_INTERVAL_MS; }
#endif

int32_t nv_updater_reconcile_native_boot(void);
int32_t nv_updater_reconcile_native_boot_ex(uint8_t* out_relaunch_buf, size_t out_relaunch_cap, size_t* out_relaunch_len);
int32_t nv_updater_relaunch_executable(const uint8_t* path_ptr, size_t path_len);
int32_t nv_updater_prepare_ota_boot(uint64_t* out_boot_token, uint8_t* out_wasm_path_buf, size_t out_wasm_path_cap, size_t* out_wasm_path_len, uint8_t* out_assets_dir_buf, size_t out_assets_dir_cap, size_t* out_assets_dir_len, uint8_t* out_release_tag_buf, size_t out_release_tag_cap, size_t* out_release_tag_len, uint8_t* out_wasm_sha_buf, size_t out_wasm_sha_cap, size_t* out_wasm_sha_len, uint8_t* out_assets_sha_buf, size_t out_assets_sha_cap, size_t* out_assets_sha_len, uint32_t* out_flags);
int32_t nv_updater_commit_ota_boot(uint64_t boot_token);
int32_t nv_updater_abort_ota_boot(uint64_t boot_token);
int32_t nv_updater_mark_ota_boot_healthy(uint64_t boot_token);
int32_t nv_updater_read_verified_ota_asset(const uint8_t* uri_ptr, size_t uri_len, uint64_t max_bytes, uint8_t** out_buf, size_t* out_len, uint64_t* out_size);
void nv_updater_free_buffer(uint8_t* ptr, size_t len);
int32_t nv_updater_boot_resolve_from_config(uint8_t* out_wasm_path_buf, size_t out_wasm_path_cap, size_t* out_wasm_path_len, uint8_t* out_assets_dir_buf, size_t out_assets_dir_cap, size_t* out_assets_dir_len, uint8_t* out_release_tag_buf, size_t out_release_tag_cap, size_t* out_release_tag_len, uint8_t* out_slot_buf, size_t out_slot_cap, size_t* out_slot_len, uint8_t* out_update_id_buf, size_t out_update_id_cap, size_t* out_update_id_len, uint64_t* out_generation, uint32_t* out_flags);
int32_t nv_updater_boot_expected_digests(uint8_t* out_wasm_sha_buf, size_t out_wasm_sha_cap, size_t* out_wasm_sha_len, uint8_t* out_assets_sha_buf, size_t out_assets_sha_cap, size_t* out_assets_sha_len);
int32_t nv_updater_boot_mark_healthy(void);
int32_t nv_updater_boot_rollback(void);
int32_t nv_updater_set_default_data_dir(const uint8_t* ptr, size_t len);
int32_t nv_updater_set_embedded_config_json(const uint8_t* ptr, size_t len);
int32_t nv_updater_get_app_store_id(uint8_t* out_buf, size_t out_cap, size_t* out_len);
int32_t nv_updater_get_msix_appinstaller_uri(uint8_t* out_buf, size_t out_cap, size_t* out_len);
int32_t nv_updater_boot_resolve_slot(const uint8_t* app_data_dir_ptr, size_t app_data_dir_len, const uint8_t* native_version_ptr, size_t native_version_len, const uint8_t* native_fingerprint_ptr, size_t native_fingerprint_len, uint8_t* out_wasm_path_buf, size_t out_wasm_path_cap, size_t* out_wasm_path_len, uint8_t* out_assets_dir_buf, size_t out_assets_dir_cap, size_t* out_assets_dir_len, uint32_t* out_flags);
int32_t nv_updater_boot_resolve_slot_token(const uint8_t* app_data_dir_ptr, size_t app_data_dir_len, const uint8_t* native_version_ptr, size_t native_version_len, const uint8_t* native_fingerprint_ptr, size_t native_fingerprint_len, uint8_t* out_wasm_path_buf, size_t out_wasm_path_cap, size_t* out_wasm_path_len, uint8_t* out_assets_dir_buf, size_t out_assets_dir_cap, size_t* out_assets_dir_len, uint32_t* out_flags, uint8_t* out_slot_buf, size_t out_slot_cap, size_t* out_slot_len, uint8_t* out_update_id_buf, size_t out_update_id_cap, size_t* out_update_id_len, uint64_t* out_generation);
int32_t nv_updater_mark_healthy(const uint8_t* app_data_dir_ptr, size_t app_data_dir_len, const uint8_t* native_version_ptr, size_t native_version_len, const uint8_t* native_fingerprint_ptr, size_t native_fingerprint_len);
int32_t nv_updater_mark_healthy_token(const uint8_t* app_data_dir_ptr, size_t app_data_dir_len, const uint8_t* native_version_ptr, size_t native_version_len, const uint8_t* native_fingerprint_ptr, size_t native_fingerprint_len, const uint8_t* slot_ptr, size_t slot_len, const uint8_t* update_id_ptr, size_t update_id_len, uint64_t generation);
int32_t nv_updater_active_ota_release_tag(const uint8_t* app_data_dir_ptr, size_t app_data_dir_len, const uint8_t* native_version_ptr, size_t native_version_len, const uint8_t* native_fingerprint_ptr, size_t native_fingerprint_len, uint8_t* out_buf, size_t out_cap, size_t* out_len);
int32_t nv_updater_activate_boot_assets(const uint8_t* assets_dir_ptr, size_t assets_dir_len);

typedef struct NvUpdatePlatformBridge {
  void* ctx;
  int32_t (*check_store_update)(void* ctx);
  int32_t (*present_store_sheet)(void* ctx);
  int32_t (*verify_os_signature)(void* ctx, const uint8_t* path_ptr, size_t path_len);
} NvUpdatePlatformBridge;

typedef void (*NvUpdaterDestroyCtxFn)(void* ctx);
typedef void (*NvUpdaterCacheInvalidateFn)(void* ctx);

uint64_t nv_updater_register_platform_bridge(const NvUpdatePlatformBridge* bridge);
uint64_t nv_updater_register_platform_bridge_with_destructor(const NvUpdatePlatformBridge* bridge, NvUpdaterDestroyCtxFn destroy_ctx);
bool nv_updater_unregister_platform_bridge_gen(uint64_t generation);
int32_t nv_updater_unregister_platform_bridge(void);
uint8_t nv_updater_detect_install_origin(void);
int32_t nv_updater_check_store_update(void);
int32_t nv_updater_check_store_update_ex(uint8_t force_refresh);
int32_t nv_updater_invalidate_store_cache(void);
int32_t nv_updater_register_store_cache_invalidator(void* ctx, NvUpdaterCacheInvalidateFn invalidate);
int32_t nv_updater_present_store_sheet(void);
int32_t nv_updater_verify_os_signature(const uint8_t* path_ptr, size_t path_len);
int32_t nv_updater_report_platform_progress(const uint8_t* update_id_ptr, size_t update_id_len, uint64_t bytes_downloaded, uint64_t total_bytes, uint8_t has_total, uint8_t is_delta);
int32_t nv_updater_report_platform_completion(const uint8_t* update_id_ptr, size_t update_id_len, int32_t status, const uint8_t* error_msg_ptr, size_t error_msg_len);

#ifdef __cplusplus
}
#endif

#endif /* NV_UPDATER_POLICY_H */
