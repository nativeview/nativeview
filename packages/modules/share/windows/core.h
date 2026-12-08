/* Canonical Windows share sheet core (`IDataTransferManagerInterop::ShowShareUIForWindow`
 * dynamically loaded from `combase.dll`, with `ShellExecuteW` `mailto:` fallback on desktop
 * sessions). Compiles cleanly under MSVC and MinGW-w64 GCC 16 with `-Wall -Wextra -Werror`. */
#ifndef NV_SHARE_WIN_CORE_H
#define NV_SHARE_WIN_CORE_H

#include <nv/share/nv_share_policy.generated.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_SHARE_WIN_OK 0
#define NV_SHARE_WIN_UNSUPPORTED -2
#define NV_SHARE_WIN_PERMISSION_DENIED -3
#define NV_SHARE_WIN_INVALID_ARG -4
#define NV_SHARE_WIN_CANCELLED -6
#define NV_SHARE_WIN_IO_ERROR -7
#define NV_SHARE_WIN_INTERNAL_ERROR -8

#define NV_SHARE_WIN_OUTCOME_COMPLETED 1u
#define NV_SHARE_WIN_OUTCOME_DISMISSED 2u

#ifdef NV_SHARE_WIN_RUST_BUILD
#define nv_share_win_create nv_share_win_rs_create
#define nv_share_win_destroy nv_share_win_rs_destroy
#define nv_share_win_can_share nv_share_win_rs_can_share
#define nv_share_win_share nv_share_win_rs_share
#endif

typedef struct NvShareWinHost NvShareWinHost;

typedef struct NvShareWinPayload {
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
} NvShareWinPayload;

typedef struct NvShareWinResult {
  uint8_t outcome;
  uint8_t activity_type[NV_MAX_SHARE_ACTIVITY_TYPE_BYTES];
  size_t activity_type_len;
} NvShareWinResult;

NvShareWinHost* nv_share_win_create(void);
void nv_share_win_destroy(NvShareWinHost* host);
int32_t nv_share_win_can_share(NvShareWinHost* host, uint8_t* out_can);
int32_t nv_share_win_share(
    NvShareWinHost* host,
    const NvShareWinPayload* payload,
    NvShareWinResult* out_res);

#ifdef __cplusplus
}
#endif

#endif /* NV_SHARE_WIN_CORE_H */
