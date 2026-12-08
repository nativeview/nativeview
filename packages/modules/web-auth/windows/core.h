/* Canonical Windows web-auth core (RFC 8252 ephemeral Winsock2 loopback listener + ShellExecuteW).
 * Pure C11 Win32 + Winsock2 (`ws2_32`, `shell32`, `kernel32`). */
#ifndef NV_WEB_AUTH_WIN_CORE_H
#define NV_WEB_AUTH_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus`. */
#define NV_WEB_AUTH_WIN_OK 0
#define NV_WEB_AUTH_WIN_UNSUPPORTED -2
#define NV_WEB_AUTH_WIN_PERMISSION_DENIED -3
#define NV_WEB_AUTH_WIN_INVALID_ARG -4
#define NV_WEB_AUTH_WIN_CANCELLED -6
#define NV_WEB_AUTH_WIN_IO_ERROR -7
#define NV_WEB_AUTH_WIN_INTERNAL_ERROR -8

/* Matches `WebAuthOutcome`. */
#define NV_WEB_AUTH_WIN_OUTCOME_COMPLETED 1u
#define NV_WEB_AUTH_WIN_OUTCOME_CANCELLED 2u

#ifdef NV_WEB_AUTH_WIN_RUST_BUILD
#define nv_web_auth_win_create nv_web_auth_win_rs_create
#define nv_web_auth_win_destroy nv_web_auth_win_rs_destroy
#define nv_web_auth_win_can_authenticate nv_web_auth_win_rs_can_authenticate
#define nv_web_auth_win_authenticate nv_web_auth_win_rs_authenticate
#define nv_web_auth_win_cancel nv_web_auth_win_rs_cancel
#define nv_web_auth_win_set_launcher nv_web_auth_win_rs_set_launcher
#define nv_web_auth_win_active_port nv_web_auth_win_rs_active_port
#endif

typedef struct NvWebAuthWinHost NvWebAuthWinHost;

typedef void (*nv_web_auth_win_done_cb)(
    void* ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t* callback_url,
    size_t callback_url_len);

typedef int32_t (*nv_web_auth_win_launcher_cb)(
    void* launcher_ctx,
    const char* launch_url,
    uint16_t loopback_port);

NvWebAuthWinHost* nv_web_auth_win_create(void);
void nv_web_auth_win_destroy(NvWebAuthWinHost* host);

uint8_t nv_web_auth_win_can_authenticate(NvWebAuthWinHost* host);

int32_t nv_web_auth_win_authenticate(
    NvWebAuthWinHost* host,
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len,
    uint8_t ephemeral_session,
    nv_web_auth_win_done_cb on_done,
    void* ctx);

int32_t nv_web_auth_win_cancel(NvWebAuthWinHost* host);

void nv_web_auth_win_set_launcher(
    NvWebAuthWinHost* host,
    nv_web_auth_win_launcher_cb launcher,
    void* launcher_ctx);

uint16_t nv_web_auth_win_active_port(NvWebAuthWinHost* host);

#ifdef __cplusplus
}
#endif

#endif /* NV_WEB_AUTH_WIN_CORE_H */
