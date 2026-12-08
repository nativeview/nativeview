/* Canonical Linux share sheet core (XDG Desktop Portal `org.freedesktop.portal.OpenURI` over GIO
 * with `xdg-email` and `xdg-open` POSIX fallbacks). Zero GTK3 dependency. */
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

typedef struct NvShareLinuxResult {
  uint8_t outcome;
  uint8_t activity_type[NV_MAX_SHARE_ACTIVITY_TYPE_BYTES];
  size_t activity_type_len;
} NvShareLinuxResult;

NvShareLinuxHost* nv_share_linux_create(void);
void nv_share_linux_destroy(NvShareLinuxHost* host);
int32_t nv_share_linux_can_share(NvShareLinuxHost* host, uint8_t* out_can);
int32_t nv_share_linux_share(
    NvShareLinuxHost* host,
    const NvShareLinuxPayload* payload,
    NvShareLinuxResult* out_res);

#ifdef __cplusplus
}
#endif

#endif /* NV_SHARE_LINUX_CORE_H */
