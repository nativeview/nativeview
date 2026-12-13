/* Apple (macOS + iOS) C-ABI core of `nativeview-assets`: the `asset://` root (NSBundle resources
 * or `<exe dir>/assets`) and bounded, contained reads under it. Compiled by SwiftPM
 * (`NativeViewAssetsAppleCore`) and Cargo (`nativeview-assets` `build.rs`, `native` feature). */
#ifndef NV_ASSETS_APPLE_CORE_H
#define NV_ASSETS_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#include "../../../../cxx/include/nv/assets/path.h"

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_ASSETS_APPLE_RUST_BUILD
#define nv_assets_apple_root nv_assets_apple_rs_root
#define nv_assets_apple_read nv_assets_apple_rs_read
#define nv_assets_apple_register_font_bytes nv_assets_apple_rs_register_font_bytes
#endif

typedef void (*nv_assets_apple_bytes_cb)(void *ctx, const uint8_t *ptr, size_t len);

/* Emits the UTF-8 `asset://` root once through `on_root`; returns NV_ASSET_OK or NV_ASSET_NOT_FOUND. */
int32_t nv_assets_apple_root(nv_assets_apple_bytes_cb on_root, void *ctx);

/* Reads `uri` (`asset://<rel>`) under `root` (UTF-8, `root_len` bytes; NULL = `nv_assets_apple_root`)
 * and emits the bytes once through `on_bytes`; returns an `NvAssetStatus` (the observed size in
 * `*size_out`, nullable, for NV_ASSET_TOO_LARGE). */
int32_t nv_assets_apple_read(const char *root, size_t root_len, const char *uri, size_t uri_len, uint64_t max_bytes,
                             uint64_t *size_out, nv_assets_apple_bytes_cb on_bytes, void *ctx);

/* Registers raw TrueType/OpenType font bytes into CoreText (`CTFontManagerRegisterGraphicsFont`).
 * Returns 1 on success (including already-registered), 0 on invalid font data or error. */
int32_t nv_assets_apple_register_font_bytes(const uint8_t *bytes, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* NV_ASSETS_APPLE_CORE_H */
