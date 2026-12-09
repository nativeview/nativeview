/* Canonical Apple (macOS & iOS PDFKit + Vision) document extraction & OCR C-ABI core.
 * Extracts embedded text per page with PDFKit and automatically falls back to Vision
 * (`VNRecognizeTextRequest`, accurate level) for scanned PDF pages and raster images. */
#ifndef NV_DOCUMENT_EXTRACT_APPLE_CORE_H
#define NV_DOCUMENT_EXTRACT_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_DOCUMENT_EXTRACT_APPLE_OK 0
#define NV_DOCUMENT_EXTRACT_APPLE_UNSUPPORTED -2
#define NV_DOCUMENT_EXTRACT_APPLE_INVALID_ARG -4
#define NV_DOCUMENT_EXTRACT_APPLE_MALFORMED -5
#define NV_DOCUMENT_EXTRACT_APPLE_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_DOCUMENT_EXTRACT_APPLE_RUST_BUILD
#define nv_document_extract_apple_pdf nv_document_extract_apple_rs_pdf
#define nv_document_extract_apple_image nv_document_extract_apple_rs_image
#endif

/* Invoked synchronously while extracted UTF-8 bytes remain valid (`ptr` is non-NULL; `len` may be 0). */
typedef void (*nv_document_extract_apple_text_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Extracts text from a PDF buffer using PDFKit, with optional Vision OCR fallback on pages
 * that contain little or no embedded text. `languages_csv` is an optional comma-separated list
 * of BCP-47 language tags (e.g. "de-DE,en-US"). */
int32_t nv_document_extract_apple_pdf(
    const uint8_t* data,
    size_t data_len,
    const uint8_t* languages_csv,
    size_t languages_len,
    uint8_t enable_ocr,
    size_t max_output_chars,
    nv_document_extract_apple_text_cb on_text,
    void* ctx,
    uint32_t* out_page_count,
    uint8_t* out_used_ocr);

/* Runs Vision text recognition on an encoded image buffer (PNG, JPEG, TIFF, HEIC, BMP, WebP). */
int32_t nv_document_extract_apple_image(
    const uint8_t* data,
    size_t data_len,
    const uint8_t* languages_csv,
    size_t languages_len,
    nv_document_extract_apple_text_cb on_text,
    void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_DOCUMENT_EXTRACT_APPLE_CORE_H */
