//! Clipboard capability (`NVE_MOD_CLIPBOARD_SERVICE_ID`) backed by `spec/clipboard.nve.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch
//! (`SLOT_CLIPBOARD`), wire-free Direct-First C-ABI ops ([`NveModClipboardHostOps`] /
//! [`DirectClipboardClient`]), and generated `ByteTransport` remote forwarding (`generated::wire`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod contract;
pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/clipboard_hybrid.generated.rs"));
}
#[cfg(target_os = "linux")]
mod linux;
pub mod linux_proto;
#[cfg(target_os = "linux")]
mod linux_wayland;
#[cfg(target_os = "linux")]
mod linux_x11;
pub mod native;

use std::sync::{Arc, Mutex};

pub use contract::{has_non_empty_text, validate_clipboard_text};
pub use generated::{
    box_clipboard_host_ops, ClipboardAsyncBackend, DirectClipboardClient, NveModClipboardHostOps,
    NVE_MOD_CLIPBOARD_SCHEMA_HASH, NVE_MOD_CLIPBOARD_SERVICE_ID,
};
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_CLIPBOARD};

pub use native::{NativeClipboard, NativeDisplayGuard, NativeDisplayHandle};

pub const METHOD_READ_TEXT: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_READ_TEXT;
pub const METHOD_READ_TEXT_ASYNC: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_READ_TEXT_ASYNC;
pub const METHOD_WRITE_TEXT: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_WRITE_TEXT;
pub const METHOD_WRITE_TEXT_ASYNC: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_WRITE_TEXT_ASYNC;
pub const METHOD_HAS_TEXT: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_HAS_TEXT;
pub const METHOD_CLEAR: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_CLEAR;

/// Direct zero-serialization in-process backend trait for clipboard operations.
pub trait ClipboardBackend: Send + Sync {
    fn read_text(&self) -> Result<Option<String>, ServiceError>;
    fn write_text(&self, text: &str) -> Result<(), ServiceError>;
    fn has_text(&self) -> Result<bool, ServiceError>;
    fn clear(&self) -> Result<(), ServiceError>;
}

impl<T: ClipboardBackend + ?Sized> ClipboardBackend for Arc<T> {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        (**self).read_text()
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        (**self).write_text(text)
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        (**self).has_text()
    }

    fn clear(&self) -> Result<(), ServiceError> {
        (**self).clear()
    }
}

/// Wraps a [`ClipboardBackend`] with an in-process [`MemoryClipboard`] fallback whenever the
/// underlying OS backend returns [`ServiceError::Unsupported`].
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
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        match self.backend.read_text() {
            Err(ServiceError::Unsupported) => self.fallback.read_text(),
            other => other,
        }
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        match self.backend.write_text(text) {
            Err(ServiceError::Unsupported) => self.fallback.write_text(text),
            other => other,
        }
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        match self.backend.has_text() {
            Err(ServiceError::Unsupported) => self.fallback.has_text(),
            other => other,
        }
    }

    fn clear(&self) -> Result<(), ServiceError> {
        match self.backend.clear() {
            Err(ServiceError::Unsupported) => self.fallback.clear(),
            other => other,
        }
    }
}

impl ServiceSlot for dyn ClipboardBackend {
    const SLOT: ServiceSlotId = SLOT_CLIPBOARD;
}

struct OwnedBackendAdapter<B: ClipboardBackend + ?Sized>(Arc<B>);

impl<B: ClipboardBackend + ?Sized> generated::ClipboardBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn read_text(&self) -> Result<Option<String>, NveModStatus> {
        self.0.read_text().map_err(NveModStatus::from)
    }

    #[inline]
    fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
        self.0.write_text(text).map_err(NveModStatus::from)
    }

    #[inline]
    fn has_text(&self) -> Result<bool, NveModStatus> {
        self.0.has_text().map_err(NveModStatus::from)
    }

    #[inline]
    fn clear(&self) -> Result<(), NveModStatus> {
        self.0.clear().map_err(NveModStatus::from)
    }
}

impl<B: ClipboardBackend + ?Sized> generated::ClipboardAsyncBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn read_text_async(
        &self,
        on_done: Box<dyn FnOnce(Result<Option<String>, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.read_text().map_err(NveModStatus::from));
        None
    }

    #[inline]
    fn write_text_async(
        &self,
        text: &str,
        on_done: Box<dyn FnOnce(Result<(), NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.write_text(text).map_err(NveModStatus::from));
        None
    }
}

/// Boxes any synchronous [`ClipboardBackend`] into a Direct-First C-ABI
/// [`NveModClipboardHostOps`] table (`read_text_async` and `write_text_async` complete inline with
/// zero thread spawn).
pub fn box_clipboard_backend_host_ops<B: ClipboardBackend + ?Sized + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModClipboardHostOps> {
    box_clipboard_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

/// Deterministic in-memory [`ClipboardBackend`] for tests and headless environments.
#[derive(Debug, Default)]
pub struct MemoryClipboard {
    text: Mutex<Option<String>>,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> Option<String> {
        self.text.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_text(&self, text: Option<String>) {
        *self.text.lock().unwrap_or_else(|e| e.into_inner()) = text;
    }
}

impl ClipboardBackend for MemoryClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        Ok(self.text.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        let valid = validate_clipboard_text(text)?;
        *self.text.lock().unwrap_or_else(|e| e.into_inner()) = Some(valid.to_owned());
        Ok(())
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        Ok(has_non_empty_text(
            self.text
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_deref(),
        ))
    }

    fn clear(&self) -> Result<(), ServiceError> {
        *self.text.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

