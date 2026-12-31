//! Native OS OCR backend (`feature = "native"`).
//!
//! - Apple (`macos` / `ios`): delegates to `apple/Sources/NativeViewDocumentExtractAppleCore/core.m`
//!   which rasterizes requested PDF pages via PDFKit/CoreGraphics and runs Apple `Vision`
//!   (`VNRecognizeTextRequest`) on scanned or unreadable pages and raster images. Embedded PDF
//!   text is always extracted by the cross-platform Rust PDF reader, never by PDFKit.
//! - Other targets (Linux, Windows, `wasm32`): reports `UnsupportedFormat`.

use crate::ExtractOptions;
use crate::error::ExtractError;
use crate::ocr::{DocumentOcrBackend, OcrResult};

/// OS-native [`DocumentOcrBackend`] (Apple `Vision` OCR on macOS/iOS).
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

    fn ocr_pdf_pages(
        &self,
        pdf_bytes: &[u8],
        page_indices: &[u32],
        opts: &ExtractOptions,
    ) -> Result<Vec<(u32, String)>, ExtractError> {
        platform::ocr_pdf_pages(pdf_bytes, page_indices, opts)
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

    use crate::ExtractOptions;
    use crate::error::ExtractError;
    use crate::ocr::OcrResult;

    const STATUS_OK: i32 = 0;
    const STATUS_UNSUPPORTED: i32 = -2;
    const STATUS_INVALID_ARG: i32 = -4;
    const STATUS_MALFORMED: i32 = -5;

    type TextCb = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);
    type PageTextCb =
        unsafe extern "C" fn(ctx: *mut c_void, page_index: u32, ptr: *const u8, len: usize);

    unsafe extern "C" {
        fn nv_document_extract_apple_rs_pdf_ocr(
            data: *const u8,
            data_len: usize,
            page_indices: *const u32,
            page_indices_len: usize,
            languages_csv: *const u8,
            languages_len: usize,
            max_output_chars: usize,
            on_page_text: PageTextCb,
            ctx: *mut c_void,
            out_page_count: *mut u32,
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
        // SAFETY: `ctx` points to a stack-local `String` owned by `ocr_image`.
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

    unsafe extern "C" fn collect_page_utf8_cb(
        ctx: *mut c_void,
        page_index: u32,
        ptr: *const u8,
        len: usize,
    ) {
        if ctx.is_null() || len == 0 || ptr.is_null() {
            return;
        }
        // SAFETY: `ctx` points to a stack-local `Vec<(u32, String)>` owned by `run_pdf_ocr`.
        let out = unsafe { &mut *(ctx as *mut Vec<(u32, String)>) };
        // SAFETY: `core.m` guarantees `(ptr, len)` stays valid for the synchronous callback call.
        let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
        let text = String::from_utf8_lossy(slice).into_owned();
        if !text.trim().is_empty() {
            out.push((page_index, text));
        }
    }

    pub const fn is_available() -> bool {
        true
    }

    fn run_pdf_ocr(
        pdf_bytes: &[u8],
        page_indices: &[u32],
        opts: &ExtractOptions,
    ) -> Result<(Vec<(u32, String)>, u32), ExtractError> {
        if pdf_bytes.is_empty() {
            return Err(ExtractError::MalformedDocument("empty PDF buffer".into()));
        }
        let langs_csv = opts.ocr_languages.join(",");
        let langs_ptr = if langs_csv.is_empty() {
            core::ptr::null()
        } else {
            langs_csv.as_ptr()
        };
        let indices_ptr = if page_indices.is_empty() {
            core::ptr::null()
        } else {
            page_indices.as_ptr()
        };
        let mut pages: Vec<(u32, String)> = Vec::new();
        let mut page_count = 0u32;

        // SAFETY: All slices and stack locals stay valid for the synchronous FFI call.
        let rc = unsafe {
            nv_document_extract_apple_rs_pdf_ocr(
                pdf_bytes.as_ptr(),
                pdf_bytes.len(),
                indices_ptr,
                page_indices.len(),
                langs_ptr,
                langs_csv.len(),
                opts.max_output_chars,
                collect_page_utf8_cb,
                (&raw mut pages).cast::<c_void>(),
                &raw mut page_count,
            )
        };

        match rc {
            STATUS_OK => Ok((pages, page_count)),
            STATUS_MALFORMED => Err(ExtractError::MalformedDocument(
                "PDFKit could not open PDF document for OCR".into(),
            )),
            STATUS_UNSUPPORTED => Err(ExtractError::UnsupportedFormat(
                "Apple Vision OCR unsupported on this OS version".into(),
            )),
            STATUS_INVALID_ARG => Err(ExtractError::InvalidArgument(
                "invalid PDF OCR arguments".into(),
            )),
            other => Err(ExtractError::OcrFailed(format!(
                "Apple PDF OCR failed with status {other}"
            ))),
        }
    }

    pub fn ocr_pdf_pages(
        pdf_bytes: &[u8],
        page_indices: &[u32],
        opts: &ExtractOptions,
    ) -> Result<Vec<(u32, String)>, ExtractError> {
        if page_indices.is_empty() {
            return Ok(Vec::new());
        }
        let (pages, _) = run_pdf_ocr(pdf_bytes, page_indices, opts)?;
        Ok(pages)
    }

    pub fn extract_pdf(pdf_bytes: &[u8], opts: &ExtractOptions) -> Result<OcrResult, ExtractError> {
        if !opts.enable_ocr {
            return Err(ExtractError::UnsupportedFormat(
                "Apple native backend performs raster OCR only; embedded PDF text uses the Rust reader"
                    .into(),
            ));
        }
        let (pages, page_count) = run_pdf_ocr(pdf_bytes, &[], opts)?;
        let used_ocr = !pages.is_empty();
        let text = pages
            .into_iter()
            .map(|(_, t)| t)
            .collect::<Vec<_>>()
            .join("\n\n");
        Ok(OcrResult {
            text,
            page_count: Some(page_count),
            used_ocr,
            warnings: Vec::new(),
        })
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
    use crate::ExtractOptions;
    use crate::error::ExtractError;
    use crate::ocr::OcrResult;

    pub const fn is_available() -> bool {
        false
    }

    pub fn ocr_pdf_pages(
        _pdf_bytes: &[u8],
        _page_indices: &[u32],
        _opts: &ExtractOptions,
    ) -> Result<Vec<(u32, String)>, ExtractError> {
        Err(ExtractError::UnsupportedFormat(
            "native OS Vision OCR is only implemented on macOS and iOS".into(),
        ))
    }

    pub fn extract_pdf(
        _pdf_bytes: &[u8],
        _opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        Err(ExtractError::UnsupportedFormat(
            "native OS Vision OCR is only implemented on macOS and iOS".into(),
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
