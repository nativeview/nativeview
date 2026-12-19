#ifndef NV_APPLE_IMAGE_CORE_H
#define NV_APPLE_IMAGE_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NV_APPLE_IMAGE_MAX_DIMENSION = 16384u,
  NV_APPLE_IMAGE_MAX_RAW_RGBA_BYTES = 64u * 1024u * 1024u,
};

typedef enum NvAppleImageFit {
  NV_APPLE_IMAGE_FIT_COVER = 0, NV_APPLE_IMAGE_FIT_CONTAIN = 1, NV_APPLE_IMAGE_FIT_FILL = 2,
  NV_APPLE_IMAGE_FIT_NONE = 3, NV_APPLE_IMAGE_FIT_SCALE_DOWN = 4,
} NvAppleImageFit;

typedef enum NvAppleMemoryPressureLevel {
  NV_APPLE_MEMORY_PRESSURE_MODERATE = 1, NV_APPLE_MEMORY_PRESSURE_BACKGROUND = 2, NV_APPLE_MEMORY_PRESSURE_CRITICAL = 3,
} NvAppleMemoryPressureLevel;

typedef struct NvAppleDecodedImage {
  CGImageRef _Nullable image;
  CGSize natural_size;
  size_t byte_count;
  uint16_t bucket_px;
  bool is_natural_size;
} NvAppleDecodedImage;

typedef struct NvAppleImageCacheCore NvAppleImageCacheCore;

typedef enum NvAppleImageReadyStatus {
  NV_APPLE_IMAGE_READY_OK = 0, NV_APPLE_IMAGE_READY_RETRY = 1, NV_APPLE_IMAGE_READY_FAILED = 2,
} NvAppleImageReadyStatus;

typedef void (*NvAppleImageReadyFn)(void * _Nullable ctx, NvAppleImageReadyStatus status, const NvAppleDecodedImage * _Nullable image);
typedef void (*NvAppleImageCtxDestroyFn)(void * _Nullable ctx);
typedef double (*NvAppleImageClockNowFn)(void * _Nullable ctx);
typedef void (*NvAppleImageClockFireFn)(void * _Nullable ctx);
typedef void (*NvAppleImageClockScheduleFn)(void * _Nullable ctx, double deadline_s, NvAppleImageClockFireFn _Nonnull fire, void * _Nullable fire_ctx);
typedef void (*NvAppleImageDecodeGateFn)(void * _Nullable ctx);

typedef struct NvAppleImageCacheConfig {
  size_t max_entries, max_bytes;
  bool observe_system_pressure, register_global;
  NvAppleImageClockNowFn _Nullable clock_now;
  NvAppleImageClockScheduleFn _Nullable clock_schedule;
  void * _Nullable clock_ctx;
  NvAppleImageCtxDestroyFn _Nullable clock_destroy;
  NvAppleImageDecodeGateFn _Nullable decode_gate;
  void * _Nullable gate_ctx;
  NvAppleImageCtxDestroyFn _Nullable gate_destroy;
} NvAppleImageCacheConfig;

typedef struct NvAppleImageCacheStats {
  size_t count, total_bytes, max_entries, max_bytes;
  uint64_t generation, decode_count;
} NvAppleImageCacheStats;

float nv_apple_image_clamp_resize_multiplier(float mult);
uint16_t nv_apple_image_quantize_bucket(uint32_t px);
uint16_t nv_apple_image_compute_target_bucket(CGSize natural_size, CGSize target_size_px, NvAppleImageFit fit);
uint16_t nv_apple_image_compute_target_bucket_scaled(CGSize natural_size, CGSize target_size_px, NvAppleImageFit fit, float resize_multiplier);
uint16_t nv_apple_image_clamp_bucket_to_budget(CGSize natural_size, uint16_t bucket, size_t max_bytes);
NvAppleImageFit nv_apple_image_parse_fit(const char * _Nullable raw, size_t raw_len);
CGSize nv_apple_image_encoded_natural_size(const uint8_t * _Nullable bytes, size_t len);
bool nv_apple_image_is_tiny_encoded(const uint8_t * _Nullable bytes, size_t len);
bool nv_apple_image_is_tiny_inline_source(const char * _Nullable src, size_t src_len);
CGImageRef _Nullable nv_apple_image_create_raw_rgba(const uint8_t * _Nullable bytes, size_t len, uint32_t width, uint32_t height) CF_RETURNS_RETAINED;
bool nv_apple_image_decode_cfdata(CFDataRef _Nullable data, CGSize target_size_px, NvAppleImageFit fit, int32_t explicit_bucket, NvAppleDecodedImage * _Nonnull out_image);
bool nv_apple_image_decode_data(const uint8_t * _Nullable bytes, size_t len, CGSize target_size_px, NvAppleImageFit fit, int32_t explicit_bucket, NvAppleDecodedImage * _Nonnull out_image);
bool nv_apple_image_decode_source(const char * _Nullable src, size_t src_len, CGSize target_size_px, NvAppleImageFit fit, int32_t explicit_bucket, NvAppleDecodedImage * _Nonnull out_image);

size_t nv_apple_image_cache_default_max_bytes(void);
NvAppleImageCacheCore * _Nonnull nv_apple_image_cache_create(const NvAppleImageCacheConfig * _Nullable config);
void nv_apple_image_cache_destroy(NvAppleImageCacheCore * _Nullable cache);
bool nv_apple_image_cache_lookup_or_load_source(
    NvAppleImageCacheCore * _Nonnull cache, const char * _Nullable src, size_t src_len, CGSize target_size_px, NvAppleImageFit fit,
    bool async_allowed, NvAppleImageReadyFn _Nullable on_ready, void * _Nullable ready_ctx, NvAppleImageCtxDestroyFn _Nullable ready_destroy, NvAppleDecodedImage * _Nullable out_immediate);
void nv_apple_image_cache_prefetch_source(
    NvAppleImageCacheCore * _Nonnull cache, const char * _Nullable src, size_t src_len, CGSize target_size_px, NvAppleImageFit fit, float resize_multiplier);
void nv_apple_image_http_cache_clear(void);
bool nv_apple_image_cache_lookup_or_load_encoded(
    NvAppleImageCacheCore * _Nonnull cache, const char * _Nullable key, size_t key_len, const uint8_t * _Nullable bytes, size_t bytes_len,
    CGSize target_size_px, NvAppleImageFit fit, bool async_allowed, NvAppleImageReadyFn _Nullable on_ready, void * _Nullable ready_ctx, NvAppleImageCtxDestroyFn _Nullable ready_destroy, NvAppleDecodedImage * _Nullable out_immediate);
/* Zero-copy variant for callers that already hold an immutable `CFDataRef` / `NSData *`:
 * retains the `CFDataRef` across async decode instead of copying the encoded bytes. */
bool nv_apple_image_cache_lookup_or_load_encoded_cfdata(
    NvAppleImageCacheCore * _Nonnull cache, const char * _Nullable key, size_t key_len, CFDataRef _Nullable data,
    CGSize target_size_px, NvAppleImageFit fit, bool async_allowed, NvAppleImageReadyFn _Nullable on_ready, void * _Nullable ready_ctx, NvAppleImageCtxDestroyFn _Nullable ready_destroy, NvAppleDecodedImage * _Nullable out_immediate);
void nv_apple_image_cache_trim(NvAppleImageCacheCore * _Nonnull cache, NvAppleMemoryPressureLevel level);
void nv_apple_image_cache_clear(NvAppleImageCacheCore * _Nonnull cache);
void nv_apple_image_cache_set_held(NvAppleImageCacheCore * _Nonnull cache, bool held);
bool nv_apple_image_cache_drain(NvAppleImageCacheCore * _Nonnull cache);
NvAppleImageCacheStats nv_apple_image_cache_stats(const NvAppleImageCacheCore * _Nonnull cache);
bool nv_apple_image_cache_contains(const NvAppleImageCacheCore * _Nonnull cache, const char * _Nullable key, size_t key_len);
void nv_apple_image_cache_trim_all(NvAppleMemoryPressureLevel level);
size_t nv_apple_image_cache_live_count(void);

#ifdef __cplusplus
}
#endif

#endif /* NV_APPLE_IMAGE_CORE_H */
