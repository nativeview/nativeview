//! Browser `wasm32` mount entrypoint wiring `WebShare` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState` + `WebHostDrainGuard`) into `nativeview-backend-web-runtime`.

use std::sync::Arc;

use nativeview_backend_web_runtime::{
    mount_direct_reactive_app, WebDirectState, WebSurfaceController,
};
use nativeview_share_web::{web_share, web_share_host_ops};
use wasm_bindgen::prelude::*;

use crate::app::ShareShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted Share showcase alive.
#[wasm_bindgen]
pub struct WebShareShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebShareShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebShareShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI async completions synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone Share showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_share_showcase(container_id: &str) -> Result<WebShareShowcaseHandle, JsValue> {
    let (controller, direct) = mount_direct_reactive_app(
        "share-showcase",
        container_id,
        vec![Box::new(web_share_host_ops(web_share()))],
        |_, _| Ok(None),
        None,
        ShareShowcaseApp::new,
    )?;
    Ok(WebShareShowcaseHandle { controller, direct })
}
