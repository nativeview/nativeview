/* Canonical Apple (macOS NSWorkspace / iOS UIApplication) C-ABI linking core.
 * Compiled identically by SwiftPM (`NveLinkingAppleCore`), CMake (`nve_linking_apple`),
 * `hosts/ios-shell/run-simulator.sh`, `scripts/check-suites.sh`, and Cargo (`nve-linking` `build.rs`). */
#ifndef NVE_LINKING_APPLE_CORE_H
#define NVE_LINKING_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_LINKING_APPLE_OK 0
#define NVE_LINKING_APPLE_OK_NONE 1
#define NVE_LINKING_APPLE_UNSUPPORTED -2
#define NVE_LINKING_APPLE_PERMISSION_DENIED -3
#define NVE_LINKING_APPLE_INVALID_ARG -4
#define NVE_LINKING_APPLE_IO_ERROR -7
#define NVE_LINKING_APPLE_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NVE_LINKING_APPLE_RUST_BUILD
#define nve_linking_apple_validate_url nve_linking_apple_rs_validate_url
#define nve_linking_apple_open_url nve_linking_apple_rs_open_url
#define nve_linking_apple_can_open_url nve_linking_apple_rs_can_open_url
#define nve_linking_apple_queue_create nve_linking_apple_rs_queue_create
#define nve_linking_apple_queue_destroy nve_linking_apple_rs_queue_destroy
#define nve_linking_apple_queue_enqueue nve_linking_apple_rs_queue_enqueue
#define nve_linking_apple_queue_take nve_linking_apple_rs_queue_take
#define nve_linking_apple_queue_discard_surface nve_linking_apple_rs_queue_discard_surface
#define nve_linking_apple_queue_len nve_linking_apple_rs_queue_len
#define nve_linking_apple_queue_clear nve_linking_apple_rs_queue_clear
#define nve_linking_apple_install_get_url_hook nve_linking_apple_rs_install_get_url_hook
#define nve_linking_apple_uninstall_get_url_hook nve_linking_apple_rs_uninstall_get_url_hook
#endif

/* Invoked synchronously while UTF-8 URL bytes remain valid (`ptr` is non-NULL; `len` > 0). */
typedef void (*nve_linking_apple_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Validates a deep-link URL per `nve_linking::contract` (trim SP/HT/LF/FF/CR; 1..=max_url_bytes;
 * no byte <= 0x20 or == 0x7F; valid UTF-8; RFC 3986 scheme; non-empty target after ':').
 * When `max_url_bytes == 0`, defaults to 8192. Returns 1 on valid (writing trimmed range to
 * `*out_start`/`*out_len` when non-NULL) or 0 on invalid. */
uint8_t nve_linking_apple_validate_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    size_t* out_start,
    size_t* out_len);

/* Opens a validated external URL via `NSWorkspace` (macOS) or `UIApplication` (iOS/visionOS). */
int32_t nve_linking_apple_open_url(const uint8_t* url, size_t url_len);

/* Reports whether the OS has a registered handler for a validated URL (`*out_can = 0` or `1`). */
int32_t nve_linking_apple_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can);

/* Thread-safe bounded per-surface FIFO queue implementing `nve_linking::contract`. */
typedef struct NveLinkingAppleQueue NveLinkingAppleQueue;

NveLinkingAppleQueue* nve_linking_apple_queue_create(
    size_t max_pending_urls,
    size_t max_url_bytes);
void nve_linking_apple_queue_destroy(NveLinkingAppleQueue* queue);

/* Validates and appends `url` for `target_surface_id` (`0` = broadcast). When `is_launch != 0`,
 * an identical `(target_surface_id, trimmed_url)` already in the queue is a no-op returning 1.
 * Returns 1 if valid, 0 if rejected. */
uint8_t nve_linking_apple_queue_enqueue(
    NveLinkingAppleQueue* queue,
    uint32_t target_surface_id,
    const uint8_t* url,
    size_t url_len,
    uint8_t is_launch);

/* Pops the oldest entry targeted at `surface_id` or broadcast (`0`), invoking `on_bytes` outside
 * the queue mutex. Returns 1 if an entry was popped, 0 if none matched. */
uint8_t nve_linking_apple_queue_take(
    NveLinkingAppleQueue* queue,
    uint32_t surface_id,
    nve_linking_apple_bytes_cb on_bytes,
    void* ctx);

/* Drops every entry targeted at `surface_id` (broadcast entries stay; `0` is a no-op). */
void nve_linking_apple_queue_discard_surface(
    NveLinkingAppleQueue* queue,
    uint32_t surface_id);

size_t nve_linking_apple_queue_len(const NveLinkingAppleQueue* queue);
void nve_linking_apple_queue_clear(NveLinkingAppleQueue* queue);

/* Explicit opt-in macOS `NSAppleEventManager` (`kInternetEventClass` / `kAEGetURL`) inbound hook.
 * Intended strictly for standalone shells (`skia-shell`) that do not own an `NSApplicationDelegate`
 * `application:openURLs:` path. Never called automatically by `AppleLinkingHost`.
 * Returns NULL on non-macOS or when `on_url` is NULL. */
typedef struct NveLinkingAppleUrlHook NveLinkingAppleUrlHook;

NveLinkingAppleUrlHook* nve_linking_apple_install_get_url_hook(
    nve_linking_apple_bytes_cb on_url,
    void* ctx);

/* Uninstalls the `kAEGetURL` handler and releases the hook. NULL is a no-op. */
void nve_linking_apple_uninstall_get_url_hook(NveLinkingAppleUrlHook* hook);

#ifdef __cplusplus
}
#endif

#endif /* NVE_LINKING_APPLE_CORE_H */
