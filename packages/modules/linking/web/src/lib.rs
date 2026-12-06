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

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod table;

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_linking::NvModLinkingHostOps;
pub use table::{install_linking_web, register_linking_web_tables, LinkWebSystem};

nativeview_linking::export_linking_web_host!(nativeview_linking::spec, "/js/host.js");

/// The browser linking backend of this target.
#[cfg(target_arch = "wasm32")]
pub type WebLinking = WebLinkingHost;
/// The browser linking backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebLinking = nativeview_linking::MemoryLinking;

/// Boxes [`WebLinking`] into the Direct-FFI `NvModLinkingHostOps` table through its validating
/// [`nativeview_linking::LinkingBackend`] view.
pub fn web_linking_host_ops(linking: Arc<WebLinking>) -> OwnedHostOps<NvModLinkingHostOps> {
    nativeview_linking::box_linking_backend_host_ops(linking)
}

/// `ServiceSlots` view (`dyn nativeview_linking::LinkingBackend`) of the generated backend: the
/// contract policy in Rust, the browser effect in `js/host.js`.
///
/// Generator hand-off: the forwarding is boilerplate the host generator's `ServiceSlots` bridge
/// replaces, and each `validate_*` call below is a Rust-side validation hook (run before the JS
/// call, `take_pending_url`: after it); once the generator emits both, this impl goes away.
#[cfg(target_arch = "wasm32")]
impl nativeview_linking::LinkingBackend for WebLinkingHost {
    fn open_url(&self, url: &str) -> Result<(), nativeview_host_services::ServiceError> {
        let url = nativeview_linking::validate_external_link_url(url)?;
        nativeview_linking::spec::LinkingBackend::open_url(self, url).map_err(Into::into)
    }

    fn can_open_url(&self, url: &str) -> Result<bool, nativeview_host_services::ServiceError> {
        let url = nativeview_linking::validate_linking_url(url)?;
        if !nativeview_linking::is_safe_external_link_url(url) {
            return Ok(false);
        }
        nativeview_linking::spec::LinkingBackend::can_open_url(self, url).map_err(Into::into)
    }

    fn take_pending_url(&self) -> Result<Option<String>, nativeview_host_services::ServiceError> {
        loop {
            let Some(raw) = nativeview_linking::spec::LinkingBackend::take_pending_url(self)? else {
                return Ok(None);
            };
            if let Ok(url) = nativeview_linking::validate_linking_url(&raw) {
                return Ok(Some(if url.len() == raw.len() { raw } else { url.to_owned() }));
            }
        }
    }
}
