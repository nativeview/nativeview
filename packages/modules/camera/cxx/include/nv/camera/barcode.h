/* Pure-Rust QR luma decoder C ABI (`packages/modules/camera/src/barcode.rs`). */
#ifndef NV_CAMERA_BARCODE_H
#define NV_CAMERA_BARCODE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Decodes QR codes from an 8-bit grayscale (`Y` / luma) buffer into a newly allocated wire buffer
 * (`u32` count followed by `count` wire-encoded `BarcodeDetected` records).
 *
 * Returns `0` (`NV_MOD_OK`) on success (setting `*out_ptr = NULL` and `*out_len = 0` if no QR
 * codes were found), or a negative `NvModStatus` code (e.g., `-4` `NV_MOD_INVALID_ARG`) when
 * `out_ptr` or `out_len` is null. Free non-null `*out_ptr` via `nv_camera_barcode_wire_free`. */
int32_t nv_camera_decode_qr_luma_wire(
    uint32_t session_id,
    uint32_t width,
    uint32_t height,
    uint32_t stride,
    const uint8_t* luma_ptr,
    size_t luma_len,
    uint8_t** out_ptr,
    size_t* out_len);

/* Frees a wire buffer previously returned by `nv_camera_decode_qr_luma_wire`. */
void nv_camera_barcode_wire_free(uint8_t* ptr, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* NV_CAMERA_BARCODE_H */
