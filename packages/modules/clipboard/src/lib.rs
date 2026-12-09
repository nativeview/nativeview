//! Cross-platform clipboard capability module for **Native View Engine**.
//!
//! `nativeview-clipboard` provides a single-source clipboard contract (`NV_MOD_CLIPBOARD_SERVICE_ID`)
//! supporting plain UTF-8 text, rich multi-format text (HTML + RTF + plain text), PNG images, and
//! file-path lists across macOS (`NSPasteboard`), iOS (`UIPasteboard`), Windows (`CF_UNICODETEXT` /
//! `HTML Format` / `Rich Text Format`), Linux (native Wayland `wl_data_device_manager` and X11
//! ICCCM/`INCR`), Android, and Web.
//!
//! Every write is validated once in Rust by [`ClipboardRules`] (embedded NUL rejection, PNG
//! signature and 64 MiB cap, file-list bounds) before reaching any OS leaf or in-process backend.
//! Dispatch runs lock-free in-process via [`ServiceSlots`](nativeview_host_services::ServiceSlots)
//! (`SLOT_CLIPBOARD`), wire-free over C ABI via [`NvModClipboardHostOps`] /
//! [`DirectClipboardClient`], or remotely over generated `spec::wire` codecs.
//!
//! ![Native View Engine Platform Host Module](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Use [`MemoryClipboard`] for deterministic in-process or headless testing, or wrap any OS
//! backend in [`FallbackClipboard`] so unsupported environments degrade gracefully:
//!
//! ```rust
//! use nativeview_clipboard::{
//!     ClipboardBackend, ClipboardFormat, MemoryClipboard, RichClipboardPayload,
//! };
//!
//! let clipboard = MemoryClipboard::new();
//! clipboard.write_text("Hello, Native View!").unwrap();
//! assert!(clipboard.has_text().unwrap());
//! assert_eq!(clipboard.read_text().unwrap().as_deref(), Some("Hello, Native View!"));
//!
//! // Multi-format rich payloads expose per-format presence queries.
//! clipboard
//!     .write_rich(RichClipboardPayload {
//!         plain_text: Some("Bold".into()),
//!         html: Some("<b>Bold</b>".into()),
//!         rtf: None,
//!     })
//!     .unwrap();
//! assert!(clipboard.has_format(ClipboardFormat::Html).unwrap());
//! assert!(!clipboard.has_format(ClipboardFormat::Rtf).unwrap());
//! ```
//!
//! Validation helpers and Windows `CF_HTML` framing are pure Rust and work on every target:
//!
//! ```rust
//! use nativeview_clipboard::cf_html::{decode_cf_html, encode_cf_html};
//! use nativeview_clipboard::validate_clipboard_text;
//!
//! assert!(validate_clipboard_text("UTF-8 café 🚀").is_ok());
//! assert!(validate_clipboard_text("bad\0nul").is_err());
//!
//! let framed = encode_cf_html("<strong>Hi</strong>").unwrap();
//! assert_eq!(decode_cf_html(framed.as_bytes()).unwrap(), "<strong>Hi</strong>");
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `spec` | Yes | Hybrid C ABI / wire spec types ([`spec`]), validation [`contract`], [`MemoryClipboard`], [`FallbackClipboard`], and portable `CF_HTML` / Linux MIME helpers. |
//! | `native` | No | Opt-in native OS clipboard cores (Apple AppKit/UIKit, Win32, Linux Wayland/X11) and `NativeClipboard` / `NativeDisplayHandle` / `NativeDisplayGuard`. Leave disabled in hot-reloaded app dylibs so only the host process links the OS core. |
//!
//! ## Key Types & Modules
//!
//! - [`ClipboardBackend`] / [`ClipboardAsyncBackend`] — Core sync and async traits implemented by
//!   [`MemoryClipboard`], [`FallbackClipboard`], and (with `native`) `NativeClipboard`.
//! - [`ClipboardService`] / [`DirectClipboardClient`] — `ServiceSlots` and Direct-First C ABI
//!   clients sharing the generated [`spec`] contract.
//! - [`ClipboardRules`] / [`contract`] — Single-source write validators and conformance vectors.
//! - [`cf_html`] — RFC-compliant Windows `CF_HTML` header encoder/decoder.
//! - [`linux_proto`] / [`linux_uri_list`] — Portable Wayland/X11 MIME negotiation, `INCR` chunk
//!   assembly, and `text/uri-list` encoding tested on every OS.
//! - [`spec`] — Generated `#[nativeview_hybrid_spec]` ABI tables, method IDs, and wire codecs.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Windows `CF_HTML` (`HTML Format`) header encoder and fragment extractor.
pub mod cf_html;
/// Shared clipboard validation rules, size caps, and conformance test vectors.
pub mod contract;
/// Generated hybrid C ABI, Direct-First host ops, and wire codec specification.
pub mod spec;
mod linux;
/// Portable Linux Wayland/X11 MIME negotiation, `INCR` chunk assembly, and serial tracking.
pub use linux::proto as linux_proto;
/// Portable `text/uri-list` (RFC 2483) encoder and decoder for clipboard file lists.
pub use linux::uri_list as linux_uri_list;
#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
mod apple;
#[cfg(all(feature = "native", target_os = "windows"))]
mod windows;
/// Native OS clipboard backends (`NSPasteboard` / `UIPasteboard`, Win32, Wayland, X11).
#[cfg(feature = "native")]
pub mod native;

use std::sync::Mutex;

pub use contract::{
    has_non_empty_text, payload_has_format, validate_clipboard_files, validate_clipboard_png,
    validate_clipboard_text, validate_rich_payload, ClipboardRules, CLIPBOARD_MAX_FILE_LIST_COUNT,
    CLIPBOARD_MAX_IMAGE_PNG_BYTES, CLIPBOARD_PNG_SIGNATURE, CLIPBOARD_POLICY, MAX_FILE_LIST_COUNT,
    MAX_IMAGE_PNG_BYTES, PNG_SIGNATURE,
};
pub use spec::{
    box_clipboard_host_ops, ClipboardAsyncBackend, ClipboardBackend, ClipboardContract,
    ClipboardFormat, ClipboardProvider, ClipboardService, DirectClipboardClient,
    NvModClipboardHostOps, RichClipboardPayload, NV_MOD_CLIPBOARD_SCHEMA_HASH,
    NV_MOD_CLIPBOARD_SERVICE_ID,
};
use nativeview_abi::{LocalAsyncTable, NvDirectHostEnv, NvModStatus, NV_DIRECT_ABI_VERSION};
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_CLIPBOARD};

#[cfg(feature = "native")]
pub use native::{NativeClipboard, NativeDisplayGuard, NativeDisplayHandle};

/// Spec method ID for synchronous plain-text clipboard read.
pub const METHOD_READ_TEXT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_TEXT;
/// Spec method ID for asynchronous plain-text clipboard read.
pub const METHOD_READ_TEXT_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_TEXT_ASYNC;
/// Spec method ID for synchronous plain-text clipboard write.
pub const METHOD_WRITE_TEXT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT;
/// Spec method ID for asynchronous plain-text clipboard write.
pub const METHOD_WRITE_TEXT_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT_ASYNC;
/// Spec method ID for checking whether non-empty text is present on the clipboard.
pub const METHOD_HAS_TEXT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_HAS_TEXT;
/// Spec method ID for clearing the clipboard.
pub const METHOD_CLEAR: u32 = spec::NV_MOD_CLIPBOARD_METHOD_CLEAR;
/// Spec method ID for synchronous rich multi-format clipboard read.
pub const METHOD_READ_RICH: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_RICH;
/// Spec method ID for synchronous rich multi-format clipboard write.
pub const METHOD_WRITE_RICH: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_RICH;
/// Spec method ID for checking whether a specific [`ClipboardFormat`] is available.
pub const METHOD_HAS_FORMAT: u32 = spec::NV_MOD_CLIPBOARD_METHOD_HAS_FORMAT;
/// Spec method ID for asynchronous rich multi-format clipboard read.
pub const METHOD_READ_RICH_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_RICH_ASYNC;
/// Spec method ID for asynchronous rich multi-format clipboard write.
pub const METHOD_WRITE_RICH_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_RICH_ASYNC;
/// Spec method ID for synchronous PNG image clipboard read.
pub const METHOD_READ_IMAGE_PNG: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_IMAGE_PNG;
/// Spec method ID for synchronous PNG image clipboard write.
pub const METHOD_WRITE_IMAGE_PNG: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_IMAGE_PNG;
/// Spec method ID for asynchronous PNG image clipboard read.
pub const METHOD_READ_IMAGE_PNG_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_IMAGE_PNG_ASYNC;
/// Spec method ID for asynchronous PNG image clipboard write.
pub const METHOD_WRITE_IMAGE_PNG_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_IMAGE_PNG_ASYNC;
/// Spec method ID for synchronous file-list clipboard read.
pub const METHOD_READ_FILES: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_FILES;
/// Spec method ID for synchronous file-list clipboard write.
pub const METHOD_WRITE_FILES: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_FILES;
/// Spec method ID for asynchronous file-list clipboard read.
pub const METHOD_READ_FILES_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_READ_FILES_ASYNC;
/// Spec method ID for asynchronous file-list clipboard write.
pub const METHOD_WRITE_FILES_ASYNC: u32 = spec::NV_MOD_CLIPBOARD_METHOD_WRITE_FILES_ASYNC;

/// Wraps a [`ClipboardBackend`] with an in-process [`MemoryClipboard`] fallback whenever the
/// underlying OS backend reports [`NvModStatus::Unsupported`].
#[derive(Debug)]
pub struct FallbackClipboard<B> {
    backend: B,
    fallback: MemoryClipboard,
}

impl<B> FallbackClipboard<B> {
    /// Creates a [`FallbackClipboard`] delegating to `backend` and falling back to an empty
    /// [`MemoryClipboard`] when `backend` returns [`NvModStatus::Unsupported`].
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

impl DirectClipboardClient {
    /// Safely resolves a [`DirectClipboardClient`] from a host-bound [`NvDirectHostEnv`]
    /// (e.g. received in `NvApp::bind_direct_host(Some(env))`), without requiring `unsafe`
    /// in `unsafe_code = "deny"` `cdylib` application crates.
    ///
    /// Validates `env`'s ABI header and the host's `NvModClipboardHostOps` table via
    /// `DirectClipboardClient::from_env` with a fresh [`LocalAsyncTable`]. Returns `None`
    /// when the host environment does not provide a valid clipboard service.
    #[must_use]
    pub fn try_from_host_env(env: NvDirectHostEnv) -> Option<Self> {
        Self::try_from_host_env_with_async(env, std::sync::Arc::new(LocalAsyncTable::new()))
    }

    /// Like [`Self::try_from_host_env`], attaching a caller-owned [`LocalAsyncTable`] for
    /// reload-safe async clipboard completions.
    #[must_use]
    pub fn try_from_host_env_with_async(
        env: NvDirectHostEnv,
        local_async: std::sync::Arc<LocalAsyncTable>,
    ) -> Option<Self> {
        if env.abi_version != NV_DIRECT_ABI_VERSION
            || (env.struct_size as usize) < core::mem::size_of::<NvDirectHostEnv>()
        {
            return None;
        }
        // SAFETY: `env`'s ABI version and struct size were validated above, and
        // `DirectClipboardClient::from_env` resolves and validates the non-null, aligned,
        // full-sized `NvModClipboardHostOps` table through `env.resolve_ops`. The host keeps
        // the resolved ops table live until `bind_direct_host(None)` tears down the binding.
        unsafe { Self::from_env(env, local_async) }
    }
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
    /// Creates an empty in-memory clipboard.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the stored plain-text representation, if the clipboard currently holds text/rich data.
    pub fn text(&self) -> Option<String> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::Rich(p) => p.plain_text.clone(),
            _ => None,
        }
    }

    /// Directly replaces the clipboard contents with plain text, or clears it when `None`.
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

    /// Returns the stored [`RichClipboardPayload`], if any.
    pub fn rich(&self) -> Option<RichClipboardPayload> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::Rich(p) => Some(p.clone()),
            _ => None,
        }
    }

    /// Directly replaces the clipboard contents with a rich payload, or clears it when `None`.
    pub fn set_rich(&self, payload: Option<RichClipboardPayload>) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = match payload {
            Some(p) => MemoryClipboardState::Rich(p),
            None => MemoryClipboardState::Empty,
        };
    }

    /// Returns the stored PNG image bytes, if the clipboard currently holds an image.
    pub fn image_png(&self) -> Option<Vec<u8>> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            MemoryClipboardState::ImagePng(b) => Some(b.clone()),
            _ => None,
        }
    }

    /// Returns the stored file paths, if the clipboard currently holds a file list.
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

