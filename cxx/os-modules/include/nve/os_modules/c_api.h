/* Optional C-ABI factory bundle (`libnve_os_modules.{dylib,so,dll}`) exposing canonical per-OS
 * Direct-FFI host ops tables (`clipboard`, `haptics`, `secure-store`) for dynamic loaders such as
 * Flutter `dart:ffi`. Lives strictly outside `packages/core/` and `hosts/`. */
#ifndef NVE_OS_MODULES_C_API_H
#define NVE_OS_MODULES_C_API_H

#include <nve/clipboard/ClipboardHybridAbi.generated.h>
#include <nve/haptics/HapticsHybridAbi.generated.h>
#include <nve/secure_store/SecureStoreHybridAbi.generated.h>

#include <stdint.h>

#if defined(_WIN32)
#ifdef NVE_OS_MODULES_BUILDING_LIBRARY
#define NVE_OS_MODULES_API __declspec(dllexport)
#else
#define NVE_OS_MODULES_API __declspec(dllimport)
#endif
#else
#define NVE_OS_MODULES_API __attribute__((visibility("default")))
#endif

#define NVE_OS_MODULES_C_ABI_VERSION 1u

#ifdef __cplusplus
extern "C" {
#endif

/* Returns `NVE_OS_MODULES_C_ABI_VERSION` (1). */
NVE_OS_MODULES_API uint32_t nve_os_modules_abi_version(void);

/* Creates a canonical OS clipboard host ops table (general pasteboard / system clipboard).
 * Register the returned pointer onto `NveRuntimeApi::register_host_ops`; unregister strictly
 * before calling `nve_os_modules_clipboard_destroy`. */
NVE_OS_MODULES_API const NveModClipboardHostOps* nve_os_modules_clipboard_create(void);

/* Creates a canonical OS clipboard host ops table targeting a named pasteboard on Apple
 * (isolated tests); falls back to the general clipboard when `name` is NULL/empty or on non-Apple. */
NVE_OS_MODULES_API const NveModClipboardHostOps* nve_os_modules_clipboard_create_named(
    const char* name);

/* Destroys a clipboard ops table created by `nve_os_modules_clipboard_create*`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_clipboard_destroy(const NveModClipboardHostOps* ops);

/* Creates a canonical OS haptics host ops table (Apple on macOS/iOS, honest Unsupported elsewhere). */
NVE_OS_MODULES_API const NveModHapticsHostOps* nve_os_modules_haptics_create(void);

/* Destroys a haptics ops table created by `nve_os_modules_haptics_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_haptics_destroy(const NveModHapticsHostOps* ops);

/* Creates a canonical OS secure-store host ops table (Apple Keychain / Win32 CredMan / Linux GIO). */
NVE_OS_MODULES_API const NveModSecureStoreHostOps* nve_os_modules_secure_store_create(void);

/* Destroys a secure-store ops table created by `nve_os_modules_secure_store_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_secure_store_destroy(const NveModSecureStoreHostOps* ops);

#ifdef __cplusplus
}
#endif

#endif /* NVE_OS_MODULES_C_API_H */
