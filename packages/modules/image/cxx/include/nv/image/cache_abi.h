// Inbound C ABI for the shared bounded LRU image cache (`packages/modules/image/src/c_api/`).
// Types, enums, callbacks, and layout assertions are single-sourced via `#[derive(NvAbi)]`
// in `nv_image_cache_abi.generated.h`.
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nv/image/nv_image_cache_abi.generated.h"

NV_EXTERN_C_BEGIN

typedef struct NvImageCacheHandle NvImageCache;

NvImageCache* nv_image_cache_create(
    uint32_t max_entries,
    size_t max_bytes,
    NvImageEvictCb evict_cb,
    void* evict_ctx);

void nv_image_cache_destroy(NvImageCache* cache);

uint8_t nv_image_cache_lookup(
    NvImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    float target_w,
    float target_h,
    uint64_t now_ms,
    NvImageLookupResult* out);

uint8_t nv_image_cache_deliver(
    NvImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    uint16_t bucket,
    uint32_t generation,
    uint32_t width,
    uint32_t height,
    size_t byte_cost,
    size_t user_handle,
    uint64_t now_ms);

void nv_image_cache_fail(
    NvImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    uint16_t bucket,
    uint32_t generation,
    uint64_t now_ms);

void nv_image_cache_cancel(
    NvImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    uint16_t bucket,
    uint32_t generation);

uint8_t nv_image_cache_lookup_retained(
    NvImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    float target_w,
    float target_h,
    uint64_t now_ms,
    NvImageRetainCb retain_cb,
    void* retain_ctx,
    NvImageLookupResult* out);

uint8_t nv_image_cache_peek_retained(
    NvImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    float target_w,
    float target_h,
    NvImageRetainCb retain_cb,
    void* retain_ctx,
    NvImageLookupResult* out);

uint8_t nv_image_cache_stats(
    const NvImageCache* cache,
    size_t* out_entries,
    size_t* out_bytes);

uint8_t nv_image_cache_trim(NvImageCache* cache, uint8_t level);

NV_EXTERN_C_END
