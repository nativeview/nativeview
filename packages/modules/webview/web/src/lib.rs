//! Browser leaf of `nativeview-webview` (`NV_MOD_WEB_VIEW_SERVICE_ID = 0x001B`, `nv.web_view`):
//! - Generated `export_web_view_web_host!` binding (ADR-018) over `js/host.js` + single-sourced
//!   `nv_webview_policy.generated.js`, whose sandboxed `HTMLIFrameElement` controller implements
//!   `WebViewProvider`.
//! - Zero-state [`WebViewWebSystem`] DOM / SSR presentation adapter of `WebView`.
//!
//! [`WebWebView`] is `WebWebViewHost` on `wasm32` and [`nativeview_webview::MemoryWebView`]
//! elsewhere (native tests of web hosts): hosts create it with [`web_web_view`], box it with
//! [`web_web_view_host_ops`], and route its events with [`subscribe_web_web_view`].


pub mod system;

pub use system::{
    install_webview_web, register_webview_web_tables, WebViewWebSystem, WEBVIEW_ALLOW_ATTR,
    WEBVIEW_BIND_EVENT, WEBVIEW_CONTENT_HEIGHT_ATTR, WEBVIEW_CONTENT_HEIGHT_EVENT,
    WEBVIEW_INITIAL_URL_ATTR, WEBVIEW_MEASURE_HEIGHT_ATTR, WEBVIEW_REFERRER_POLICY_ATTR,
    WEBVIEW_REFERRER_POLICY_DEFAULT, WEBVIEW_SANDBOX_ATTR, WEBVIEW_SANDBOX_POLICY_ATTR,
    WEBVIEW_SESSION_ATTR,
};

use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus, OwnedHostOps, SurfaceToken};
use nativeview_webview::NvModWebViewHostOps;

nativeview_webview::export_web_view_web_host!(
    nativeview_webview::spec,
    "/js/host.js",
    files = [
        "/js/nv_webview_policy.generated.js",
        "/js/nv_webview_embed_policy.generated.js",
        "/js/policy.js",
        "/js/frame.js"
    ]
);

/// The browser WebView backend of this target.
#[cfg(target_arch = "wasm32")]
pub type WebWebView = WebWebViewHost;
/// The browser WebView backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebWebView = nativeview_webview::MemoryWebView;

/// The page's WebView backend. On `wasm32` the JS host is created eagerly so its `nvwebview`
/// binding listener is active from the start.
pub fn web_web_view() -> Arc<WebWebView> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebWebViewHost::ensure();
        Arc::new(WebWebViewHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebWebView::default())
    }
}

/// Boxes [`WebWebView`] into the Direct-FFI `NvModWebViewHostOps` table.
pub fn web_web_view_host_ops(webview: Arc<WebWebView>) -> OwnedHostOps<NvModWebViewHostOps> {
    nativeview_webview::box_web_view_host_ops(webview)
}

/// Routes the WebView host's events to `sink` (those of `surface`, plus unscoped ones) until dropped.
#[cfg(target_arch = "wasm32")]
pub type WebWebViewEvents = nativeview_hybrid_web::EventSubscription;

/// Routes the WebView host's events to `sink` until dropped.
#[cfg(not(target_arch = "wasm32"))]
#[must_use = "dropping the subscription stops the events"]
pub struct WebWebViewEvents(Arc<WebWebView>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WebWebViewEvents {
    fn drop(&mut self) {
        self.0.set_event_sink(None);
    }
}

/// Delivers `webview`'s events for `surface` to `sink` while the returned subscription lives.
pub fn subscribe_web_web_view(
    webview: &Arc<WebWebView>,
    sink: NvDirectEventSink,
    surface: SurfaceToken,
) -> Result<WebWebViewEvents, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = webview;
        WebWebViewHost::subscribe(sink, surface)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = surface;
        webview.set_event_sink(Some(sink));
        Ok(WebWebViewEvents(Arc::clone(webview)))
    }
}
