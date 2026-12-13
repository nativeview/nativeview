/* Thin C ABI for `nativeview-assets` `HybridAssetSource` (`NVAM0001` manifest + SSRF-hardened
 * HTTP + SHA-256 verification + bounded disk cache), shared by GTK, Qt, Windows C++ shells and
 * Dart/Flutter FFI. Status codes mirror `NvAssetStatus` in `nv/assets/path.h`. */
#ifndef NV_ASSETS_HYBRID_ABI_H
#define NV_ASSETS_HYBRID_ABI_H

#include <stddef.h>
#include <stdint.h>

#include "path.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvHybridAssetSource NvHybridAssetSource;

typedef void (*NvAssetBytesCb)(void *ctx, const uint8_t *ptr, size_t len);

NvHybridAssetSource *nv_assets_hybrid_create(const char *root_ptr, size_t root_len,
                                             const char *cache_dir_ptr, size_t cache_dir_len);

void nv_assets_hybrid_destroy(NvHybridAssetSource *handle);

int32_t nv_assets_hybrid_load(const NvHybridAssetSource *handle, const char *uri_ptr, size_t uri_len,
                              uint64_t max_bytes, uint64_t *size_out, NvAssetBytesCb on_bytes,
                              void *ctx);

int32_t nv_assets_hybrid_resolve_default(const char *uri_ptr, size_t uri_len, uint64_t max_bytes,
                                         uint64_t *size_out, NvAssetBytesCb on_bytes, void *ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_ASSETS_HYBRID_ABI_H */
