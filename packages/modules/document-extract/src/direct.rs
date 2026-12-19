//! Stateless Direct-FFI [`DocumentExtractHybrid`](crate::spec::DocumentExtractHybrid)
//! implementation delegating to `nativeview-document-extract`'s bounded extractors and running
//! async jobs off the caller thread on native targets with cooperative cancellation.

use nativeview_abi::NvModStatus;

use crate::error::ExtractError;
use crate::spec::{
    DocumentExtractHybrid, DocumentKind as WireDocumentKind, ExtractOptions as WireExtractOptions,
    ExtractedDocument as WireExtractedDocument,
};

#[inline]
const fn from_wire_kind(kind: WireDocumentKind) -> crate::DocumentKind {
    match kind {
        WireDocumentKind::PlainText => crate::DocumentKind::PlainText,
        WireDocumentKind::Markdown => crate::DocumentKind::Markdown,
        WireDocumentKind::Html => crate::DocumentKind::Html,
        WireDocumentKind::Rtf => crate::DocumentKind::Rtf,
        WireDocumentKind::Pdf => crate::DocumentKind::Pdf,
        WireDocumentKind::Docx => crate::DocumentKind::Docx,
        WireDocumentKind::Image => crate::DocumentKind::Image,
        WireDocumentKind::Unknown => crate::DocumentKind::Unknown,
    }
}

#[inline]
const fn to_wire_kind(kind: crate::DocumentKind) -> WireDocumentKind {
    match kind {
        crate::DocumentKind::PlainText => WireDocumentKind::PlainText,
        crate::DocumentKind::Markdown => WireDocumentKind::Markdown,
        crate::DocumentKind::Html => WireDocumentKind::Html,
        crate::DocumentKind::Rtf => WireDocumentKind::Rtf,
        crate::DocumentKind::Pdf => WireDocumentKind::Pdf,
        crate::DocumentKind::Docx => WireDocumentKind::Docx,
        crate::DocumentKind::Image => WireDocumentKind::Image,
        crate::DocumentKind::Unknown => WireDocumentKind::Unknown,
    }
}

#[inline]
fn from_wire_options(opts: WireExtractOptions) -> crate::ExtractOptions {
    crate::ExtractOptions {
        max_file_bytes: opts.max_file_bytes,
        max_output_chars: opts.max_output_chars as usize,
        ocr_languages: opts.ocr_languages,
        enable_ocr: opts.enable_ocr,
    }
}

/// Converts a crate-root [`crate::ExtractOptions`] into the wire [`WireExtractOptions`] struct.
#[inline]
#[must_use]
pub fn to_wire_options(opts: &crate::ExtractOptions) -> WireExtractOptions {
    WireExtractOptions {
        max_file_bytes: opts.max_file_bytes,
        max_output_chars: u32::try_from(opts.max_output_chars).unwrap_or(u32::MAX),
        ocr_languages: opts.ocr_languages.clone(),
        enable_ocr: opts.enable_ocr,
    }
}

#[inline]
fn to_wire_document(doc: crate::ExtractedDocument) -> WireExtractedDocument {
    WireExtractedDocument {
        name: doc.name,
        kind: to_wire_kind(doc.kind),
        mime: doc.mime,
        text: doc.text,
        page_count: doc.page_count,
        used_ocr: doc.used_ocr,
        truncated: doc.truncated,
        warnings: doc.warnings,
    }
}

/// Maps a rich [`ExtractError`] onto the canonical Direct-FFI [`NvModStatus`] code.
#[inline]
#[must_use]
pub fn extract_error_to_status(err: &ExtractError) -> NvModStatus {
    match err {
        ExtractError::Io(io_err) => match io_err.kind() {
            std::io::ErrorKind::NotFound => NvModStatus::NotFound,
            std::io::ErrorKind::PermissionDenied => NvModStatus::PermissionDenied,
            _ => NvModStatus::IoError,
        },
        ExtractError::FileTooLarge { .. }
        | ExtractError::ZipBomb(_)
        | ExtractError::InvalidArgument(_) => NvModStatus::InvalidArg,
        ExtractError::UnsupportedFormat(_) => NvModStatus::Unsupported,
        ExtractError::MalformedArchive(_) | ExtractError::MalformedDocument(_) => NvModStatus::Codec,
        ExtractError::OcrFailed(_) => NvModStatus::InternalError,
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod async_jobs {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    static INFLIGHT: OnceLock<Mutex<HashMap<u64, Arc<AtomicBool>>>> = OnceLock::new();

    fn table() -> &'static Mutex<HashMap<u64, Arc<AtomicBool>>> {
        INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn register(request_id: u64) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        let mut map = table().lock().unwrap_or_else(|e| e.into_inner());
        map.insert(request_id, Arc::clone(&flag));
        flag
    }

    pub fn finish(request_id: u64) {
        let mut map = table().lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&request_id);
    }

    pub fn cancel(request_id: u64) {
        let flag = {
            let map = table().lock().unwrap_or_else(|e| e.into_inner());
            map.get(&request_id).cloned()
        };
        if let Some(f) = flag {
            f.store(true, Ordering::Release);
        }
    }
}

/// Zero-sized stateless Direct-FFI engine implementing [`DocumentExtractHybrid`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DirectDocumentExtractEngine;

impl DocumentExtractHybrid for DirectDocumentExtractEngine {
    #[inline]
    fn detect_kind(name: &str, bytes: &[u8]) -> WireDocumentKind {
        to_wire_kind(crate::detect_kind(name, bytes))
    }

    #[inline]
    fn detect_mime(kind: WireDocumentKind, name: &str, bytes: &[u8]) -> String {
        crate::detect_mime(from_wire_kind(kind), name, bytes).to_owned()
    }

    fn extract_bytes(
        name: &str,
        bytes: &[u8],
        opts: WireExtractOptions,
    ) -> Result<WireExtractedDocument, NvModStatus> {
        let rust_opts = from_wire_options(opts);
        crate::extract_bytes(name, bytes, &rust_opts)
            .map(to_wire_document)
            .map_err(|e| extract_error_to_status(&e))
    }

    fn extract_bytes_async(
        request_id: u64,
        name: &str,
        bytes: &[u8],
        opts: WireExtractOptions,
        on_done: impl FnOnce(Result<WireExtractedDocument, NvModStatus>) + Send + 'static,
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = request_id;
            on_done(Self::extract_bytes(name, bytes, opts));
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::sync::atomic::Ordering;
            use std::sync::{Arc, Mutex};
            let owned_name = name.to_owned();
            let owned_bytes = bytes.to_vec();
            let rust_opts = from_wire_options(opts);
            let cancel_flag = async_jobs::register(request_id);
            let done_slot = Arc::new(Mutex::new(Some(on_done)));
            let done_worker = Arc::clone(&done_slot);
            let spawn_res = std::thread::Builder::new()
                .name("nv-doc-extract".into())
                .spawn(move || {
                    let result = if cancel_flag.load(Ordering::Acquire) {
                        Err(NvModStatus::Cancelled)
                    } else {
                        let out = crate::extract_bytes(&owned_name, &owned_bytes, &rust_opts)
                            .map(to_wire_document)
                            .map_err(|e| extract_error_to_status(&e));
                        if cancel_flag.load(Ordering::Acquire) {
                            Err(NvModStatus::Cancelled)
                        } else {
                            out
                        }
                    };
                    async_jobs::finish(request_id);
                    if let Some(cb) = done_worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        cb(result);
                    }
                });
            if spawn_res.is_err() {
                async_jobs::finish(request_id);
                if let Some(cb) = done_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    cb(Err(NvModStatus::InternalError));
                }
            }
        }
    }

    fn extract_bytes_async_cancel(request_id: u64) {
        #[cfg(not(target_arch = "wasm32"))]
        async_jobs::cancel(request_id);
        #[cfg(target_arch = "wasm32")]
        let _ = request_id;
    }

    fn extract_file_async(
        request_id: u64,
        path: &str,
        opts: WireExtractOptions,
        on_done: impl FnOnce(Result<WireExtractedDocument, NvModStatus>) + Send + 'static,
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (request_id, path, opts);
            on_done(Err(NvModStatus::Unsupported));
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::sync::atomic::Ordering;
            use std::sync::{Arc, Mutex};
            let owned_path = path.to_owned();
            let rust_opts = from_wire_options(opts);
            let cancel_flag = async_jobs::register(request_id);
            let done_slot = Arc::new(Mutex::new(Some(on_done)));
            let done_worker = Arc::clone(&done_slot);
            let spawn_res = std::thread::Builder::new()
                .name("nv-doc-extract-file".into())
                .spawn(move || {
                    let result = if cancel_flag.load(Ordering::Acquire) {
                        Err(NvModStatus::Cancelled)
                    } else {
                        let out = crate::extract_file(&owned_path, &rust_opts)
                            .map(to_wire_document)
                            .map_err(|e| extract_error_to_status(&e));
                        if cancel_flag.load(Ordering::Acquire) {
                            Err(NvModStatus::Cancelled)
                        } else {
                            out
                        }
                    };
                    async_jobs::finish(request_id);
                    if let Some(cb) = done_worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        cb(result);
                    }
                });
            if spawn_res.is_err() {
                async_jobs::finish(request_id);
                if let Some(cb) = done_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    cb(Err(NvModStatus::InternalError));
                }
            }
        }
    }

    fn extract_file_async_cancel(request_id: u64) {
        #[cfg(not(target_arch = "wasm32"))]
        async_jobs::cancel(request_id);
        #[cfg(target_arch = "wasm32")]
        let _ = request_id;
    }
}
