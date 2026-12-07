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
#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
mod apple;
#[cfg(all(feature = "native", target_os = "windows"))]
mod windows;
#[cfg(feature = "native")]
pub mod native;

use std::sync::Mutex;

pub use contract::{
    has_non_empty_text, payload_has_format, validate_clipboard_text, validate_rich_payload,
    ClipboardRules,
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
}

impl<B: ClipboardBackend> ClipboardAsyncBackend for FallbackClipboard<B> {}

impl ServiceSlot for ClipboardService {
    const SLOT: ServiceSlotId = SLOT_CLIPBOARD;
}

/// Deterministic in-memory [`ClipboardBackend`] for tests and headless environments.
#[derive(Debug, Default)]
pub struct MemoryClipboard {
    payload: Mutex<Option<RichClipboardPayload>>,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> Option<String> {
        self.payload
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|p| p.plain_text.clone())
    }

    pub fn set_text(&self, text: Option<String>) {
        *self.payload.lock().unwrap_or_else(|e| e.into_inner()) = text.map(|t| RichClipboardPayload {
            plain_text: Some(t),
            html: None,
            rtf: None,
        });
    }

    pub fn rich(&self) -> Option<RichClipboardPayload> {
        self.payload.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_rich(&self, payload: Option<RichClipboardPayload>) {
        *self.payload.lock().unwrap_or_else(|e| e.into_inner()) = payload;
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
        Ok(has_non_empty_text(
            self.payload
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .and_then(|p| p.plain_text.as_deref()),
        ))
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        *self.payload.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }

    fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus> {
        Ok(self.rich())
    }

    fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus> {
        validate_rich_payload(&payload).map_err(NvModStatus::from)?;
        *self.payload.lock().unwrap_or_else(|e| e.into_inner()) = Some(payload);
        Ok(())
    }

    fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus> {
        let guard = self.payload.lock().unwrap_or_else(|e| e.into_inner());
        Ok(payload_has_format(guard.as_ref(), format))
    }
}

impl ClipboardAsyncBackend for MemoryClipboard {}

