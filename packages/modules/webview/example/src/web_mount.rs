//! Browser `wasm32` mount entrypoint wiring real `WebWebView` Direct-FFI (`0x001B`) and
//! `install_webview_web` (`WebViewWebSystem` sandboxed `<iframe>`) via
//! `start_surface_app_with_mode` + `OwnedHostBridge` + `WebDirectState` + `WebHostDrainGuard`.

use std::any::Any;
use std::sync::Arc;

use nativeview_backend_web_runtime::{
    mount_direct_reactive_app, WebDirectState, WebSurfaceController,
};
use nativeview_webview_web::{
    install_webview_web, subscribe_web_web_view, web_web_view, web_web_view_host_ops,
};
use wasm_bindgen::prelude::*;

use crate::app::WebViewShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted WebView showcase alive.
#[wasm_bindgen]
pub struct WebWebViewShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebWebViewShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebWebViewShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI completions/push events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone WebView showcase inside DOM element `container_id`, wired to the
/// browser's live `WebWebView` Direct-FFI host and `WebViewWebSystem` (`<iframe>`).
#[wasm_bindgen]
pub fn mount_webview_showcase(container_id: &str) -> Result<WebWebViewShowcaseHandle, JsValue> {
    let webview = web_web_view();
    let webview_sub = Arc::clone(&webview);
    let (controller, direct) = mount_direct_reactive_app(
        "webview-showcase",
        container_id,
        vec![Box::new(web_web_view_host_ops(webview))],
        move |surface, direct| {
            let sub = subscribe_web_web_view(&webview_sub, direct.event_sink(), surface)?;
            Ok(Some(Box::new(sub) as Box<dyn Any>))
        },
        Some(install_webview_web),
        WebViewShowcaseApp::new,
    )?;
    Ok(WebWebViewShowcaseHandle { controller, direct })
}
