//! Clipboard capability (`NV_MOD_CLIPBOARD_SERVICE_ID`) backed by `src/spec.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nativeview_host_services::ServiceSlots) dispatch
//! (`SLOT_CLIPBOARD`), wire-free Direct-First C-ABI ops ([`NvModClipboardHostOps`] /
//! [`DirectClipboardClient`]), and generated `ByteTransport` remote forwarding (`spec::wire`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod cf_html;
pub mod contract;
pub mod spec;
mod linux;
pub use linux::proto as linux_proto;
pub use linux::uri_list as linux_uri_list;
#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
mod apple;
#[cfg(all(feature = "native", target_os = "windows"))]
mod windows;
#[cfg(feature = "native")]
pub mod native;

use std::sync::Mutex;

pub use contract::{
    has_non_empty_text, payload_has_format, validate_clipboard_files, validate_clipboard_png,
    validate_clipboard_text, validate_rich_payload, ClipboardRules, MAX_FILE_LIST_COUNT,
    MAX_IMAGE_PNG_BYTES, PNG_SIGNATURE,
};
pub use spec::{
    box_clipboard_host_ops, ClipboardAsyncBackend, ClipboardBackend, ClipboardContract,
    ClipboardFormat, ClipboardProvider, ClipboardService, DirectClipboardClient,
    NvModClipboardHostOps, RichClipboardPayload, NV_MOD_CLIPBOARD_SCHEMA_HASH,
    NV_MOD_CLIPBOARD_SERVICE_ID,
};
use nativeview_abi::NvModStatus;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_CLIPBOARD};

#[cfg(feature = "native")]
pub use native::{NativeClipboard, NativeDisplayGuard, NativeDisplayHandle};

pub const METHOD_READ_TEXT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_TEXT;
pub const METHOD_READ_TEXT_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_TEXT_ASYNC;
pub const METHOD_WRITE_TEXT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT;
pub const METHOD_WRITE_TEXT_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT_ASYNC;
pub const METHOD_HAS_TEXT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_HAS_TEXT;
pub const METHOD_CLEAR: u32 = spec::NV_MOD_CLIPBOARD_METHOD_CLEAR;
pub const METHOD_READ_RICH: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_RICH;
pub const METHOD_WRITE_RICH: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_RICH;
pub const METHOD_HAS_FORMAT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_HAS_FORMAT;
pub const METHOD_READ_RICH_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_RICH_ASYNC;
pub const METHOD_WRITE_RICH_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_RICH_ASYNC;
pub const METHOD_READ_IMAGE_PNG: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_IMAGE_PNG;
pub const METHOD_WRITE_IMAGE_PNG: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_IMAGE_PNG;
pub const METHOD_READ_IMAGE_PNG_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_IMAGE_PNG_ASYNC;
pub const METHOD_WRITE_IMAGE_PNG_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_IMAGE_PNG_ASYNC;
pub const METHOD_READ_FILES: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_FILES;
pub const METHOD_WRITE_FILES: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_FILES;
pub const METHOD_READ_FILES_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_FILES_ASYNC;
pub const METHOD_WRITE_FILES_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_FILES_ASYNC;

/// Wraps a [`ClipboardBackend`] with an in-process [`MemoryClipboard`] fallback whenever the
/// underlying OS backend reports [`NvModStatus::Unsupported`].
#[derive(Debug)]
pub struct FallbackClipboard<B> {
    backend: B,
    fallback: MemoryClipboard,
}

impl<B> FallbackClipboard<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            fallback: MemoryClipboard::new(),
        }
    }
}

impl<B: ClipboardBackend> ClipboardBackend for FallbackClipboard<B> {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        match self.backend.read_text() {
            Err(NvModStatus::Unsupported) => self.fallback.read_text(),
            other => other,
        }
    }

    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        match self.backend.write_text(text) {
            Ok(()) => {
                let _ = self.fallback.clear();
                Ok(())
            }
            Err(NvModStatus::Unsupported) => self.fallback.write_text(text),
            other => other,
        }
    }

    fn has_text(&self) -> Result<bool, NvModStatus> {
        match self.backend.has_text() {
            Err(NvModStatus::Unsupported) => self.fallback.has_text(),
            other => other,
        }
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        match self.backend.clear() {
            Ok(()) => {
                let _ = self.fallback.clear();
                Ok(())
            }
            Err(NvModStatus::Unsupported) => self.fallback.clear(),
            other => other,
        }
    }

    fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus> {
        match self.backend.read_rich() {
            Err(NvModStatus::Unsupported) => self.fallback.read_rich(),
            other => other,
        }
    }

    fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus> {
        match self.backend.write_rich(payload.clone()) {
            Ok(()) => {
                let _ = self.fallback.clear();
                Ok(())
            }
            Err(NvModStatus::Unsupported) => self.fallback.write_rich(payload),
            other => other,
        }
    }

    fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus> {
        match self.backend.has_format(format) {
            Err(NvModStatus::Unsupported) => self.fallback.has_format(format),
            other => other,
        }
    }

    fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
        match self.backend.read_image_png() {
            Err(NvModStatus::Unsupported) => self.fallback.read_image_png(),
            other => other,
        }
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), NvModStatus> {
        match self.backend.write_image_png(png) {
            Ok(()) => {
                let _ = self.fallback.clear();
                Ok(())
            }
            Err(NvModStatus::Unsupported) => self.fallback.write_image_png(png),
            other => other,
        }
    }

    fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
        match self.backend.read_files() {
            Err(NvModStatus::Unsupported) => self.fallback.read_files(),
            other => other,
        }
    }

    fn write_files(&self, paths: Vec<String>) -> Result<(), NvModStatus> {
        match self.backend.write_files(paths.clone()) {
            Ok(()) => {
                let _ = self.fallback.clear();
                Ok(())
            }
            Err(NvModStatus::Unsupported) => self.fallback.write_files(paths),
            other => other,
        }
    }
}

impl<B: ClipboardBackend> ClipboardAsyncBackend for FallbackClipboard<B> {}

impl ServiceSlot for ClipboardService {
    const SLOT: ServiceSlotId = SLOT_CLIPBOARD;
}

#[derive(Debug, Default, Clone)]
enum MemoryClipboardState {
    #[default]
    Empty,
    Rich(RichClipboardPayload),
    ImagePng(Vec<u8>),
    FileList(Vec<String>),
}

/// Deterministic in-memory [`ClipboardBackend`] for tests and headless environments.
#[derive(Debug, Default)]
pub struct MemoryClipboard {
    state: Mutex<MemoryClipboardState>,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> Option<String> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::Rich(p) => p.plain_text.clone(),
            _ => None,
        }
    }

    pub fn set_text(&self, text: Option<String>) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = match text {
            Some(t) => MemoryClipboardState::Rich(RichClipboardPayload {
                plain_text: Some(t),
                html: None,
                rtf: None,
            }),
            None => MemoryClipboardState::Empty,
        };
    }

    pub fn rich(&self) -> Option<RichClipboardPayload> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::Rich(p) => Some(p.clone()),
            _ => None,
        }
    }

    pub fn set_rich(&self, payload: Option<RichClipboardPayload>) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = match payload {
            Some(p) => MemoryClipboardState::Rich(p),
            None => MemoryClipboardState::Empty,
        };
    }

    pub fn image_png(&self) -> Option<Vec<u8>> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::ImagePng(b) => Some(b.clone()),
            _ => None,
        }
    }

    pub fn files(&self) -> Option<Vec<String>> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::FileList(f) => Some(f.clone()),
            _ => None,
        }
    }
}

impl ClipboardBackend for MemoryClipboard {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        Ok(self.text())
    }

    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        self.set_text(Some(text.to_owned()));
        Ok(())
    }

    fn has_text(&self) -> Result<bool, NvModStatus> {
        Ok(match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::Rich(p) => has_non_empty_text(p.plain_text.as_deref()),
            _ => false,
        })
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = MemoryClipboardState::Empty;
        Ok(())
    }

    fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus> {
        Ok(self.rich())
    }

    fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus> {
        validate_rich_payload(&payload).map_err(NvModStatus::from)?;
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = MemoryClipboardState::Rich(payload);
        Ok(())
    }

    fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus> {
        Ok(match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::Empty => false,
            MemoryClipboardState::Rich(p) => payload_has_format(Some(p), format),
            MemoryClipboardState::ImagePng(b) => format == ClipboardFormat::ImagePng && !b.is_empty(),
            MemoryClipboardState::FileList(f) => format == ClipboardFormat::FileList && !f.is_empty(),
        })
    }

    fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
        Ok(self.image_png())
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), NvModStatus> {
        validate_clipboard_png(png).map_err(NvModStatus::from)?;
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) =
            MemoryClipboardState::ImagePng(png.to_vec());
        Ok(())
    }

    fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
        Ok(self.files())
    }

    fn write_files(&self, paths: Vec<String>) -> Result<(), NvModStatus> {
        validate_clipboard_files(&paths).map_err(NvModStatus::from)?;
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) =
            MemoryClipboardState::FileList(paths);
        Ok(())
    }
}

impl ClipboardAsyncBackend for MemoryClipboard {}

