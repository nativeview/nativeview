//! Browser leaf of `nativeview-splash`: generated `export_splash_web_host!` binding over
//! `js/host.js` on `wasm32`, and deterministic [`nativeview_splash::MemorySplash`] elsewhere.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
#[cfg(target_arch = "wasm32")]
use nativeview_abi::NvModStatus;
use nativeview_splash::{NvModSplashHostOps, SplashService};

nativeview_splash::export_splash_web_host!(
    nativeview_splash::spec,
    "/js/host.js",
    files = ["/js/nv_splash_policy.generated.js", "/js/nv_splash_exit_kind_policy.generated.js"]
);

/// Browser splash backend for `wasm32`, enforcing [`nativeview_splash::SplashRules`] on direct
/// backend calls in addition to service and Direct-FFI dispatch.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub struct WebSplash(WebSplashHost);

#[cfg(target_arch = "wasm32")]
impl nativeview_splash::SplashBackend for WebSplash {
    fn prevent_auto_hide(&self) -> Result<(), NvModStatus> {
        nativeview_splash::SplashBackend::prevent_auto_hide(&self.0)
    }

    fn hide(&self, exit: nativeview_splash::SplashExit) -> Result<(), NvModStatus> {
        <nativeview_splash::SplashRules as nativeview_splash::SplashContract>::hide(exit, |valid| {
            nativeview_splash::SplashBackend::hide(&self.0, valid)
        })
    }

    fn state(&self) -> Result<nativeview_splash::SplashState, NvModStatus> {
        nativeview_splash::SplashBackend::state(&self.0)
    }

    fn metrics(&self) -> Result<nativeview_splash::SplashMetrics, NvModStatus> {
        <nativeview_splash::SplashRules as nativeview_splash::SplashContract>::metrics(|| {
            nativeview_splash::SplashBackend::metrics(&self.0)
        })
    }
}

/// Browser splash backend for non-wasm targets (deterministic in-memory backend).
#[cfg(not(target_arch = "wasm32"))]
pub type WebSplash = nativeview_splash::MemorySplash;

/// Creates the page's browser splash backend.
pub fn web_splash() -> Arc<WebSplash> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebSplashHost::ensure();
        Arc::new(WebSplash(WebSplashHost))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebSplash::default())
    }
}

/// Wraps [`web_splash`] in a [`SplashService`] for `ServiceSlots`.
pub fn web_splash_service() -> SplashService {
    SplashService::new(web_splash())
}

/// Boxes [`WebSplash`] into a Direct-FFI `NvModSplashHostOps` table.
pub fn web_splash_host_ops(splash: Arc<WebSplash>) -> OwnedHostOps<NvModSplashHostOps> {
    nativeview_splash::box_splash_host_ops(splash)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(module = "/js/host.js")]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_name = notifyFirstFrame)]
    fn js_notify_first_frame() -> bool;
}

/// Notifies the browser splash host that the application rendered its first frame.
///
/// On `wasm32`, dismisses `#nv-splash` synchronously when `data-nv-splash-hold` is not `"manual"`
/// and `prevent_auto_hide()` has not been called. Returns `true` when dismissed.
pub fn notify_first_frame() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        js_notify_first_frame()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}
