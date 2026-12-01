/* Canonical Linux linking core (GIO `GAppInfo` under `NVE_LINKING_LINUX_HAS_GIO`, with safe
 * `fork`/`execv` `xdg-open` fallback when GIO is absent; zero GTK3/GTK4/Qt UI dependencies).
 * Shared across `gtk-shell`, `qt-shell`, `libnve_os_modules`, and Rust (`skia-shell`). */
#ifndef NVE_LINKING_LINUX_CORE_H
#define NVE_LINKING_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_LINKING_LINUX_OK 0
#define NVE_LINKING_LINUX_UNSUPPORTED -2
#define NVE_LINKING_LINUX_INVALID_ARG -4
#define NVE_LINKING_LINUX_IO_ERROR -7
#define NVE_LINKING_LINUX_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_LINKING_LINUX_RUST_BUILD
#define nve_linking_linux_open_url nve_linking_linux_rs_open_url
#define nve_linking_linux_can_open_url nve_linking_linux_rs_can_open_url
#endif

/* Validates `url` and launches it in the default Linux desktop handler. */
int32_t nve_linking_linux_open_url(const uint8_t* url, size_t url_len);

/* Validates `url` and reports whether a default handler is available (`*out_can = 0` or `1`). */
int32_t nve_linking_linux_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can);

#ifdef __cplusplus
}
#endif

#endif /* NVE_LINKING_LINUX_CORE_H */
