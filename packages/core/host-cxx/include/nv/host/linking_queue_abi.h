// X9 inbound C ABI for the shared bounded incoming deep-link queue
// (`packages/core/runtime/src/linking_c_api.rs`), exported by `libnv_runtime`.
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nv/host/api.h"

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NV_LINKING_BROADCAST_SURFACE = 0,
};

typedef struct NvLinkingQueueHandle NvLinkingQueue;

NvLinkingQueue* nv_linking_queue_create(void);
void nv_linking_queue_destroy(NvLinkingQueue* queue);

uint8_t nv_linking_queue_enqueue(
    NvLinkingQueue* queue,
    uint32_t target_surface_id,
    const uint8_t* url_ptr,
    size_t url_len,
    uint8_t is_launch);

/// Pops the oldest URL for `surface_id` (or broadcast) into `out_buf[..out_cap]`:
/// - returns `1` on pop (`*out_len <= out_cap`);
/// - returns `0` with `*out_len == 0` when empty or on invalid arguments;
/// - returns `0` with `*out_len > out_cap` when `out_cap` is too small (entry remains queued).
uint8_t nv_linking_queue_take(
    NvLinkingQueue* queue,
    uint32_t surface_id,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len);

void nv_linking_queue_discard_surface(NvLinkingQueue* queue, uint32_t surface_id);
size_t nv_linking_queue_len(const NvLinkingQueue* queue);
void nv_linking_queue_clear(NvLinkingQueue* queue);

uint8_t nv_linking_validate_url(
    const uint8_t* url_ptr,
    size_t url_len,
    size_t* out_start,
    size_t* out_len);

#ifdef __cplusplus
}  // extern "C"
#endif

NV_STATIC_ASSERT(NV_LINKING_BROADCAST_SURFACE == 0, "NV_LINKING_BROADCAST_SURFACE");
