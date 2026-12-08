/* Canonical Apple web-auth core (`AuthenticationServices.framework` / `ASWebAuthenticationSession`).
 * Compiled identically by Cargo (`nativeview-web-auth` `build.rs`), SwiftPM, CMake, and Flutter. */
#ifndef NV_WEB_AUTH_APPLE_CORE_H
#define NV_WEB_AUTH_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus`. */
#define NV_WEB_AUTH_APPLE_OK 0
#define NV_WEB_AUTH_APPLE_UNSUPPORTED -2
#define NV_WEB_AUTH_APPLE_PERMISSION_DENIED -3
#define NV_WEB_AUTH_APPLE_INVALID_ARG -4
#define NV_WEB_AUTH_APPLE_CANCELLED -6
#define NV_WEB_AUTH_APPLE_IO_ERROR -7
#define NV_WEB_AUTH_APPLE_INTERNAL_ERROR -8

/* Matches `WebAuthOutcome`. */
#define NV_WEB_AUTH_OUTCOME_COMPLETED 1u
#define NV_WEB_AUTH_OUTCOME_CANCELLED 2u

#ifdef NV_WEB_AUTH_APPLE_RUST_BUILD
#define nv_web_auth_apple_create nv_web_auth_apple_rs_create
#define nv_web_auth_apple_destroy nv_web_auth_apple_rs_destroy
#define nv_web_auth_apple_can_authenticate nv_web_auth_apple_rs_can_authenticate
#define nv_web_auth_apple_authenticate nv_web_auth_apple_rs_authenticate
#define nv_web_auth_apple_cancel nv_web_auth_apple_rs_cancel
#endif

typedef struct NvWebAuthAppleHost NvWebAuthAppleHost;

typedef void (*nv_web_auth_apple_done_cb)(
    void* ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t* callback_url,
    size_t callback_url_len);

/* Creates an Apple web-auth host handle. */
NvWebAuthAppleHost* nv_web_auth_apple_create(void);

/* Cancels any active session, drains in-flight callbacks, and frees `host`. */
void nv_web_auth_apple_destroy(NvWebAuthAppleHost* host);

/* Returns 1 when `ASWebAuthenticationSession` is available on this runtime, 0 otherwise. */
uint8_t nv_web_auth_apple_can_authenticate(NvWebAuthAppleHost* host);

/* Starts an `ASWebAuthenticationSession`.
 * Returns `NV_WEB_AUTH_APPLE_OK` when accepted (in which case `on_done` is invoked exactly once
 * unless `host` is destroyed first), or a negative `NV_WEB_AUTH_APPLE_*` status on synchronous
 * rejection (in which case `on_done` is NOT invoked). Enforces single active session (`INVALID_ARG`). */
int32_t nv_web_auth_apple_authenticate(
    NvWebAuthAppleHost* host,
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len,
    uint8_t ephemeral_session,
    nv_web_auth_apple_done_cb on_done,
    void* ctx);

/* Cancels the currently active `ASWebAuthenticationSession` (no-op if none active). */
int32_t nv_web_auth_apple_cancel(NvWebAuthAppleHost* host);

#ifdef __cplusplus
}
#endif

#endif /* NV_WEB_AUTH_APPLE_CORE_H */
