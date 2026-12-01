// X9 inbound C ABI for the shared bounded LRU image cache (`packages/core/resources/src/c_api.rs`).
// Exported by `libnve_runtime` (`nve_runtime`).
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "nve/host/api.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NveImageCacheHandle NveImageCache;

enum NveImageLookupStatus {
  NVE_IMAGE_LOOKUP_MISS = 0,
  NVE_IMAGE_LOOKUP_HIT = 1,
  NVE_IMAGE_LOOKUP_IN_FLIGHT = 2,
  NVE_IMAGE_LOOKUP_FAILED_BACKOFF = 3,
  NVE_IMAGE_LOOKUP_INVALID = 4,
};

typedef void (*NveImageEvictCb)(uintptr_t user_handle, void* ctx);

/// Invoked while holding the cache mutex on a HIT in `nve_image_cache_lookup_retained` /
/// `nve_image_cache_peek_retained`. Must not re-enter `nve_image_cache_*`, take outer locks, or
/// unwind. Skipped when `user_handle == 0`.
typedef void (*NveImageRetainCb)(uintptr_t user_handle, void* ctx);

typedef struct NveImageLookupResult {
  uint8_t status;
  uint8_t _pad0;
  uint16_t bucket;
  uint32_t generation;
  uint32_t width;
  uint32_t height;
  uintptr_t user_handle;
} NveImageLookupResult;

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
    uintptr_t user_handle,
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

enum NveMemoryPressureLevel {
  NVE_MEMORY_PRESSURE_MODERATE = 1,
  NVE_MEMORY_PRESSURE_BACKGROUND = 2,
  NVE_MEMORY_PRESSURE_CRITICAL = 3,
};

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

#ifdef __cplusplus
}  // extern "C"
#endif

NVE_STATIC_ASSERT(offsetof(NveImageLookupResult, status) == 0, "NveImageLookupResult::status offset");
NVE_STATIC_ASSERT(offsetof(NveImageLookupResult, bucket) == 2, "NveImageLookupResult::bucket offset");
NVE_STATIC_ASSERT(offsetof(NveImageLookupResult, generation) == 4, "NveImageLookupResult::generation offset");
NVE_STATIC_ASSERT(offsetof(NveImageLookupResult, width) == 8, "NveImageLookupResult::width offset");
NVE_STATIC_ASSERT(offsetof(NveImageLookupResult, height) == 12, "NveImageLookupResult::height offset");
NVE_STATIC_ASSERT(offsetof(NveImageLookupResult, user_handle) == 16, "NveImageLookupResult::user_handle offset");
NVE_STATIC_ASSERT(sizeof(NveImageLookupResult) == 16 + sizeof(uintptr_t), "NveImageLookupResult size");
