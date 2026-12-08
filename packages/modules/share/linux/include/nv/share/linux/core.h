/* Canonical Linux share sheet core (XDG Desktop Portal `org.freedesktop.portal.OpenURI` over GIO
 * with `org.freedesktop.portal.Request::Response` signal handling and `xdg-email` / `xdg-open`
 * fallbacks executed asynchronously off the calling UI thread). Zero GTK3 dependency. */
#ifndef NV_SHARE_LINUX_CORE_H
#define NV_SHARE_LINUX_CORE_H

#include <nv/share/nv_share_policy.generated.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_SHARE_LINUX_OK 0
#define NV_SHARE_LINUX_UNSUPPORTED -2
#define NV_SHARE_LINUX_PERMISSION_DENIED -3
#define NV_SHARE_LINUX_INVALID_ARG -4
#define NV_SHARE_LINUX_CANCELLED -6
#define NV_SHARE_LINUX_IO_ERROR -7
#define NV_SHARE_LINUX_INTERNAL_ERROR -8

#define NV_SHARE_LINUX_OUTCOME_COMPLETED 1u
#define NV_SHARE_LINUX_OUTCOME_DISMISSED 2u

#ifdef NV_SHARE_LINUX_RUST_BUILD
#define nv_share_linux_create nv_share_linux_rs_create
#define nv_share_linux_destroy nv_share_linux_rs_destroy
#define nv_share_linux_can_share nv_share_linux_rs_can_share
#define nv_share_linux_share nv_share_linux_rs_share
#define nv_share_linux_decode_file_uri nv_share_linux_rs_decode_file_uri
#define nv_share_linux_safe_cli_path nv_share_linux_rs_safe_cli_path
#endif

typedef struct NvShareLinuxHost NvShareLinuxHost;

typedef struct NvShareLinuxPayload {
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
} NvShareLinuxPayload;

typedef void (*nv_share_linux_done_cb)(
    void* ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t* activity_type,
    size_t activity_type_len);

NvShareLinuxHost* nv_share_linux_create(void);
void nv_share_linux_destroy(NvShareLinuxHost* host);
int32_t nv_share_linux_can_share(NvShareLinuxHost* host, uint8_t* out_can);
void nv_share_linux_share(
    NvShareLinuxHost* host,
    const NvShareLinuxPayload* payload,
    nv_share_linux_done_cb on_done,
    void* ctx);

/* Exposed for unit tests: decodes `file://` URIs (case-insensitive, percent-decoded) and
 * returns a `malloc`-allocated local path safe against `-`-prefixed CLI flag injection. */
char* nv_share_linux_decode_file_uri(const char* raw);
char* nv_share_linux_safe_cli_path(const char* raw);

#ifdef __cplusplus
}
#endif

#endif /* NV_SHARE_LINUX_CORE_H */
