//! Browser leaf of `nativeview-web-auth`: generated `export_web_auth_web_host!` binding
//! (ADR-018) over `js/host.js`, driving a real browser popup (`window.open`), same-origin
//! `postMessage` and `BroadcastChannel` callback delivery, and `popup.closed` cancel polling.
//!
//! [`WebWebAuth`] wraps `WebWebAuthHost` on `wasm32` with [`WebAuthRules`] validation so even
//! direct backend calls enforce the shared URL and callback-scheme contract, and aliases
//! [`nativeview_web_auth::MemoryWebAuth`] on non-wasm targets so hosts name one type and box it
//! with [`web_web_auth_host_ops`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_web_auth::{NvModWebAuthHostOps, WebAuthService};

nativeview_web_auth::export_web_auth_web_host!(
    nativeview_web_auth::spec,
    "/js/host.js",
    files = ["/js/nv_web_auth_policy.generated.js"]
);

/// The browser web-auth backend for `wasm32`, enforcing [`nativeview_web_auth::WebAuthRules`]
/// on direct backend calls in addition to service/Direct-FFI dispatch.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub struct WebWebAuth(WebWebAuthHost);

#[cfg(target_arch = "wasm32")]
impl nativeview_web_auth::WebAuthBackend for WebWebAuth {
    fn can_authenticate(&self) -> Result<bool, nativeview_abi::NvModStatus> {
        nativeview_web_auth::WebAuthBackend::can_authenticate(&self.0)
    }

    fn cancel_session(&self) -> Result<(), nativeview_abi::NvModStatus> {
        nativeview_web_auth::WebAuthBackend::cancel_session(&self.0)
    }
}

#[cfg(target_arch = "wasm32")]
impl nativeview_web_auth::WebAuthAsyncBackend for WebWebAuth {
    fn authenticate(
        &self,
        request: nativeview_web_auth::WebAuthRequest,
        on_done: Box<
            dyn FnOnce(Result<nativeview_web_auth::WebAuthResult, nativeview_abi::NvModStatus>)
                + Send,
        >,
    ) -> Option<u64> {
        <nativeview_web_auth::WebAuthRules as nativeview_web_auth::WebAuthContract>::authenticate(
            request,
            on_done,
            |clean, cb| nativeview_web_auth::WebAuthAsyncBackend::authenticate(&self.0, clean, cb),
        )
    }

    fn cancel(&self, request_id: u64) {
        nativeview_web_auth::WebAuthAsyncBackend::cancel(&self.0, request_id);
    }
}

/// The browser web-auth backend for non-wasm targets (deterministic in-memory backend).
#[cfg(not(target_arch = "wasm32"))]
pub type WebWebAuth = nativeview_web_auth::MemoryWebAuth;

/// Creates the page's browser web-auth backend.
pub fn web_web_auth() -> Arc<WebWebAuth> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebWebAuthHost::ensure();
        Arc::new(WebWebAuth(WebWebAuthHost))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebWebAuth::default())
    }
}

/// Wraps [`web_web_auth`] in a [`WebAuthService`] for `ServiceSlots`.
pub fn web_web_auth_service() -> WebAuthService {
    WebAuthService::new(web_web_auth())
}

/// Boxes [`WebWebAuth`] into a Direct-FFI `NvModWebAuthHostOps` table.
pub fn web_web_auth_host_ops(
    web_auth: Arc<WebWebAuth>,
) -> OwnedHostOps<NvModWebAuthHostOps> {
    nativeview_web_auth::box_web_auth_host_ops(web_auth)
}
