/* Pure-Rust QR luma decoder C ABI (`packages/modules/camera/src/barcode.rs`). */
#ifndef NV_CAMERA_BARCODE_H
#define NV_CAMERA_BARCODE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status returned by `nv_camera_decode_qr_luma_strided_into` when `out_cap` is smaller than
 * the encoded wire payload (`*out_written` receives the exact required byte count). */
#define NV_CAMERA_BARCODE_BUFFER_TOO_SMALL 2

/* Decodes QR codes from an 8-bit grayscale (`Y` / luma) buffer with arbitrary `row_stride` and
 * `pixel_stride` (`>= 1`) directly into caller-provided `out_buf` (`out_cap` bytes), performing
 * zero pixel copies and zero output heap allocations.
 *
 * Wire format written into `out_buf`: `u32` little-endian count followed by `count` wire-encoded
 * `BarcodeDetected` records.
 *
 * Returns:
 * - `0` (`NV_MOD_OK`): success (`*out_written == 0` when no QR codes were detected).
 * - `NV_CAMERA_BARCODE_BUFFER_TOO_SMALL` (`2`): `out_cap` is too small; `*out_written` holds the
 *   exact required byte length so the caller can grow its reusable buffer and retry.
 * - `-4` (`NV_MOD_INVALID_ARG`): `out_written` is null. */
int32_t nv_camera_decode_qr_luma_strided_into(
    uint32_t session_id,
    uint32_t width,
    uint32_t height,
    uint32_t row_stride,
    uint32_t pixel_stride,
    const uint8_t* luma_ptr,
    size_t luma_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_written);

#ifdef __cplusplus
}
#endif

#endif /* NV_CAMERA_BARCODE_H */
