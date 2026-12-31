/* Canonical Apple (macOS & iOS) OCR C-ABI core for `nativeview-document-extract`.
 * Rasterizes requested PDF pages via PDFKit/CoreGraphics for Vision (`VNRecognizeTextRequest`)
 * OCR and recognizes text in raster images. Never reads embedded PDF text via PDFKit; embedded
 * text is always extracted by the single cross-platform Rust PDF reader. */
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
#define nv_document_extract_apple_pdf_ocr nv_document_extract_apple_rs_pdf_ocr
#define nv_document_extract_apple_image nv_document_extract_apple_rs_image
#endif

/* Invoked synchronously while extracted UTF-8 bytes remain valid (`ptr` is non-NULL; `len` may be 0). */
typedef void (*nv_document_extract_apple_text_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Invoked synchronously per OCR'd PDF page while UTF-8 bytes remain valid. */
typedef void (*nv_document_extract_apple_page_text_cb)(
    void* ctx,
    uint32_t page_index,
    const uint8_t* ptr,
    size_t len);

/* Rasterizes the specified 0-based `page_indices` of a PDF (or all pages when `page_indices_len == 0`)
 * and runs Vision text recognition (`VNRecognizeTextRequest`) on each rendered page image.
 * `languages_csv` is an optional comma-separated list of BCP-47 language tags (e.g. "de-DE,en-US"). */
int32_t nv_document_extract_apple_pdf_ocr(
    const uint8_t* data,
    size_t data_len,
    const uint32_t* page_indices,
    size_t page_indices_len,
    const uint8_t* languages_csv,
    size_t languages_len,
    size_t max_output_chars,
    nv_document_extract_apple_page_text_cb on_page_text,
    void* ctx,
    uint32_t* out_page_count);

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
