// Inbound C ABI for the shared bounded LRU image cache (`packages/modules/image/src/c_api/`).
// Types, enums, callbacks, and layout assertions are single-sourced via `#[derive(NveAbi)]`
// in `nve_image_cache_abi.generated.h`.
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nve/image/nve_image_cache_abi.generated.h"

NVE_EXTERN_C_BEGIN

typedef struct NveImageCacheHandle NveImageCache;

NveImageCache* nve_image_cache_create(
    uint32_t max_entries,
    size_t max_bytes,
    NveImageEvictCb evict_cb,
    void* evict_ctx);

void nve_image_cache_destroy(NveImageCache* cache);

uint8_t nve_image_cache_lookup(
    NveImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    float target_w,
    float target_h,
    uint64_t now_ms,
    NveImageLookupResult* out);

uint8_t nve_image_cache_deliver(
    NveImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    uint16_t bucket,
    uint32_t generation,
    uint32_t width,
    uint32_t height,
    size_t byte_cost,
    size_t user_handle,
    uint64_t now_ms);

void nve_image_cache_fail(
    NveImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    uint16_t bucket,
    uint32_t generation,
    uint64_t now_ms);

void nve_image_cache_cancel(
    NveImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    uint16_t bucket,
    uint32_t generation);

uint8_t nve_image_cache_lookup_retained(
    NveImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    float target_w,
    float target_h,
    uint64_t now_ms,
    NveImageRetainCb retain_cb,
    void* retain_ctx,
    NveImageLookupResult* out);

uint8_t nve_image_cache_peek_retained(
    NveImageCache* cache,
    const uint8_t* url_ptr,
    size_t url_len,
    float target_w,
    float target_h,
    NveImageRetainCb retain_cb,
    void* retain_ctx,
    NveImageLookupResult* out);

uint8_t nve_image_cache_stats(
    const NveImageCache* cache,
    size_t* out_entries,
    size_t* out_bytes);

uint8_t nve_image_cache_trim(NveImageCache* cache, uint8_t level);

NVE_EXTERN_C_END
