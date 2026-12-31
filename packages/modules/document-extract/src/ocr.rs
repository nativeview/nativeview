//! Pluggable OCR backend trait and deterministic in-memory / no-op implementations.

use std::sync::Mutex;

use crate::error::ExtractError;
use crate::ExtractOptions;

/// Result returned by a [`DocumentOcrBackend`] implementation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OcrResult {
    /// Recognized or extracted UTF-8 text.
    pub text: String,
    /// Number of pages if the input was a multi-page document (e.g. PDF).
    pub page_count: Option<u32>,
    /// `true` if raster OCR was performed on at least one page/image.
    pub used_ocr: bool,
    /// Non-fatal diagnostics produced during extraction or OCR.
    pub warnings: Vec<String>,
}

/// Pluggable backend for OS-native PDF text/OCR extraction and raster image OCR.
pub trait DocumentOcrBackend: Send + Sync {
    /// Returns `true` when this backend can perform native PDF/image OCR on the current host.
    fn is_available(&self) -> bool;

    /// Runs OCR on a PDF buffer (rasterizing pages that have no readable embedded text).
    /// Returning `Err(ExtractError::UnsupportedFormat(_))` indicates PDF OCR is unavailable.
    fn extract_pdf(
        &self,
        pdf_bytes: &[u8],
        opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError>;

    /// Runs OCR on specific 0-based PDF pages (`page_indices`) that lacked readable embedded
    /// text (for example scanned image pages or fonts without Unicode mappings). Returns
    /// `(page_index, recognized_text)` pairs.
    ///
    /// The default implementation delegates to [`Self::extract_pdf`] and assigns its text to the
    /// first requested page index so custom backends that only override `extract_pdf` continue to
    /// work without boilerplate.
    fn ocr_pdf_pages(
        &self,
        pdf_bytes: &[u8],
        page_indices: &[u32],
        opts: &ExtractOptions,
    ) -> Result<Vec<(u32, String)>, ExtractError> {
        let Some(&first) = page_indices.first() else {
            return Ok(Vec::new());
        };
        let res = self.extract_pdf(pdf_bytes, opts)?;
        if res.text.trim().is_empty() {
            Ok(Vec::new())
        } else {
            Ok(vec![(first, res.text)])
        }
    }

    /// Runs OCR on a raster image buffer (PNG, JPEG, TIFF, HEIC, BMP, WebP).
    fn ocr_image(
        &self,
        image_bytes: &[u8],
        opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError>;
}

/// No-op OCR backend for headless, non-native, or `wasm32` environments.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopOcrBackend;

impl NoopOcrBackend {
    /// Creates a new [`NoopOcrBackend`].
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl DocumentOcrBackend for NoopOcrBackend {
    fn is_available(&self) -> bool {
        false
    }

    fn extract_pdf(
        &self,
        _pdf_bytes: &[u8],
        _opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        Err(ExtractError::UnsupportedFormat(
            "native PDF OCR backend is not enabled".into(),
        ))
    }

    fn ocr_image(
        &self,
        _image_bytes: &[u8],
        _opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        Err(ExtractError::UnsupportedFormat(
            "image OCR requires an OCR backend (enable feature `native` on macOS/iOS or supply a custom DocumentOcrBackend)".into(),
        ))
    }
}

struct MemoryOcrState {
    pdf_result: Option<Result<OcrResult, String>>,
    image_result: Result<OcrResult, String>,
    pdf_calls: usize,
    image_calls: usize,
    last_languages: Vec<String>,
}

/// Deterministic in-memory [`DocumentOcrBackend`] for unit and integration tests.
pub struct MemoryOcrBackend {
    state: Mutex<MemoryOcrState>,
}

impl Default for MemoryOcrBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryOcrBackend {
    /// Creates a [`MemoryOcrBackend`] with default canned OCR responses.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryOcrState {
                pdf_result: None,
                image_result: Ok(OcrResult {
                    text: String::new(),
                    page_count: None,
                    used_ocr: true,
                    warnings: Vec::new(),
                }),
                pdf_calls: 0,
                image_calls: 0,
                last_languages: Vec::new(),
            }),
        }
    }

    /// Configures the deterministic result returned by [`DocumentOcrBackend::extract_pdf`].
    pub fn set_pdf_result(&self, result: Result<OcrResult, String>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.pdf_result = Some(result);
    }

    /// Configures the deterministic result returned by [`DocumentOcrBackend::ocr_image`].
    pub fn set_image_result(&self, result: Result<OcrResult, String>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.image_result = result;
    }

    /// Number of times `extract_pdf` was invoked.
    #[must_use]
    pub fn pdf_calls(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pdf_calls
    }

    /// Number of times `ocr_image` was invoked.
    #[must_use]
    pub fn image_calls(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .image_calls
    }

    /// Snapshot of `opts.ocr_languages` recorded on the most recent call.
    #[must_use]
    pub fn last_languages(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_languages
            .clone()
    }
}

impl DocumentOcrBackend for MemoryOcrBackend {
    fn is_available(&self) -> bool {
        true
    }

    fn extract_pdf(
        &self,
        _pdf_bytes: &[u8],
        opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.pdf_calls += 1;
        st.last_languages = opts.ocr_languages.clone();
        match &st.pdf_result {
            Some(Ok(res)) => Ok(res.clone()),
            Some(Err(msg)) => Err(ExtractError::OcrFailed(msg.clone())),
            None => Err(ExtractError::UnsupportedFormat(
                "MemoryOcrBackend has no configured PDF response".into(),
            )),
        }
    }

    fn ocr_image(
        &self,
        _image_bytes: &[u8],
        opts: &ExtractOptions,
    ) -> Result<OcrResult, ExtractError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.image_calls += 1;
        st.last_languages = opts.ocr_languages.clone();
        match &st.image_result {
            Ok(res) => Ok(res.clone()),
            Err(msg) => Err(ExtractError::OcrFailed(msg.clone())),
        }
    }
}
