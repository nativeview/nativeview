#include "../../../../../../core/host-cxx/include/nv/generated/nv_abi.generated.h"
#include "../../../../cxx/include/nv/storage/StorageHybridAbi.generated.h"

uint32_t nv_mod_storage_swift_abi_service_id(void) { return NV_MOD_STORAGE_SERVICE_ID; }

/*
 * Weak fallbacks for standalone SwiftPM builds where the Rust `export_storage_direct!`
 * staticlib is not linked. When linked alongside a Rust cdylib/staticlib exporting strong
 * `nv_mod_storage_*` symbols, the linker resolves to the Rust WAL engine transparently.
 */
#if defined(__GNUC__) || defined(__clang__)
#define NV_STORAGE_WEAK __attribute__((weak))
#else
#define NV_STORAGE_WEAK
#endif

NV_STORAGE_WEAK uint32_t nv_mod_storage_abi_version(void) { return 0u; }
NV_STORAGE_WEAK uint64_t nv_mod_storage_schema_hash(void) { return 0u; }
NV_STORAGE_WEAK NvAppHandle nv_mod_storage_create(void) { return NULL; }
NV_STORAGE_WEAK void nv_mod_storage_destroy(NvAppHandle handle) { (void)handle; }

NV_STORAGE_WEAK int32_t nv_mod_storage_get(
    NvAppHandle handle,
    const uint8_t* namespace__ptr,
    size_t namespace__len,
    const uint8_t* key_ptr,
    size_t key_len,
    NvBytesSink on_ok,
    void* ok_ctx
) {
    (void)handle;
    (void)namespace__ptr;
    (void)namespace__len;
    (void)key_ptr;
    (void)key_len;
    (void)on_ok;
    (void)ok_ctx;
    return NV_MOD_UNSUPPORTED;
}

NV_STORAGE_WEAK int32_t nv_mod_storage_put(
    NvAppHandle handle,
    const uint8_t* namespace__ptr,
    size_t namespace__len,
    const uint8_t* key_ptr,
    size_t key_len,
    const uint8_t* value_ptr,
    size_t value_len
) {
    (void)handle;
    (void)namespace__ptr;
    (void)namespace__len;
    (void)key_ptr;
    (void)key_len;
    (void)value_ptr;
    (void)value_len;
    return NV_MOD_UNSUPPORTED;
}

NV_STORAGE_WEAK int32_t nv_mod_storage_delete(
    NvAppHandle handle,
    const uint8_t* namespace__ptr,
    size_t namespace__len,
    const uint8_t* key_ptr,
    size_t key_len,
    uint8_t* out_ok
) {
    (void)handle;
    (void)namespace__ptr;
    (void)namespace__len;
    (void)key_ptr;
    (void)key_len;
    if (out_ok != NULL) {
        *out_ok = 0u;
    }
    return NV_MOD_UNSUPPORTED;
}

NV_STORAGE_WEAK int32_t nv_mod_storage_submit_batch(
    NvAppHandle handle,
    const uint8_t* cmds_ptr,
    size_t cmds_len,
    uint32_t* out_failed_op,
    NvBytesSink on_ok,
    void* ok_ctx
) {
    (void)handle;
    (void)cmds_ptr;
    (void)cmds_len;
    if (out_failed_op != NULL) {
        *out_failed_op = NV_DIRECT_BATCH_NO_OP_INDEX;
    }
    (void)on_ok;
    (void)ok_ctx;
    return NV_MOD_UNSUPPORTED;
}
