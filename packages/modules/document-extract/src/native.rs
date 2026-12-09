//! Native OS document extraction & OCR backend (`feature = "native"`).
//!
//! - Apple (`macos` / `ios`): delegates to `apple/Sources/NativeViewDocumentExtractAppleCore/core.m`
//!   (`PDFKit` per-page extraction + `Vision` `VNRecognizeTextRequest` OCR fallback).
//! - Other targets (Linux, Windows, `wasm32`): cleanly reports `UnsupportedFormat` so PDF callers
//!   fall back to the pure-Rust embedded PDF extractor and image OCR reports unavailability.

use crate::error::ExtractError;
use crate::ocr::{DocumentOcrBackend, OcrResult};
use crate::ExtractOptions;

/// OS-native [`DocumentOcrBackend`] (Apple `PDFKit` + `Vision` on macOS/iOS).
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeDocumentOcr;

impl NativeDocumentOcr {
    /// Creates a new [`NativeDocumentOcr`] handle.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl DocumentOcrBackend for NativeDocumentOcr {
    fn is_available(&self) -> bool {
        platform::is_available()
    }

    fn extract_pdf(
        &self,
        pdf_bytes: &[u8],
        opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        platform::extract_pdf(pdf_bytes, opts)
    }

    fn ocr_image(
        &self,
        image_bytes: &[u8],
        opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        platform::ocr_image(image_bytes, opts)
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use core::ffi::c_void;

    use crate::error::ExtractError;
    use crate::ocr::OcrResult;
    use crate::ExtractOptions;

    const STATUS_OK: i32 = 0;
    const STATUS_UNSUPPORTED: i32 = -2;
    const STATUS_INVALID_ARG: i32 = -4;
    const STATUS_MALFORMED: i32 = -5;

    type TextCb = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);

    unsafe extern "C" {
        fn nv_document_extract_apple_rs_pdf(
            data: *const u8,
            data_len: usize,
            languages_csv: *const u8,
            languages_len: usize,
            enable_ocr: u8,
            max_output_chars: usize,
            on_text: TextCb,
            ctx: *mut c_void,
            out_page_count: *mut u32,
            out_used_ocr: *mut u8,
        ) -> i32;

        fn nv_document_extract_apple_rs_image(
            data: *const u8,
            data_len: usize,
            languages_csv: *const u8,
            languages_len: usize,
            on_text: TextCb,
            ctx: *mut c_void,
        ) -> i32;
    }

    unsafe extern "C" fn collect_utf8_cb(ctx: *mut c_void, ptr: *const u8, len: usize) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` points to a stack-local `String` owned by `extract_pdf` or `ocr_image`.
        let out = unsafe { &mut *(ctx as *mut String) };
        if len == 0 || ptr.is_null() {
            out.clear();
            return;
        }
        // SAFETY: `core.m` guarantees `(ptr, len)` stays valid for the synchronous callback call.
        let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
        out.clear();
        out.push_str(&String::from_utf8_lossy(slice));
    }

    pub const fn is_available() -> bool {
        true
    }

    pub fn extract_pdf(pdf_bytes: &[u8], opts: &ExtractOptions) -> Result<OcrResult, ExtractError> {
        if pdf_bytes.is_empty() {
            return Err(ExtractError::MalformedDocument("empty PDF buffer".into()));
        }
        let langs_csv = opts.ocr_languages.join(",");
        let langs_ptr = if langs_csv.is_empty() {
            core::ptr::null()
        } else {
            langs_csv.as_ptr()
        };
        let mut text = String::new();
        let mut page_count = 0u32;
        let mut used_ocr = 0u8;

        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_document_extract_apple_rs_pdf(
                pdf_bytes.as_ptr(),
                pdf_bytes.len(),
                langs_ptr,
                langs_csv.len(),
                u8::from(opts.enable_ocr),
                opts.max_output_chars,
                collect_utf8_cb,
                (&raw mut text).cast::<c_void>(),
                &raw mut page_count,
                &raw mut used_ocr,
            )
        };

        match rc {
            STATUS_OK => Ok(OcrResult {
                text,
                page_count: Some(page_count),
                used_ocr: used_ocr != 0,
                warnings: Vec::new(),
            }),
            STATUS_MALFORMED => Err(ExtractError::MalformedDocument(
                "PDFKit could not open PDF document".into(),
            )),
            STATUS_UNSUPPORTED => Err(ExtractError::UnsupportedFormat(
                "Apple PDFKit/Vision OCR unsupported on this OS version".into(),
            )),
            STATUS_INVALID_ARG => Err(ExtractError::InvalidArgument(
                "invalid PDF extraction arguments".into(),
            )),
            other => Err(ExtractError::OcrFailed(format!(
                "Apple PDF extraction failed with status {other}"
            ))),
        }
    }

    pub fn ocr_image(image_bytes: &[u8], opts: &ExtractOptions) -> Result<OcrResult, ExtractError> {
        if image_bytes.is_empty() {
            return Err(ExtractError::MalformedDocument("empty image buffer".into()));
        }
        let langs_csv = opts.ocr_languages.join(",");
        let langs_ptr = if langs_csv.is_empty() {
            core::ptr::null()
        } else {
            langs_csv.as_ptr()
        };
        let mut text = String::new();

        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_document_extract_apple_rs_image(
                image_bytes.as_ptr(),
                image_bytes.len(),
                langs_ptr,
                langs_csv.len(),
                collect_utf8_cb,
                (&raw mut text).cast::<c_void>(),
            )
        };

        match rc {
            STATUS_OK => Ok(OcrResult {
                text,
                page_count: None,
                used_ocr: true,
                warnings: Vec::new(),
            }),
            STATUS_MALFORMED => Err(ExtractError::MalformedDocument(
                "ImageIO could not decode image buffer".into(),
            )),
            STATUS_UNSUPPORTED => Err(ExtractError::UnsupportedFormat(
                "Apple Vision OCR unsupported on this OS version".into(),
            )),
            STATUS_INVALID_ARG => Err(ExtractError::InvalidArgument(
                "invalid image OCR arguments".into(),
            )),
            other => Err(ExtractError::OcrFailed(format!(
                "Apple Vision image OCR failed with status {other}"
            ))),
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod platform {
    use crate::error::ExtractError;
    use crate::ocr::OcrResult;
    use crate::ExtractOptions;

    pub const fn is_available() -> bool {
        false
    }

    pub fn extract_pdf(
        _pdf_bytes: &[u8],
        _opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        Err(ExtractError::UnsupportedFormat(
            "native OS PDF/Vision OCR is only implemented on macOS and iOS".into(),
        ))
    }

    pub fn ocr_image(
        _image_bytes: &[u8],
        _opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        Err(ExtractError::UnsupportedFormat(
            "native OS image OCR is only implemented on macOS and iOS".into(),
        ))
    }
}
