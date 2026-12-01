// X9 inbound C ABI for the shared bounded LRU image cache (`packages/core/resources/src/c_api.rs`).
// Exported by `libnve_runtime` (`nve_runtime`).
#pragma once

#include <stddef.h>
#include <stdint.h>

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

uint8_t nve_image_cache_trim(NveImageCache* cache, uint8_t level);

#ifdef __cplusplus
}  // extern "C"

static_assert(offsetof(NveImageLookupResult, status) == 0, "NveImageLookupResult::status offset");
static_assert(offsetof(NveImageLookupResult, bucket) == 2, "NveImageLookupResult::bucket offset");
static_assert(offsetof(NveImageLookupResult, generation) == 4, "NveImageLookupResult::generation offset");
static_assert(offsetof(NveImageLookupResult, width) == 8, "NveImageLookupResult::width offset");
static_assert(offsetof(NveImageLookupResult, height) == 12, "NveImageLookupResult::height offset");
static_assert(offsetof(NveImageLookupResult, user_handle) == 16, "NveImageLookupResult::user_handle offset");
static_assert(sizeof(NveImageLookupResult) == 16 + sizeof(uintptr_t), "NveImageLookupResult size");
#endif
