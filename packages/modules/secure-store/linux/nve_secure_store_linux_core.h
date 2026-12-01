/* Canonical Linux Freedesktop Secret Service (`org.freedesktop.secrets` over GIO GDBus) C11 core.
 * Shared across `gtk-shell`, `qt-shell`, `libnve_os_modules`, and Rust (`skia-shell`) with zero
 * GTK or Qt UI dependency. Returns honest `NVE_SECURE_STORE_LINUX_UNSUPPORTED` when built without
 * GIO or when no session D-Bus Secret Service daemon is reachable. */
#ifndef NVE_SECURE_STORE_LINUX_CORE_H
#define NVE_SECURE_STORE_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_SECURE_STORE_LINUX_OK 0
#define NVE_SECURE_STORE_LINUX_OK_NONE 1
#define NVE_SECURE_STORE_LINUX_UNSUPPORTED -2
#define NVE_SECURE_STORE_LINUX_PERMISSION_DENIED -3
#define NVE_SECURE_STORE_LINUX_INVALID_ARG -4
#define NVE_SECURE_STORE_LINUX_IO_ERROR -7
#define NVE_SECURE_STORE_LINUX_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_SECURE_STORE_LINUX_RUST_BUILD
#define nve_secure_store_linux_get nve_secure_store_linux_rs_get
#define nve_secure_store_linux_set nve_secure_store_linux_rs_set
#define nve_secure_store_linux_delete nve_secure_store_linux_rs_delete
#endif

/* Invoked synchronously while secret bytes remain valid (`ptr` is non-NULL; `len` may be 0). */
typedef void (*nve_secure_store_linux_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Reads secret bytes for `(service, account)`. Returns `NVE_SECURE_STORE_LINUX_OK` after
 * calling `on_bytes`, or `NVE_SECURE_STORE_LINUX_OK_NONE` when absent. */
int32_t nve_secure_store_linux_get(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    nve_secure_store_linux_bytes_cb on_bytes,
    void* ctx);

/* Inserts or replaces `(service, account)` in the default Secret Service collection. */
int32_t nve_secure_store_linux_set(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    const uint8_t* secret,
    size_t secret_len);

/* Deletes all matching items for `(service, account)`, setting `*out_deleted` to 1 or 0. */
int32_t nve_secure_store_linux_delete(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    uint8_t* out_deleted);

#ifdef __cplusplus
}
#endif

#endif /* NVE_SECURE_STORE_LINUX_CORE_H */
