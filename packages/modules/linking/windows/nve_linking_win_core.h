/* Canonical Win32 linking core (`ShellExecuteW` + `AssocQueryStringW` + strict scheme policy).
 * Compiled identically by CMake (`nve_linking_win`) and Cargo (`nve-linking` `build.rs`).
 * URL validation and scheme policy run portably on every platform. */
#ifndef NVE_LINKING_WIN_CORE_H
#define NVE_LINKING_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_LINKING_WIN_OK 0
#define NVE_LINKING_WIN_UNSUPPORTED -2
#define NVE_LINKING_WIN_PERMISSION_DENIED -3
#define NVE_LINKING_WIN_INVALID_ARG -4
#define NVE_LINKING_WIN_IO_ERROR -7
#define NVE_LINKING_WIN_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_LINKING_WIN_RUST_BUILD
#define nve_linking_win_is_safe_open_url nve_linking_win_rs_is_safe_open_url
#define nve_linking_win_open_url nve_linking_win_rs_open_url
#define nve_linking_win_can_open_url nve_linking_win_rs_can_open_url
#endif

/* Strict scheme allow/deny gate for Win32 `ShellExecuteW` and `AssocQueryStringW` (portable).
 * Rejects single-letter drive prefixes (`C:\...`), `file:`, script/shell schemes, quotes/spaces,
 * UNC/backslash injection, and malformed `http(s)` authorities. Returns 1 if allowed, 0 if blocked. */
uint8_t nve_linking_win_is_safe_open_url(const uint8_t* trimmed_url, size_t len);

/* Validates `url`, enforces `nve_linking_win_is_safe_open_url` (`PERMISSION_DENIED`), initializes
 * COM STA if needed, and invokes `ShellExecuteW(owner_hwnd, L"open", ...)`.
 * On Win32 failure (`rc <= 32`), writes `rc` to `*out_shell_rc` when non-NULL and returns `IO_ERROR`. */
int32_t nve_linking_win_open_url(
    void* owner_hwnd,
    const uint8_t* url,
    size_t url_len,
    intptr_t* out_shell_rc);

/* Validates `url`, enforces the Win32 scheme gate (blocked schemes return `OK` with `*out_can = 0`),
 * and probes `AssocQueryStringW` with `ASSOCF_IS_PROTOCOL` on Windows. */
int32_t nve_linking_win_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can);

#ifdef __cplusplus
}
#endif

#endif /* NVE_LINKING_WIN_CORE_H */
