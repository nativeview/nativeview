// Single-source C ABI (`nv_companion_*`) function declarations for `nativeview-companion`,
// exported alongside `nv_runtime_get_interface` by the unified `libnv_companion_runtime`
// staticlib (`packages/framework/companion/runtime`).
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nv/generated/nv_runtime_abi.generated.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvCompanionHandle NvCompanion;

/* Creates a Companion controller.
 * - `data_root_utf8`: optional UTF-8 path to persistent storage/cache root (empty slice = in-memory).
 * - `allow_local_dev`: non-zero enables loopback `http://` loading for local development.
 * Returns NULL on invalid UTF-8 or panic (reason in `nv_companion_last_error`). */
NV_RUNTIME_API NvCompanion* nv_companion_create(
    NvStrSlice data_root_utf8,
    uint32_t allow_local_dev);

/* Destroys a Companion controller created by `nv_companion_create` (NULL-safe). */
NV_RUNTIME_API void nv_companion_destroy(NvCompanion* companion);

/* Binds the primary host-owned `SurfaceRuntime` handle and mounts `CompanionLauncherApp`.
 * Returns `NV_RUNTIME_OK` (0) on success or a negative `NvRuntimeStatus` code on failure. */
NV_RUNTIME_API int32_t nv_companion_attach_primary(
    NvCompanion* companion,
    NvRuntimeHandle primary_runtime);

/* Binds the secondary host-owned `SurfaceRuntime` handle and mounts `DevSheetApp`.
 * Passing NULL detaches the Dev Sheet surface reference cleanly. */
NV_RUNTIME_API int32_t nv_companion_attach_dev_sheet(
    NvCompanion* companion,
    NvRuntimeHandle dev_sheet_runtime);

/* Routes any canonical Companion URI (`https://...`, `nv://open?url=...`, `nv://pair?...`,
 * `nv://home`) on the primary surface (owner thread). */
NV_RUNTIME_API int32_t nv_companion_open_url(
    NvCompanion* companion,
    NvStrSlice url_utf8);

/* Detaches any active WASM guest or paired session and returns the primary surface to the
 * Companion Launcher (owner thread). */
NV_RUNTIME_API int32_t nv_companion_go_home(NvCompanion* companion);

/* Reloads the active WASM guest or reconnects the active `nv://pair` session (owner thread). */
NV_RUNTIME_API int32_t nv_companion_reload(NvCompanion* companion);

/* Returns 1 when a WASM guest or `nv://pair` session is active (0 when on Launcher / NULL). */
NV_RUNTIME_API uint32_t nv_companion_is_guest_active(const NvCompanion* companion);

/* Drains any UI-initiated navigation commands queued during `dispatch_events` on the owner
 * thread. Returns the number of commands executed (>= 0), or a negative `NvRuntimeStatus`. */
NV_RUNTIME_API int32_t nv_companion_poll(NvCompanion* companion);

/* Registers (or clears when `callback` is NULL) a thread-safe host wake callback invoked
 * immediately when background guest loads finish or UI commands are queued. */
NV_RUNTIME_API int32_t nv_companion_set_wake_callback(
    NvCompanion* companion,
    void (*callback)(void* user_data),
    void* user_data);

/* Copies the calling thread's last Companion error into `out_buf` (NUL-terminated) and returns
 * the full UTF-8 byte length. */
NV_RUNTIME_API size_t nv_companion_last_error(uint8_t* out_buf, size_t cap);

#ifdef __cplusplus
}  // extern "C"
#endif
