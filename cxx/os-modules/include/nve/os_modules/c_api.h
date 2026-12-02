/* Optional C-ABI factory bundle (`libnve_os_modules.{dylib,so,dll}`) exposing canonical per-OS
 * Direct-FFI host ops tables (`clipboard`, `filesystem`, `haptics`, `secure-store`, `linking`,
 * `system-env`) for dynamic loaders such as Flutter `dart:ffi`. Lives strictly outside
 * `packages/core/` and `hosts/`. */
#ifndef NVE_OS_MODULES_C_API_H
#define NVE_OS_MODULES_C_API_H

#include <nve/app_scene/AppSceneHybridAbi.generated.h>
#include <nve/clipboard/ClipboardHybridAbi.generated.h>
#include <nve/filesystem/FilesystemHybridAbi.generated.h>
#include <nve/haptics/HapticsHybridAbi.generated.h>
#include <nve/linking/LinkingHybridAbi.generated.h>
#include <nve/secure_store/SecureStoreHybridAbi.generated.h>
#include <nve/system_env/SystemEnvHybridAbi.generated.h>

#include <stddef.h>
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

/* Creates a canonical OS filesystem host ops table (Apple / Win32 / Linux). */
NVE_OS_MODULES_API const NveModFilesystemHostOps* nve_os_modules_filesystem_create(void);

/* Destroys a filesystem ops table created by `nve_os_modules_filesystem_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_filesystem_destroy(const NveModFilesystemHostOps* ops);

/* Creates a canonical OS haptics host ops table (Apple on macOS/iOS, honest Unsupported elsewhere). */
NVE_OS_MODULES_API const NveModHapticsHostOps* nve_os_modules_haptics_create(void);

/* Destroys a haptics ops table created by `nve_os_modules_haptics_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_haptics_destroy(const NveModHapticsHostOps* ops);

/* Creates a canonical OS secure-store host ops table (Apple Keychain / Win32 CredMan / Linux GIO). */
NVE_OS_MODULES_API const NveModSecureStoreHostOps* nve_os_modules_secure_store_create(void);

/* Destroys a secure-store ops table created by `nve_os_modules_secure_store_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_secure_store_destroy(const NveModSecureStoreHostOps* ops);

/* Creates a canonical OS linking host ops table (Apple / Win32 / Linux). */
NVE_OS_MODULES_API const NveModLinkingHostOps* nve_os_modules_linking_create(void);

/* Destroys a linking ops table created by `nve_os_modules_linking_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_linking_destroy(const NveModLinkingHostOps* ops);

/* Attaches (or detaches, with a NULL `emit_fn`) the runtime `url_received` event sink. */
NVE_OS_MODULES_API void nve_os_modules_linking_set_event_sink(
    const NveModLinkingHostOps* ops,
    NveDirectEventSink sink);

/* Enqueues a validated inbound deep link for `target` (`surface_id == 0` = broadcast), then emits
 * the payload-free `url_received` wake-up. Returns `NVE_MOD_OK` or `NVE_MOD_INVALID_ARG`. */
NVE_OS_MODULES_API int32_t nve_os_modules_linking_on_url_opened(
    const NveModLinkingHostOps* ops,
    const uint8_t* url,
    size_t url_len,
    NveSurfaceToken target);

/* Drops queued deep links targeted strictly at `surface_id` (broadcast entries stay). */
NVE_OS_MODULES_API void nve_os_modules_linking_discard_surface(
    const NveModLinkingHostOps* ops,
    uint32_t surface_id);

/* Creates a canonical OS system-env host ops table (Apple / Win32 / Linux). */
NVE_OS_MODULES_API const NveModSystemEnvHostOps* nve_os_modules_system_env_create(void);

/* Destroys a system-env ops table created by `nve_os_modules_system_env_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_system_env_destroy(const NveModSystemEnvHostOps* ops);

/* Installs OS theme/locale watchers and optionally seeds initial retained snapshots. */
NVE_OS_MODULES_API int32_t nve_os_modules_system_env_start_watching(
    const NveModSystemEnvHostOps* ops,
    NveDirectEventSink sink,
    uint8_t seed_retained,
    NveSurfaceToken target);

/* Stops OS theme/locale watchers and detaches the event sink. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_system_env_stop_watching(
    const NveModSystemEnvHostOps* ops);

/* Re-samples the OS theme and pushes a retained `theme_changed` event to `target`. */
NVE_OS_MODULES_API int32_t nve_os_modules_system_env_notify_theme_changed(
    const NveModSystemEnvHostOps* ops,
    NveSurfaceToken target);

/* Re-samples the OS locale and pushes a retained `locale_changed` event to `target`. */
NVE_OS_MODULES_API int32_t nve_os_modules_system_env_notify_locale_changed(
    const NveModSystemEnvHostOps* ops,
    NveSurfaceToken target);

/* Creates a canonical OS app-scene host ops table (Apple on macOS/iOS; NULL until Win32/Linux cores land). */
NVE_OS_MODULES_API const NveModAppSceneHostOps* nve_os_modules_app_scene_create(void);

/* Destroys an app-scene ops table created by `nve_os_modules_app_scene_create`. NULL is a no-op. */
NVE_OS_MODULES_API void nve_os_modules_app_scene_destroy(const NveModAppSceneHostOps* ops);

/* Attaches (or detaches, with a NULL `emit_fn`) the runtime app-scene event sink. */
NVE_OS_MODULES_API void nve_os_modules_app_scene_set_event_sink(
    const NveModAppSceneHostOps* ops,
    NveDirectEventSink sink);

#ifdef __cplusplus
}
#endif

#endif /* NVE_OS_MODULES_C_API_H */
