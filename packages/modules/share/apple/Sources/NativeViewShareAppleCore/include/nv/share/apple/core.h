/* Canonical Apple share sheet core (macOS `NSSharingServicePicker`, iOS `UIActivityViewController`).
 * Compiled identically by Cargo (`nativeview-share` `build.rs`), CMake, SwiftPM, and Flutter Darwin.
 * Gracefully detects headless / non-windowed test processes so CLI & unit-test binaries never crash. */
#ifndef NV_SHARE_APPLE_CORE_H
#define NV_SHARE_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus`. */
#define NV_SHARE_APPLE_OK 0
#define NV_SHARE_APPLE_UNSUPPORTED -2
#define NV_SHARE_APPLE_PERMISSION_DENIED -3
#define NV_SHARE_APPLE_INVALID_ARG -4
#define NV_SHARE_APPLE_CANCELLED -6
#define NV_SHARE_APPLE_IO_ERROR -7
#define NV_SHARE_APPLE_INTERNAL_ERROR -8

/* Matches `ShareOutcome`. */
#define NV_SHARE_OUTCOME_COMPLETED 1u
#define NV_SHARE_OUTCOME_DISMISSED 2u

#ifdef NV_SHARE_APPLE_RUST_BUILD
#define nv_share_apple_create nv_share_apple_rs_create
#define nv_share_apple_destroy nv_share_apple_rs_destroy
#define nv_share_apple_can_share nv_share_apple_rs_can_share
#define nv_share_apple_share nv_share_apple_rs_share
#endif

typedef struct NvShareAppleHost NvShareAppleHost;

typedef struct NvShareApplePayload {
  const uint8_t* title;
  size_t title_len;
  const uint8_t* text;
  size_t text_len;
  const uint8_t* url;
  size_t url_len;
  const uint8_t* subject;
  size_t subject_len;
  const uint8_t* const* file_ptrs;
  const size_t* file_lens;
  size_t file_count;
} NvShareApplePayload;

typedef void (*nv_share_apple_done_cb)(
    void* ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t* activity_type,
    size_t activity_type_len);

/* Creates an opaque Apple share host handle. */
NvShareAppleHost* nv_share_apple_create(void);

/* Destroys `host` and cancels/suppresses any in-flight share sheet completions. */
void nv_share_apple_destroy(NvShareAppleHost* host);

/* Reports whether an active macOS window or iOS view controller is available to present sharing. */
int32_t nv_share_apple_can_share(NvShareAppleHost* host, uint8_t* out_can);

/* Presents `NSSharingServicePicker` (macOS) or `UIActivityViewController` (iOS) on the main thread
 * and invokes `on_done(ctx, status, outcome, activity_type, activity_type_len)` exactly once.
 * Copies all payload bytes synchronously before returning. */
void nv_share_apple_share(
    NvShareAppleHost* host,
    const NvShareApplePayload* payload,
    nv_share_apple_done_cb on_done,
    void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_SHARE_APPLE_CORE_H */
