/* Optional C-ABI factory bundle (`libnv_os_modules.{dylib,so,dll}`) exposing canonical per-OS
 * Direct-FFI host ops tables (`clipboard`, `filesystem`, `haptics`, `secure-store`, `linking`,
 * `system-env`) for dynamic loaders such as Flutter `dart:ffi`. Lives strictly outside
 * `packages/core/` and `hosts/`. */
#ifndef NV_OS_MODULES_C_API_H
#define NV_OS_MODULES_C_API_H

#include <nv/app_scene/AppSceneHybridAbi.generated.h>
#include <nv/clipboard/ClipboardHybridAbi.generated.h>
#include <nv/filesystem/FilesystemHybridAbi.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/haptics/HapticsHybridAbi.generated.h>
#include <nv/linking/LinkingHybridAbi.generated.h>
#include <nv/secure_store/SecureStoreHybridAbi.generated.h>
#include <nv/system_env/SystemEnvHybridAbi.generated.h>

#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32)
#ifdef NV_OS_MODULES_BUILDING_LIBRARY
#define NV_OS_MODULES_API __declspec(dllexport)
#else
#define NV_OS_MODULES_API __declspec(dllimport)
#endif
#else
#define NV_OS_MODULES_API __attribute__((visibility("default")))
#endif

#define NV_OS_MODULES_C_ABI_VERSION 1u

#ifdef __cplusplus
extern "C" {
#endif

/* Returns `NV_OS_MODULES_C_ABI_VERSION` (1). */
NV_OS_MODULES_API uint32_t nv_os_modules_abi_version(void);

/* Creates a canonical OS clipboard host ops table (general pasteboard / system clipboard).
 * Register the returned pointer onto `NvRuntimeApi::register_host_ops`; unregister strictly
 * before calling `nv_os_modules_clipboard_destroy`. */
NV_OS_MODULES_API const NvModClipboardHostOps* nv_os_modules_clipboard_create(void);

/* Creates a canonical OS clipboard host ops table targeting a named pasteboard on Apple
 * (isolated tests); falls back to the general clipboard when `name` is NULL/empty or on non-Apple. */
NV_OS_MODULES_API const NvModClipboardHostOps* nv_os_modules_clipboard_create_named(
    const char* name);

/* Destroys a clipboard ops table created by `nv_os_modules_clipboard_create*`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_clipboard_destroy(const NvModClipboardHostOps* ops);

/* Creates a canonical OS filesystem host ops table (Apple / Win32 / Linux). */
NV_OS_MODULES_API const NvModFilesystemHostOps* nv_os_modules_filesystem_create(void);

/* Destroys a filesystem ops table created by `nv_os_modules_filesystem_create`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_filesystem_destroy(const NvModFilesystemHostOps* ops);

/* Creates a canonical OS haptics host ops table (Apple on macOS/iOS, honest Unsupported elsewhere). */
NV_OS_MODULES_API const NvModHapticsHostOps* nv_os_modules_haptics_create(void);

/* Destroys a haptics ops table created by `nv_os_modules_haptics_create`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_haptics_destroy(const NvModHapticsHostOps* ops);

/* Creates a canonical OS secure-store host ops table (Apple Keychain / Win32 CredMan / Linux GIO). */
NV_OS_MODULES_API const NvModSecureStoreHostOps* nv_os_modules_secure_store_create(void);

/* Destroys a secure-store ops table created by `nv_os_modules_secure_store_create`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_secure_store_destroy(const NvModSecureStoreHostOps* ops);

/* Creates a canonical OS linking host ops table (Apple / Win32 / Linux). */
NV_OS_MODULES_API const NvModLinkingHostOps* nv_os_modules_linking_create(void);

/* Destroys a linking ops table created by `nv_os_modules_linking_create`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_linking_destroy(const NvModLinkingHostOps* ops);

/* Attaches (or detaches, with a NULL `emit_fn`) the runtime `url_received` event sink. */
NV_OS_MODULES_API void nv_os_modules_linking_set_event_sink(
    const NvModLinkingHostOps* ops,
    NvDirectEventSink sink);

/* Enqueues a validated inbound deep link for `target` (`surface_id == 0` = broadcast), then emits
 * the payload-free `url_received` wake-up. Returns `NV_MOD_OK` or `NV_MOD_INVALID_ARG`. */
NV_OS_MODULES_API int32_t nv_os_modules_linking_on_url_opened(
    const NvModLinkingHostOps* ops,
    const uint8_t* url,
    size_t url_len,
    NvSurfaceToken target);

/* Drops queued deep links targeted strictly at `surface_id` (broadcast entries stay). */
NV_OS_MODULES_API void nv_os_modules_linking_discard_surface(
    const NvModLinkingHostOps* ops,
    uint32_t surface_id);

/* Creates a canonical OS system-env host ops table (Apple / Win32 / Linux). */
NV_OS_MODULES_API const NvModSystemEnvHostOps* nv_os_modules_system_env_create(void);

/* Destroys a system-env ops table created by `nv_os_modules_system_env_create`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_system_env_destroy(const NvModSystemEnvHostOps* ops);

/* Installs OS theme/locale watchers and optionally seeds initial retained snapshots. */
NV_OS_MODULES_API int32_t nv_os_modules_system_env_start_watching(
    const NvModSystemEnvHostOps* ops,
    NvDirectEventSink sink,
    uint8_t seed_retained,
    NvSurfaceToken target);

/* Stops OS theme/locale watchers and detaches the event sink. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_system_env_stop_watching(
    const NvModSystemEnvHostOps* ops);

/* Re-samples the OS theme and pushes a retained `theme_changed` event to `target`. */
NV_OS_MODULES_API int32_t nv_os_modules_system_env_notify_theme_changed(
    const NvModSystemEnvHostOps* ops,
    NvSurfaceToken target);

/* Re-samples the OS locale and pushes a retained `locale_changed` event to `target`. */
NV_OS_MODULES_API int32_t nv_os_modules_system_env_notify_locale_changed(
    const NvModSystemEnvHostOps* ops,
    NvSurfaceToken target);

/* Creates a canonical OS app-scene host ops table (Apple on macOS/iOS; NULL until Win32/Linux cores land). */
NV_OS_MODULES_API const NvModAppSceneHostOps* nv_os_modules_app_scene_create(void);

/* Destroys an app-scene ops table created by `nv_os_modules_app_scene_create`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_app_scene_destroy(const NvModAppSceneHostOps* ops);

/* Attaches (or detaches, with a NULL `emit_fn`) the runtime app-scene event sink. */
NV_OS_MODULES_API void nv_os_modules_app_scene_set_event_sink(
    const NvModAppSceneHostOps* ops,
    NvDirectEventSink sink);

/* Wire-bridge registration callback signature exported by `libnv_runtime`
 * (`nv_runtime_register_wire_bridge`). */
typedef int32_t (*NvOsModulesRegisterWireBridgeFn)(
    uint32_t interface_id,
    uint64_t schema_hash,
    const void* bridge_fn);

/* Creates and registers all canonical desktop OS host modules (`clipboard`, `filesystem`,
 * `haptics`, `secure-store`, `linking`, `system-env`, and `app-scene` on Apple) plus their
 * `wire_to_direct_*` bridges onto `libnv_runtime`. Returns an opaque handle to release via
 * `nv_os_modules_runtime_detach` (or NULL on invalid arguments / failure). */
NV_OS_MODULES_API void* nv_os_modules_runtime_attach(
    const NvRuntimeApi* api,
    NvOsModulesRegisterWireBridgeFn register_wire_bridge,
    const char* clipboard_pasteboard_name,
    uint8_t watch_system_env);

/* Unregisters and destroys all OS modules created by `nv_os_modules_runtime_attach`. NULL is a no-op. */
NV_OS_MODULES_API void nv_os_modules_runtime_detach(void* handle);

#ifdef __cplusplus
}
#endif

#endif /* NV_OS_MODULES_C_API_H */
