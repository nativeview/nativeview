//! Browser `wasm32` mount entrypoint wiring `WebWebAuth` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState` + `WebHostDrainGuard`) into `nativeview-backend-web-runtime`.

use std::sync::Arc;

use nativeview_backend_web_runtime::{
    mount_direct_reactive_app, WebDirectState, WebSurfaceController,
};
use nativeview_web_auth_web::{web_web_auth, web_web_auth_host_ops};
use wasm_bindgen::prelude::*;

use crate::app::WebAuthShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted WebAuth showcase alive.
#[wasm_bindgen]
pub struct WebAuthShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebAuthShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebAuthShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI async completions synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone WebAuth showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_web_auth_showcase(container_id: &str) -> Result<WebAuthShowcaseHandle, JsValue> {
    let (controller, direct) = mount_direct_reactive_app(
        "web-auth-showcase",
        container_id,
        vec![Box::new(web_web_auth_host_ops(web_web_auth()))],
        |_, _| Ok(None),
        None,
        WebAuthShowcaseApp::new,
    )?;
    Ok(WebAuthShowcaseHandle { controller, direct })
}
