/* Canonical Linux linking core (GIO `GAppInfo` under `NV_LINKING_LINUX_HAS_GIO`, with safe
 * `fork`/`execv` `xdg-open` fallback when GIO is absent; zero GTK3/GTK4/Qt UI dependencies).
 * Shared across `gtk-shell`, `qt-shell`, `libnv_os_modules`, and Rust (`skia-shell`). */
#ifndef NV_LINKING_LINUX_CORE_H
#define NV_LINKING_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_LINKING_LINUX_OK 0
#define NV_LINKING_LINUX_UNSUPPORTED -2
#define NV_LINKING_LINUX_INVALID_ARG -4
#define NV_LINKING_LINUX_NOT_FOUND -5
#define NV_LINKING_LINUX_IO_ERROR -7
#define NV_LINKING_LINUX_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_LINKING_LINUX_RUST_BUILD
#define nv_linking_linux_open_url nv_linking_linux_rs_open_url
#define nv_linking_linux_can_open_url nv_linking_linux_rs_can_open_url
#define nv_linking_linux_install_inbound_hook nv_linking_linux_rs_install_inbound_hook
#define nv_linking_linux_uninstall_inbound_hook nv_linking_linux_rs_uninstall_inbound_hook
#define nv_linking_linux_forward_url nv_linking_linux_rs_forward_url
#endif

typedef void (*nv_linking_linux_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);
typedef struct NvLinkingLinuxUrlHook NvLinkingLinuxUrlHook;

/* Validates `url` and launches it in the default Linux desktop handler. */
int32_t nv_linking_linux_open_url(const uint8_t* url, size_t url_len);

/* Validates `url` and reports whether a default handler is available (`*out_can = 0` or `1`). */
int32_t nv_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can);

/* Installs an opt-in POSIX `AF_UNIX` single-instance inbound deep-link listener (same-UID peers
 * only, serialized via adjacent `flock` lockfile). `channel_or_path` may be an explicit socket
 * path (contains `/`), an app/bundle channel identifier (placed inside a verified `0700`
 * owner-matched runtime dir under `$XDG_RUNTIME_DIR/nv-linking` or `/tmp/nv-linking-<uid>`), or
 * NULL/empty (`$NV_LINKING_SOCKET_PATH` or default channel). Returns NULL if another active
 * instance owns the channel or on error. */
NvLinkingLinuxUrlHook* nv_linking_linux_install_inbound_hook(
    const char* channel_or_path,
    nv_linking_linux_bytes_cb on_url,
    void* ctx);

/* Stops the listener thread, unlinks the socket only if still owned (`st_dev`/`st_ino`), releases
 * the `flock`, and frees `hook`. Zero callbacks fire after return. */
void nv_linking_linux_uninstall_inbound_hook(NvLinkingLinuxUrlHook* hook);

/* Validates `url`, verifies same-UID peer credentials, and forwards it to a running instance on
 * `channel_or_path` (or default). Returns `NV_LINKING_LINUX_OK` if delivered,
 * `NV_LINKING_LINUX_NOT_FOUND` if no listener exists. */
int32_t nv_linking_linux_forward_url(
    const char* channel_or_path,
    const uint8_t* url,
    size_t url_len);

#ifdef __cplusplus
}
#endif

#endif /* NV_LINKING_LINUX_CORE_H */
