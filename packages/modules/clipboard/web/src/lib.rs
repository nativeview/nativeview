//! Browser leaf of `nativeview-clipboard` (`NV_MOD_CLIPBOARD_SERVICE_ID`): the generated
//! `export_clipboard_web_host!` binding (ADR-018) over `js/host.js`, whose shadow buffer,
//! DOM `copy` / `cut` / `paste` listeners and `navigator.clipboard` calls implement
//! `HybridClipboardHost`.
//!
//! [`WebClipboard`] is `WebClipboardHost` on `wasm32` and the shared in-memory
//! [`nativeview_clipboard::MemoryClipboard`] elsewhere (native tests of web hosts), so hosts name one
//! type and box it with [`web_clipboard_host_ops`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_clipboard::NvModClipboardHostOps;

nativeview_clipboard::export_clipboard_web_host!(
    nativeview_clipboard::spec,
    "/js/host.js",
    contract = nativeview_clipboard::ClipboardContract
);

/// The browser clipboard backend of this target.
#[cfg(target_arch = "wasm32")]
pub type WebClipboard = WebClipboardHost;
/// The browser clipboard backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebClipboard = nativeview_clipboard::MemoryClipboard;

/// The page's clipboard backend. On `wasm32` the JS host is created now (not on first use): its DOM
/// `copy` / `cut` / `paste` listeners must track the clipboard from the start. A host whose
/// factory failed reports that status on every call.
pub fn web_clipboard() -> Arc<WebClipboard> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebClipboardHost::ensure();
        Arc::new(WebClipboardHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebClipboard::default())
    }
}

/// Boxes [`WebClipboard`] into the Direct-FFI `NvModClipboardHostOps` table.
pub fn web_clipboard_host_ops(clipboard: Arc<WebClipboard>) -> OwnedHostOps<NvModClipboardHostOps> {
    #[cfg(target_arch = "wasm32")]
    {
        nativeview_clipboard::box_clipboard_host_ops(clipboard)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        nativeview_clipboard::box_clipboard_backend_host_ops(clipboard)
    }
}

/// `ServiceSlots` view (`dyn nativeview_clipboard::ClipboardBackend`) of the generated backend.
#[cfg(target_arch = "wasm32")]
impl nativeview_clipboard::ClipboardBackend for WebClipboardHost {
    fn read_text(&self) -> Result<Option<String>, nativeview_host_services::ServiceError> {
        nativeview_clipboard::spec::ClipboardBackend::read_text(self).map_err(Into::into)
    }

    fn write_text(&self, text: &str) -> Result<(), nativeview_host_services::ServiceError> {
        nativeview_clipboard::spec::ClipboardBackend::write_text(self, text).map_err(Into::into)
    }

    fn has_text(&self) -> Result<bool, nativeview_host_services::ServiceError> {
        nativeview_clipboard::spec::ClipboardBackend::has_text(self).map_err(Into::into)
    }

    fn clear(&self) -> Result<(), nativeview_host_services::ServiceError> {
        nativeview_clipboard::spec::ClipboardBackend::clear(self).map_err(Into::into)
    }
}
