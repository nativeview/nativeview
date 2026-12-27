/* Single-source C11 declaration for `nv_ota_guest_open_interface` shared by native host shells. */
#ifndef NV_GUEST_WASM_OTA_BRIDGE_H
#define NV_GUEST_WASM_OTA_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef const void* (*NvOtaGetInterfaceFn)(uint32_t interface_id);

NvOtaGetInterfaceFn nv_ota_guest_open_interface(
    const uint8_t* wasm_path_ptr,
    size_t wasm_path_len,
    const uint8_t* assets_dir_ptr,
    size_t assets_dir_len,
    const uint8_t* release_tag_ptr,
    size_t release_tag_len,
    const uint8_t* expected_wasm_sha256_ptr,
    size_t expected_wasm_sha256_len,
    const uint8_t* expected_assets_manifest_sha256_ptr,
    size_t expected_assets_manifest_sha256_len);

#ifdef __cplusplus
}
#endif

#endif /* NV_GUEST_WASM_OTA_BRIDGE_H */
