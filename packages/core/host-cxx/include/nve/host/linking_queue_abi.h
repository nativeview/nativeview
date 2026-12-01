// X9 inbound C ABI for the shared bounded incoming deep-link queue
// (`packages/core/runtime/src/linking_c_api.rs`), exported by `libnve_runtime`.
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nve/host/api.h"

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NVE_LINKING_MAX_PENDING_URLS = 16,
  NVE_LINKING_MAX_URL_BYTES = 8192,
  NVE_LINKING_BROADCAST_SURFACE = 0,
};

typedef struct NveLinkingQueueHandle NveLinkingQueue;

NveLinkingQueue* nve_linking_queue_create(void);
void nve_linking_queue_destroy(NveLinkingQueue* queue);

uint8_t nve_linking_queue_enqueue(
    NveLinkingQueue* queue,
    uint32_t target_surface_id,
    const uint8_t* url_ptr,
    size_t url_len,
    uint8_t is_launch);

/// Pops the oldest URL for `surface_id` (or broadcast) into `out_buf[..out_cap]`:
/// - returns `1` on pop (`*out_len <= out_cap`);
/// - returns `0` with `*out_len == 0` when empty or on invalid arguments;
/// - returns `0` with `*out_len > out_cap` when `out_cap` is too small (entry remains queued).
uint8_t nve_linking_queue_take(
    NveLinkingQueue* queue,
    uint32_t surface_id,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len);

void nve_linking_queue_discard_surface(NveLinkingQueue* queue, uint32_t surface_id);
size_t nve_linking_queue_len(const NveLinkingQueue* queue);
void nve_linking_queue_clear(NveLinkingQueue* queue);

uint8_t nve_linking_validate_url(
    const uint8_t* url_ptr,
    size_t url_len,
    size_t* out_start,
    size_t* out_len);

#ifdef __cplusplus
}  // extern "C"
#endif

NVE_STATIC_ASSERT(NVE_LINKING_MAX_PENDING_URLS == 16, "NVE_LINKING_MAX_PENDING_URLS");
NVE_STATIC_ASSERT(NVE_LINKING_MAX_URL_BYTES == 8192, "NVE_LINKING_MAX_URL_BYTES");
