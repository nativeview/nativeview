//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `GaugeWebSystem` + `ShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_gauge_web::GaugeWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_gauge_web(reg: &mut WebTableRegistry) {
    reg.register(GaugeWebSystem);
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebGaugeShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebGaugeShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebGaugeShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` using `WebBackend` + `GaugeWebSystem`.
#[wasm_bindgen]
pub fn start_gauge_showcase(container_id: &str) -> Result<WebGaugeShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_gauge_web)?;
    Ok(WebGaugeShowcaseHandle { controller })
}
