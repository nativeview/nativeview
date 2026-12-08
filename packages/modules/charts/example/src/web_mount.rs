//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `ChartWebSystem` + `ShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_charts_web::ChartWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_charts_web(reg: &mut WebTableRegistry) {
    reg.register(ChartWebSystem);
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebChartsShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebChartsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebChartsShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` using `WebBackend` + `ChartWebSystem`.
#[wasm_bindgen]
pub fn start_charts_showcase(container_id: &str) -> Result<WebChartsShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_charts_web)?;
    Ok(WebChartsShowcaseHandle { controller })
}
