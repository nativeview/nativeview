//! Browser leaf of `nativeview-share`: generated `export_share_web_host!` binding (ADR-018) over
//! `js/host.js`, which bridges `navigator.canShare(...)` and `navigator.share(...)`.
//!
//! [`WebShare`] wraps `WebShareHost` on `wasm32` with [`ShareRules`] validation so direct calls
//! enforce the shared contract, and aliases [`nativeview_share::MemoryShare`] elsewhere so hosts
//! name one type and box it with [`web_share_host_ops`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
#[cfg(target_arch = "wasm32")]
use nativeview_abi::NvModStatus;
use nativeview_share::{NvModShareHostOps, ShareService};

nativeview_share::export_share_web_host!(
    nativeview_share::spec,
    "/js/host.js",
    files = ["/js/nv_share_policy.generated.js"]
);

/// Browser share backend for `wasm32`, enforcing [`nativeview_share::ShareRules`] on direct
/// backend calls in addition to service and Direct-FFI dispatch.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub struct WebShare(WebShareHost);

#[cfg(target_arch = "wasm32")]
impl nativeview_share::ShareBackend for WebShare {
    fn can_share(&self) -> Result<bool, NvModStatus> {
        nativeview_share::ShareBackend::can_share(&self.0)
    }
}

#[cfg(target_arch = "wasm32")]
impl nativeview_share::ShareAsyncBackend for WebShare {
    fn share(
        &self,
        payload: nativeview_share::SharePayload,
        on_done: Box<dyn FnOnce(Result<nativeview_share::ShareResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        <nativeview_share::ShareRules as nativeview_share::ShareContract>::share(
            payload,
            on_done,
            |valid, cb| nativeview_share::ShareAsyncBackend::share(&self.0, valid, cb),
        )
    }

    fn cancel(&self, request_id: u64) {
        nativeview_share::ShareAsyncBackend::cancel(&self.0, request_id);
    }
}

/// Browser share backend for non-wasm targets (deterministic in-memory backend).
#[cfg(not(target_arch = "wasm32"))]
pub type WebShare = nativeview_share::MemoryShare;

/// Creates the page's browser share backend.
pub fn web_share() -> Arc<WebShare> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebShareHost::ensure();
        Arc::new(WebShare(WebShareHost))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebShare::default())
    }
}

/// Wraps [`web_share`] in a [`ShareService`] for `ServiceSlots`.
pub fn web_share_service() -> ShareService {
    ShareService::new(web_share())
}

/// Boxes [`WebShare`] into a Direct-FFI `NvModShareHostOps` table.
pub fn web_share_host_ops(share: Arc<WebShare>) -> OwnedHostOps<NvModShareHostOps> {
    nativeview_share::box_share_host_ops(share)
}
