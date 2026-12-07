/* Canonical Win32 linking core (`ShellExecuteW` + `AssocQueryStringW` + strict scheme policy).
 * Compiled identically by CMake (`nv_linking_win`) and Cargo (`nativeview-linking` `build.rs`).
 * URL validation and scheme policy run portably on every platform. */
#ifndef NV_LINKING_WIN_CORE_H
#define NV_LINKING_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_LINKING_WIN_OK 0
#define NV_LINKING_WIN_UNSUPPORTED -2
#define NV_LINKING_WIN_PERMISSION_DENIED -3
#define NV_LINKING_WIN_INVALID_ARG -4
#define NV_LINKING_WIN_NOT_FOUND -5
#define NV_LINKING_WIN_IO_ERROR -7
#define NV_LINKING_WIN_INTERNAL_ERROR -8

/* `COPYDATASTRUCT.dwData` tag (`'NVLK'`) identifying NV deep-link IPC messages. */
#define NV_LINKING_WIN_COPYDATA_MAGIC ((uintptr_t)0x4E564C4Bu)

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_LINKING_WIN_RUST_BUILD
#define nv_linking_win_is_safe_open_url nv_linking_win_rs_is_safe_open_url
#define nv_linking_win_open_url nv_linking_win_rs_open_url
#define nv_linking_win_can_open_url nv_linking_win_rs_can_open_url
#define nv_linking_win_validate_copydata_payload nv_linking_win_rs_validate_copydata_payload
#define nv_linking_win_install_inbound_hook nv_linking_win_rs_install_inbound_hook
#define nv_linking_win_uninstall_inbound_hook nv_linking_win_rs_uninstall_inbound_hook
#define nv_linking_win_forward_url nv_linking_win_rs_forward_url
#endif

typedef void (*nv_linking_win_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);
typedef struct NvLinkingWinUrlHook NvLinkingWinUrlHook;

/* Strict scheme allow/deny gate for Win32 `ShellExecuteW` and `AssocQueryStringW` (portable).
 * Rejects single-letter drive prefixes (`C:\...`), `file:`, script/shell schemes, quotes/spaces,
 * UNC/backslash injection, and malformed `http(s)` authorities. Returns 1 if allowed, 0 if blocked. */
uint8_t nv_linking_win_is_safe_open_url(const uint8_t* trimmed_url, size_t len);

/* Validates an inbound `WM_COPYDATA` payload (`dw_data` magic + UTF-8 URL contract; portable).
 * Strips an optional trailing NUL byte and writes trimmed `[out_start, out_len]` on success. */
uint8_t nv_linking_win_validate_copydata_payload(
    uintptr_t dw_data,
    const uint8_t* data,
    size_t len,
    size_t* out_start,
    size_t* out_len);

/* Validates `url`, enforces `nv_linking_win_is_safe_open_url` (`PERMISSION_DENIED`), initializes
 * COM STA if needed, and invokes `ShellExecuteW(owner_hwnd, L"open", ...)`.
 * On Win32 failure (`rc <= 32`), writes `rc` to `*out_shell_rc` when non-NULL and returns `IO_ERROR`. */
int32_t nv_linking_win_open_url(
    void* owner_hwnd,
    const uint8_t* url,
    size_t url_len,
    intptr_t* out_shell_rc);

/* Validates `url`, enforces the Win32 scheme gate (blocked schemes return `OK` with `*out_can = 0`),
 * and probes `AssocQueryStringW` with `ASSOCF_IS_PROTOCOL` on Windows. */
int32_t nv_linking_win_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can);

/* Installs an opt-in Win32 `HWND_MESSAGE` `WM_COPYDATA` inbound deep-link listener on a dedicated
 * message thread. When `channel_name` is NULL/empty, uses `%NV_LINKING_WIN_CHANNEL%` or
 * `"NativeView.Linking.Ipc"`. Returns NULL if another instance owns the channel or on error. */
NvLinkingWinUrlHook* nv_linking_win_install_inbound_hook(
    const char* channel_name,
    nv_linking_win_bytes_cb on_url,
    void* ctx);

/* Posts `WM_CLOSE`, joins the message thread, and frees `hook`. Zero callbacks fire after return. */
void nv_linking_win_uninstall_inbound_hook(NvLinkingWinUrlHook* hook);

/* Validates `url` and delivers it via `WM_COPYDATA` (`SendMessageTimeoutW`) to a running instance
 * listening on `channel_name` (or default). Returns `NV_LINKING_WIN_NOT_FOUND` if none exists. */
int32_t nv_linking_win_forward_url(
    const char* channel_name,
    const uint8_t* url,
    size_t url_len);

#ifdef __cplusplus
}
#endif

#endif /* NV_LINKING_WIN_CORE_H */
