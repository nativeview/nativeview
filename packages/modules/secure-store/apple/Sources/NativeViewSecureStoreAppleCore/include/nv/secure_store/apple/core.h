/* Canonical Apple (macOS & iOS/tvOS/watchOS/visionOS Security.framework Keychain) C-ABI core.
 * On macOS 10.15+, prefers the Data Protection Keychain (`kSecUseDataProtectionKeychain`) for
 * entitled bundles and falls back to non-interactive legacy `login.keychain-db` for unsigned
 * CLI/dev binaries and pre-migration items.
 * Compiled identically by SwiftPM (`NativeViewSecureStoreAppleCore`), CMake (`nv_secure_store_apple`),
 * `hosts/ios-shell/CMakeLists.txt`, and Cargo (`nativeview-secure-store` `build.rs`). */
#ifndef NV_SECURE_STORE_APPLE_CORE_H
#define NV_SECURE_STORE_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_SECURE_STORE_APPLE_OK 0
#define NV_SECURE_STORE_APPLE_OK_NONE 1
#define NV_SECURE_STORE_APPLE_UNSUPPORTED -2
#define NV_SECURE_STORE_APPLE_PERMISSION_DENIED -3
#define NV_SECURE_STORE_APPLE_INVALID_ARG -4
#define NV_SECURE_STORE_APPLE_NOT_FOUND -5
#define NV_SECURE_STORE_APPLE_CANCELLED -6
#define NV_SECURE_STORE_APPLE_IO_ERROR -7
#define NV_SECURE_STORE_APPLE_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_SECURE_STORE_APPLE_RUST_BUILD
#define nv_secure_store_apple_get nv_secure_store_apple_rs_get
#define nv_secure_store_apple_set nv_secure_store_apple_rs_set
#define nv_secure_store_apple_delete nv_secure_store_apple_rs_delete
#endif

/* Invoked synchronously while secret bytes remain valid (`ptr` is non-NULL; `len` may be 0). */
typedef void (*nv_secure_store_apple_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Reads secret bytes for `(service, account)`. Returns `NV_SECURE_STORE_APPLE_OK` after
 * calling `on_bytes`, or `NV_SECURE_STORE_APPLE_OK_NONE` when the item is absent.
 * If non-NULL, `*out_os_status` receives the raw `OSStatus` on error (0 on success). */
int32_t nv_secure_store_apple_get(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    nv_secure_store_apple_bytes_cb on_bytes,
    void* ctx,
    int32_t* out_os_status);

/* Inserts or updates `(service, account)` with `secret`. Retries `SecItemAdd` once if a
 * concurrent deleter removed the item between `SecItemAdd` and `SecItemUpdate`. */
int32_t nv_secure_store_apple_set(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    const uint8_t* secret,
    size_t secret_len,
    int32_t* out_os_status);

/* Deletes `(service, account)`, setting `*out_deleted` to 1 if removed or 0 if absent. */
int32_t nv_secure_store_apple_delete(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    uint8_t* out_deleted,
    int32_t* out_os_status);

#ifdef __cplusplus
}
#endif

#endif /* NV_SECURE_STORE_APPLE_CORE_H */
