#ifndef NVE_APPLE_IMAGE_CORE_H
#define NVE_APPLE_IMAGE_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NVE_APPLE_IMAGE_MAX_DIMENSION = 16384u,
  NVE_APPLE_IMAGE_MAX_RAW_RGBA_BYTES = 64u * 1024u * 1024u,
};

typedef enum NveAppleImageFit {
  NVE_APPLE_IMAGE_FIT_COVER = 0, NVE_APPLE_IMAGE_FIT_CONTAIN = 1, NVE_APPLE_IMAGE_FIT_FILL = 2,
  NVE_APPLE_IMAGE_FIT_NONE = 3, NVE_APPLE_IMAGE_FIT_SCALE_DOWN = 4,
} NveAppleImageFit;

typedef enum NveAppleMemoryPressureLevel {
  NVE_APPLE_MEMORY_PRESSURE_MODERATE = 1, NVE_APPLE_MEMORY_PRESSURE_BACKGROUND = 2, NVE_APPLE_MEMORY_PRESSURE_CRITICAL = 3,
} NveAppleMemoryPressureLevel;

typedef struct NveAppleDecodedImage {
  CGImageRef _Nullable image;
  CGSize natural_size;
  size_t byte_count;
  uint16_t bucket_px;
  bool is_natural_size;
} NveAppleDecodedImage;

typedef struct NveAppleImageCacheCore NveAppleImageCacheCore;

typedef enum NveAppleImageReadyStatus {
  NVE_APPLE_IMAGE_READY_OK = 0, NVE_APPLE_IMAGE_READY_RETRY = 1, NVE_APPLE_IMAGE_READY_FAILED = 2,
} NveAppleImageReadyStatus;

typedef void (*NveAppleImageReadyFn)(void * _Nullable ctx, NveAppleImageReadyStatus status, const NveAppleDecodedImage * _Nullable image);
typedef void (*NveAppleImageCtxDestroyFn)(void * _Nullable ctx);
typedef double (*NveAppleImageClockNowFn)(void * _Nullable ctx);
typedef void (*NveAppleImageClockFireFn)(void * _Nullable ctx);
typedef void (*NveAppleImageClockScheduleFn)(void * _Nullable ctx, double deadline_s, NveAppleImageClockFireFn _Nonnull fire, void * _Nullable fire_ctx);
typedef void (*NveAppleImageDecodeGateFn)(void * _Nullable ctx);

typedef struct NveAppleImageCacheConfig {
  size_t max_entries, max_bytes;
  bool observe_system_pressure, register_global;
  NveAppleImageClockNowFn _Nullable clock_now;
  NveAppleImageClockScheduleFn _Nullable clock_schedule;
  void * _Nullable clock_ctx;
  NveAppleImageCtxDestroyFn _Nullable clock_destroy;
  NveAppleImageDecodeGateFn _Nullable decode_gate;
  void * _Nullable gate_ctx;
  NveAppleImageCtxDestroyFn _Nullable gate_destroy;
} NveAppleImageCacheConfig;

typedef struct NveAppleImageCacheStats {
  size_t count, total_bytes, max_entries, max_bytes;
  uint64_t generation, decode_count;
} NveAppleImageCacheStats;

uint16_t nve_apple_image_quantize_bucket(uint32_t px);
uint16_t nve_apple_image_compute_target_bucket(CGSize natural_size, CGSize target_size_px, NveAppleImageFit fit);
uint16_t nve_apple_image_clamp_bucket_to_budget(CGSize natural_size, uint16_t bucket, size_t max_bytes);
NveAppleImageFit nve_apple_image_parse_fit(const char * _Nullable raw, size_t raw_len);
CGSize nve_apple_image_encoded_natural_size(const uint8_t * _Nullable bytes, size_t len);
bool nve_apple_image_is_tiny_encoded(const uint8_t * _Nullable bytes, size_t len);
bool nve_apple_image_is_tiny_inline_source(const char * _Nullable src, size_t src_len);
CGImageRef _Nullable nve_apple_image_create_raw_rgba(const uint8_t * _Nullable bytes, size_t len, uint32_t width, uint32_t height) CF_RETURNS_RETAINED;
bool nve_apple_image_decode_data(const uint8_t * _Nullable bytes, size_t len, CGSize target_size_px, NveAppleImageFit fit, int32_t explicit_bucket, NveAppleDecodedImage * _Nonnull out_image);
bool nve_apple_image_decode_source(const char * _Nullable src, size_t src_len, CGSize target_size_px, NveAppleImageFit fit, int32_t explicit_bucket, NveAppleDecodedImage * _Nonnull out_image);

size_t nve_apple_image_cache_default_max_bytes(void);
NveAppleImageCacheCore * _Nonnull nve_apple_image_cache_create(const NveAppleImageCacheConfig * _Nullable config);
void nve_apple_image_cache_destroy(NveAppleImageCacheCore * _Nullable cache);
bool nve_apple_image_cache_lookup_or_load_source(
    NveAppleImageCacheCore * _Nonnull cache, const char * _Nullable src, size_t src_len, CGSize target_size_px, NveAppleImageFit fit,
    bool async_allowed, NveAppleImageReadyFn _Nullable on_ready, void * _Nullable ready_ctx, NveAppleImageCtxDestroyFn _Nullable ready_destroy, NveAppleDecodedImage * _Nullable out_immediate);
bool nve_apple_image_cache_lookup_or_load_encoded(
    NveAppleImageCacheCore * _Nonnull cache, const char * _Nullable key, size_t key_len, const uint8_t * _Nullable bytes, size_t bytes_len,
    CGSize target_size_px, NveAppleImageFit fit, bool async_allowed, NveAppleImageReadyFn _Nullable on_ready, void * _Nullable ready_ctx, NveAppleImageCtxDestroyFn _Nullable ready_destroy, NveAppleDecodedImage * _Nullable out_immediate);
void nve_apple_image_cache_trim(NveAppleImageCacheCore * _Nonnull cache, NveAppleMemoryPressureLevel level);
void nve_apple_image_cache_clear(NveAppleImageCacheCore * _Nonnull cache);
void nve_apple_image_cache_set_held(NveAppleImageCacheCore * _Nonnull cache, bool held);
bool nve_apple_image_cache_drain(NveAppleImageCacheCore * _Nonnull cache);
NveAppleImageCacheStats nve_apple_image_cache_stats(const NveAppleImageCacheCore * _Nonnull cache);
bool nve_apple_image_cache_contains(const NveAppleImageCacheCore * _Nonnull cache, const char * _Nullable key, size_t key_len);
void nve_apple_image_cache_trim_all(NveAppleMemoryPressureLevel level);
size_t nve_apple_image_cache_live_count(void);

#ifdef __cplusplus
}
#endif

#endif /* NVE_APPLE_IMAGE_CORE_H */
