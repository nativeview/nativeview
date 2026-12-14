/* Canonical Apple (macOS NSWorkspace / iOS UIApplication) C-ABI linking core.
 * Compiled identically by SwiftPM (`NativeViewLinkingAppleCore`), CMake (`nv_linking_apple`),
 * `hosts/ios-shell/CMakeLists.txt`, `scripts/check-suites.sh`, and Cargo (`nativeview-linking` `build.rs`). */
#ifndef NV_LINKING_APPLE_CORE_H
#define NV_LINKING_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_LINKING_APPLE_OK 0
#define NV_LINKING_APPLE_OK_NONE 1
#define NV_LINKING_APPLE_UNSUPPORTED -2
#define NV_LINKING_APPLE_PERMISSION_DENIED -3
#define NV_LINKING_APPLE_INVALID_ARG -4
#define NV_LINKING_APPLE_IO_ERROR -7
#define NV_LINKING_APPLE_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_LINKING_APPLE_RUST_BUILD
#define nv_linking_apple_validate_url nv_linking_apple_rs_validate_url
#define nv_linking_apple_validate_outgoing_url nv_linking_apple_rs_validate_outgoing_url
#define nv_linking_apple_open_url nv_linking_apple_rs_open_url
#define nv_linking_apple_can_open_url nv_linking_apple_rs_can_open_url
#define nv_linking_apple_queue_create nv_linking_apple_rs_queue_create
#define nv_linking_apple_queue_destroy nv_linking_apple_rs_queue_destroy
#define nv_linking_apple_queue_enqueue nv_linking_apple_rs_queue_enqueue
#define nv_linking_apple_queue_take nv_linking_apple_rs_queue_take
#define nv_linking_apple_queue_discard_surface nv_linking_apple_rs_queue_discard_surface
#define nv_linking_apple_queue_len nv_linking_apple_rs_queue_len
#define nv_linking_apple_queue_clear nv_linking_apple_rs_queue_clear
#define nv_linking_apple_bind_runtime_handle nv_linking_apple_rs_bind_runtime_handle
#define nv_linking_apple_bind_runtime_symbol nv_linking_apple_rs_bind_runtime_symbol
#define nv_linking_apple_bind_runtime_fns nv_linking_apple_rs_bind_runtime_fns
#define nv_linking_apple_has_runtime nv_linking_apple_rs_has_runtime
#define nv_linking_apple_install_get_url_hook nv_linking_apple_rs_install_get_url_hook
#define nv_linking_apple_uninstall_get_url_hook nv_linking_apple_rs_uninstall_get_url_hook
#define nv_linking_apple_is_app_clip nv_linking_apple_rs_is_app_clip
#define nv_linking_apple_present_app_clip_overlay nv_linking_apple_rs_present_app_clip_overlay
#define nv_linking_apple_dismiss_app_clip_overlay nv_linking_apple_rs_dismiss_app_clip_overlay
#endif

/* Invoked synchronously while UTF-8 URL bytes remain valid (`ptr` is non-NULL; `len` > 0). */
typedef void (*nv_linking_apple_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Validates a deep-link URL per `nativeview_linking::contract` (trim SP/HT/LF/FF/CR; 1..=max_url_bytes;
 * no byte <= 0x20 or == 0x7F; valid UTF-8; RFC 3986 scheme; non-empty target after ':').
 * When `max_url_bytes == 0`, defaults to 8192. Returns 1 on valid (writing trimmed range to
 * `*out_start`/`*out_len` when non-NULL) or 0 on invalid. */
uint8_t nv_linking_apple_validate_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    size_t* out_start,
    size_t* out_len);

/* Outgoing URL validation status codes (matching `url_validate_c.h`). */
#define NV_LINKING_APPLE_URL_OK 0u
#define NV_LINKING_APPLE_URL_ERR_EMPTY 1u
#define NV_LINKING_APPLE_URL_ERR_TOO_LONG 2u
#define NV_LINKING_APPLE_URL_ERR_CONTROL_OR_WHITESPACE 3u
#define NV_LINKING_APPLE_URL_ERR_MISSING_SCHEME 4u
#define NV_LINKING_APPLE_URL_ERR_INVALID_SCHEME 5u
#define NV_LINKING_APPLE_URL_ERR_MISSING_TARGET 6u
#define NV_LINKING_APPLE_URL_ERR_MISSING_AUTHORITY 7u
#define NV_LINKING_APPLE_URL_ERR_BLOCKED_SCHEME 8u
#define NV_LINKING_APPLE_URL_ERR_BACKSLASH_BEFORE_QUERY 9u

/* Validates an outgoing URL via single-source `url_validate_c.h` (`nv_linking_c_validate_outgoing_url`),
 * returning `NV_LINKING_APPLE_URL_OK` or an `NV_LINKING_APPLE_URL_ERR_*` code. */
uint8_t nv_linking_apple_validate_outgoing_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    uint8_t deny_blocked_schemes,
    size_t* out_start,
    size_t* out_len,
    size_t* out_colon);

/* Opens a validated external URL via `NSWorkspace` (macOS) or `UIApplication` (iOS/visionOS).
 * Rejects malformed URLs and blocked schemes (`javascript:`, `file:`, etc.) with
 * `NV_LINKING_APPLE_INVALID_ARG`. */
int32_t nv_linking_apple_open_url(const uint8_t* url, size_t url_len);

/* Reports whether the OS has a registered handler for a validated URL (`*out_can = 0` or `1`).
 * Rejects malformed URLs with `NV_LINKING_APPLE_INVALID_ARG`; blocked schemes return
 * `NV_LINKING_APPLE_OK` with `*out_can = 0`. */
int32_t nv_linking_apple_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can);

/* `SKOverlay` vertical anchor positions matching `AppClipOverlayPosition`. */
#define NV_LINKING_APPLE_OVERLAY_POSITION_BOTTOM 0u
#define NV_LINKING_APPLE_OVERLAY_POSITION_BOTTOM_RAISED 1u

/* Returns 1 when running inside an iOS App Clip (`NSAppClip` present in `Info.plist`), 0 otherwise. */
uint8_t nv_linking_apple_is_app_clip(void);

/* Presents the iOS StoreKit App Clip overlay (`SKOverlay`) at `position`
 * (`NV_LINKING_APPLE_OVERLAY_POSITION_BOTTOM` or `_BOTTOM_RAISED`).
 * Returns `NV_LINKING_APPLE_OK` on success, `NV_LINKING_APPLE_INVALID_ARG` for an unknown position,
 * or `NV_LINKING_APPLE_UNSUPPORTED` on non-iOS / outside an App Clip / when no `UIWindowScene` exists. */
int32_t nv_linking_apple_present_app_clip_overlay(uint8_t position);

/* Dismisses any presented iOS StoreKit App Clip overlay (`SKOverlay`).
 * Returns `NV_LINKING_APPLE_OK` on success or `NV_LINKING_APPLE_UNSUPPORTED` on non-iOS /
 * outside an App Clip / when no `UIWindowScene` exists. */
int32_t nv_linking_apple_dismiss_app_clip_overlay(void);

/* Single-source Rust `libnv_runtime` linking C-ABI function table (`nv_linking_queue_*` and
 * `nv_linking_validate_url`). Bound automatically from `RTLD_DEFAULT` / `NV_RUNTIME_LIB`, or
 * explicitly via `nv_linking_apple_bind_runtime_{handle,symbol,fns}` (supporting `RTLD_LOCAL`). */
typedef struct NvLinkingAppleRuntimeFns {
  void* (*create)(void);
  void (*destroy)(void*);
  uint8_t (*enqueue)(void*, uint32_t, const uint8_t*, size_t, uint8_t);
  uint8_t (*take)(void*, uint32_t, uint8_t*, size_t, size_t*);
  void (*discard_surface)(void*, uint32_t);
  size_t (*len)(const void*);
  void (*clear)(void*);
  uint8_t (*validate_url)(const uint8_t*, size_t, size_t*, size_t*);
} NvLinkingAppleRuntimeFns;

/* Binds `libnv_runtime`'s linking symbols from an open `dlopen` handle (`RTLD_LOCAL` supported),
 * or from `RTLD_DEFAULT` / `NV_RUNTIME_LIB` when `dl_handle == NULL`. Returns 1 on success, 0 if
 * unavailable (never latches failure). */
uint8_t nv_linking_apple_bind_runtime_handle(void* dl_handle);

/* Binds `libnv_runtime`'s linking symbols from any symbol address inside a loaded `libnv_runtime`
 * image (via `dladdr` + `RTLD_NOLOAD`, supporting `RTLD_LOCAL` loads). Returns 1 on success. */
uint8_t nv_linking_apple_bind_runtime_symbol(const void* addr_in_runtime);

/* Directly installs (or with `NULL`, clears) the runtime linking function table. */
void nv_linking_apple_bind_runtime_fns(const NvLinkingAppleRuntimeFns* fns);

/* Returns 1 when `libnv_runtime`'s linking symbols are bound or discoverable without latching
 * failure, 0 otherwise. */
uint8_t nv_linking_apple_has_runtime(void);

/* Opaque handle to `libnv_runtime`'s thread-safe bounded per-surface deep-link FIFO queue. */
typedef struct NvLinkingAppleQueue NvLinkingAppleQueue;

/* Creates a queue backed by `libnv_runtime`'s `nv_linking_queue_create`. Returns NULL if
 * `libnv_runtime` is not yet bound/loaded. */
NvLinkingAppleQueue* nv_linking_apple_queue_create(void);
void nv_linking_apple_queue_destroy(NvLinkingAppleQueue* queue);

/* Validates and appends `url` for `target_surface_id` (`0` = broadcast). When `is_launch != 0`,
 * an identical `(target_surface_id, trimmed_url)` already in the queue is a no-op returning 1.
 * Returns 1 if valid, 0 if rejected. */
uint8_t nv_linking_apple_queue_enqueue(
    NvLinkingAppleQueue* queue,
    uint32_t target_surface_id,
    const uint8_t* url,
    size_t url_len,
    uint8_t is_launch);

/* Pops the oldest entry targeted at `surface_id` or broadcast (`0`), invoking `on_bytes` outside
 * the queue mutex. Returns 1 if an entry was popped, 0 if none matched. */
uint8_t nv_linking_apple_queue_take(
    NvLinkingAppleQueue* queue,
    uint32_t surface_id,
    nv_linking_apple_bytes_cb on_bytes,
    void* ctx);

/* Drops every entry targeted at `surface_id` (broadcast entries stay; `0` is a no-op). */
void nv_linking_apple_queue_discard_surface(
    NvLinkingAppleQueue* queue,
    uint32_t surface_id);

size_t nv_linking_apple_queue_len(const NvLinkingAppleQueue* queue);
void nv_linking_apple_queue_clear(NvLinkingAppleQueue* queue);

/* Explicit opt-in macOS `NSAppleEventManager` (`kInternetEventClass` / `kAEGetURL`) inbound hook.
 * Intended strictly for standalone shells (`skia-shell`) that do not own an `NSApplicationDelegate`
 * `application:openURLs:` path. Never called automatically by `AppleLinkingHost`.
 * Returns NULL on non-macOS or when `on_url` is NULL. */
typedef struct NvLinkingAppleUrlHook NvLinkingAppleUrlHook;

NvLinkingAppleUrlHook* nv_linking_apple_install_get_url_hook(
    nv_linking_apple_bytes_cb on_url,
    void* ctx);

/* Uninstalls the `kAEGetURL` handler and releases the hook. NULL is a no-op. */
void nv_linking_apple_uninstall_get_url_hook(NvLinkingAppleUrlHook* hook);

#ifdef __cplusplus
}
#endif

#endif /* NV_LINKING_APPLE_CORE_H */
