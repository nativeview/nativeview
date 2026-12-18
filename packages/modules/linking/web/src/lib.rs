//! Browser leaf of `nativeview-linking` (`NV_MOD_LINKING_SERVICE_ID`): the generated
//! `export_linking_web_host!` binding (ADR-018) over `js/host.js`, whose `window.open` and launch
//! URL implement `HybridLinkingHost`, plus the `nv.link` DOM / SSR [`LinkWebSystem`].
//!
//! The URL policy stays single-sourced in `nativeview_linking::contract`: the `ServiceSlots` view
//! [`nativeview_linking::LinkingBackend`] of `WebLinkingHost` trims and validates every URL
//! ([`validate_linking_url`]) and only lets external hyperlinks ([`validate_external_link_url`]:
//! `http(s)://`, `mailto:`, `tel:`) reach `window.open`; the JS host does the browser side only.
//!
//! [`WebLinking`] is `WebLinkingHost` on `wasm32` and the shared in-memory
//! [`nativeview_linking::MemoryLinking`] elsewhere (native tests of web hosts), so hosts name one
//! type and box it with [`web_linking_host_ops`].
//!
//! [`LinkWebSystem`] renders `nv.link` nodes as `<a>` elements with a sanitized `href`, `target`, and
//! `rel` (`noopener noreferrer` is added for `target="_blank"`).
//!
//! The JS host (`js/host.js`) opens URLs with `window.open(url, '_blank', 'noopener,noreferrer')`
//! and reports `Unsupported` when `window.open` is missing or throws; `canOpenUrl` is true when
//! `window.open` exists, and `takePendingUrl` returns the page's launch URL once per host instance.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_linking_web::install_linking_web(&mut web);
//! ```

pub mod table;

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_linking::NvModLinkingHostOps;
pub use table::{install_linking_web, register_linking_web_tables, LinkWebSystem};

nativeview_linking::export_linking_web_host!(nativeview_linking::spec, "/js/host.js");

/// The browser linking backend of this target: on `wasm32`, wraps `WebLinkingHost` with the
/// browser's safe-external-scheme guard (`http(s)://`, `mailto:`, `tel:`); general URL validation
/// and `take_pending_url` filtering run in `LinkingRules` for every platform leaf.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
pub struct WebLinking(WebLinkingHost);

#[cfg(target_arch = "wasm32")]
impl WebLinking {
    /// Installs (or replaces) the page's browser linking host.
    pub fn install() -> Result<(), nativeview_abi::NvModStatus> {
        WebLinkingHost::install().map(|_| ())
    }
}

#[cfg(target_arch = "wasm32")]
impl nativeview_linking::LinkingBackend for WebLinking {
    fn open_url(&self, url: &str) -> Result<(), nativeview_abi::NvModStatus> {
        let url = nativeview_linking::validate_external_link_url(url)?;
        nativeview_linking::LinkingBackend::open_url(&self.0, url)
    }

    fn can_open_url(&self, url: &str) -> Result<bool, nativeview_abi::NvModStatus> {
        if !nativeview_linking::is_safe_external_link_url(url) {
            return Ok(false);
        }
        nativeview_linking::LinkingBackend::can_open_url(&self.0, url)
    }

    fn take_pending_url(&self) -> Result<Option<String>, nativeview_abi::NvModStatus> {
        nativeview_linking::LinkingBackend::take_pending_url(&self.0)
    }

    fn is_app_clip(&self) -> Result<bool, nativeview_abi::NvModStatus> {
        Ok(false)
    }

    fn present_app_clip_overlay(
        &self,
        _position: nativeview_linking::AppClipOverlayPosition,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        Err(nativeview_abi::NvModStatus::Unsupported)
    }

    fn dismiss_app_clip_overlay(&self) -> Result<(), nativeview_abi::NvModStatus> {
        Err(nativeview_abi::NvModStatus::Unsupported)
    }
}

/// The browser linking backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebLinking = nativeview_linking::MemoryLinking;

/// Boxes [`WebLinking`] into the Direct-FFI `NvModLinkingHostOps` table.
pub fn web_linking_host_ops(linking: Arc<WebLinking>) -> OwnedHostOps<NvModLinkingHostOps> {
    nativeview_linking::box_linking_host_ops(linking)
}
