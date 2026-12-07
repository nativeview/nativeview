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
use nativeview_clipboard::{ClipboardService, NvModClipboardHostOps};

nativeview_clipboard::export_clipboard_web_host!(
    nativeview_clipboard::spec,
    "/js/host.js",
    files = ["/js/nv_clipboard_policy.generated.js"]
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

/// The page's clipboard service (`ClipboardService` for `ServiceSlots` and `host_ops()`).
pub fn web_clipboard_service() -> ClipboardService {
    ClipboardService::new(web_clipboard())
}

/// Boxes [`WebClipboard`] into the Direct-FFI `NvModClipboardHostOps` table.
pub fn web_clipboard_host_ops(clipboard: Arc<WebClipboard>) -> OwnedHostOps<NvModClipboardHostOps> {
    nativeview_clipboard::box_clipboard_host_ops(clipboard)
}
