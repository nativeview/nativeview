/* Canonical Linux web-auth core (RFC 8252 ephemeral TCP loopback listener + GIO / xdg-open).
 * Pure C11 POSIX sockets + pthreads; compiles with or without GIO (`NV_WEB_AUTH_LINUX_HAS_GIO`). */
#ifndef NV_WEB_AUTH_LINUX_CORE_H
#define NV_WEB_AUTH_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus`. */
#define NV_WEB_AUTH_LINUX_OK 0
#define NV_WEB_AUTH_LINUX_UNSUPPORTED -2
#define NV_WEB_AUTH_LINUX_PERMISSION_DENIED -3
#define NV_WEB_AUTH_LINUX_INVALID_ARG -4
#define NV_WEB_AUTH_LINUX_CANCELLED -6
#define NV_WEB_AUTH_LINUX_IO_ERROR -7
#define NV_WEB_AUTH_LINUX_INTERNAL_ERROR -8

/* Matches `WebAuthOutcome`. */
#define NV_WEB_AUTH_LINUX_OUTCOME_COMPLETED 1u
#define NV_WEB_AUTH_LINUX_OUTCOME_CANCELLED 2u

#ifdef NV_WEB_AUTH_LINUX_RUST_BUILD
#define nv_web_auth_linux_create nv_web_auth_linux_rs_create
#define nv_web_auth_linux_destroy nv_web_auth_linux_rs_destroy
#define nv_web_auth_linux_can_authenticate nv_web_auth_linux_rs_can_authenticate
#define nv_web_auth_linux_authenticate nv_web_auth_linux_rs_authenticate
#define nv_web_auth_linux_cancel nv_web_auth_linux_rs_cancel
#define nv_web_auth_linux_set_launcher nv_web_auth_linux_rs_set_launcher
#define nv_web_auth_linux_active_port nv_web_auth_linux_rs_active_port
#endif

typedef struct NvWebAuthLinuxHost NvWebAuthLinuxHost;

typedef void (*nv_web_auth_linux_done_cb)(
    void* ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t* callback_url,
    size_t callback_url_len);

/* Injectable launcher callback for deterministic automated testing (returns 0 on launch success,
 * negative NV_WEB_AUTH_LINUX_* status on failure). */
typedef int32_t (*nv_web_auth_linux_launcher_cb)(
    void* launcher_ctx,
    const char* launch_url,
    uint16_t loopback_port);

NvWebAuthLinuxHost* nv_web_auth_linux_create(void);
void nv_web_auth_linux_destroy(NvWebAuthLinuxHost* host);

uint8_t nv_web_auth_linux_can_authenticate(NvWebAuthLinuxHost* host);

int32_t nv_web_auth_linux_authenticate(
    NvWebAuthLinuxHost* host,
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len,
    uint8_t ephemeral_session,
    nv_web_auth_linux_done_cb on_done,
    void* ctx);

int32_t nv_web_auth_linux_cancel(NvWebAuthLinuxHost* host);

/* Sets or clears a custom browser launcher (NULL restores GIO / xdg-open default). */
void nv_web_auth_linux_set_launcher(
    NvWebAuthLinuxHost* host,
    nv_web_auth_linux_launcher_cb launcher,
    void* launcher_ctx);

/* Returns the currently bound ephemeral loopback TCP port, or 0 if no session is active. */
uint16_t nv_web_auth_linux_active_port(NvWebAuthLinuxHost* host);

#ifdef __cplusplus
}
#endif

#endif /* NV_WEB_AUTH_LINUX_CORE_H */
