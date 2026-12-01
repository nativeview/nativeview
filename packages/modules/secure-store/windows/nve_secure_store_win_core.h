/* Canonical Windows Credential Manager (`advapi32` CredReadW/CredWriteW/CredDeleteW) C11 core.
 * Compiled identically by CMake (`nve_secure_store_win`) and Cargo (`nve-secure-store` `build.rs`).
 * Key validation and Win32 size limits run portably on every platform. */
#ifndef NVE_SECURE_STORE_WIN_CORE_H
#define NVE_SECURE_STORE_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_SECURE_STORE_WIN_OK 0
#define NVE_SECURE_STORE_WIN_OK_NONE 1
#define NVE_SECURE_STORE_WIN_UNSUPPORTED -2
#define NVE_SECURE_STORE_WIN_PERMISSION_DENIED -3
#define NVE_SECURE_STORE_WIN_INVALID_ARG -4
#define NVE_SECURE_STORE_WIN_IO_ERROR -7
#define NVE_SECURE_STORE_WIN_INTERNAL_ERROR -8

/* Win32 Credential Manager limits (`wincred.h`). */
#define NVE_SECURE_STORE_WIN_MAX_BLOB_BYTES 2560u
#define NVE_SECURE_STORE_WIN_MAX_TARGET_CHARS 32767u
#define NVE_SECURE_STORE_WIN_MAX_USERNAME_CHARS 513u

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_SECURE_STORE_WIN_RUST_BUILD
#define nve_secure_store_win_get nve_secure_store_win_rs_get
#define nve_secure_store_win_set nve_secure_store_win_rs_set
#define nve_secure_store_win_delete nve_secure_store_win_rs_delete
#endif

/* Invoked synchronously while credential blob bytes remain valid (`ptr` is non-NULL; `len` may be 0). */
typedef void (*nve_secure_store_win_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Reads secret bytes for `(service, account)` (`target = "nve:<service>/<account>"`).
 * Returns `NVE_SECURE_STORE_WIN_OK` after invoking `on_bytes`, or `NVE_SECURE_STORE_WIN_OK_NONE`
 * when absent. If non-NULL, `*out_win_err` receives `GetLastError()` on Win32 error (0 otherwise). */
int32_t nve_secure_store_win_get(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    nve_secure_store_win_bytes_cb on_bytes,
    void* ctx,
    uint32_t* out_win_err);

/* Writes secret bytes for `(service, account)` enforcing `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 B),
 * `CRED_MAX_GENERIC_TARGET_NAME_LENGTH` (32767 UTF-16 units), and `CRED_MAX_USERNAME_LENGTH` (513). */
int32_t nve_secure_store_win_set(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    const uint8_t* secret,
    size_t secret_len,
    uint32_t* out_win_err);

/* Deletes `(service, account)`, setting `*out_deleted` to 1 if removed or 0 if absent. */
int32_t nve_secure_store_win_delete(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    uint8_t* out_deleted,
    uint32_t* out_win_err);

#ifdef __cplusplus
}
#endif

#endif /* NVE_SECURE_STORE_WIN_CORE_H */
