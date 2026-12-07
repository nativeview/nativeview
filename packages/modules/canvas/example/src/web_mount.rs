//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `CanvasWebSystem` + `ShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_canvas_web::CanvasWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_canvas_web(reg: &mut WebTableRegistry) {
    reg.register(CanvasWebSystem::new());
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebCanvasShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebCanvasShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebCanvasShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` using `WebBackend` + `CanvasWebSystem`.
#[wasm_bindgen]
pub fn start_canvas_showcase(container_id: &str) -> Result<WebCanvasShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_canvas_web)?;
    Ok(WebCanvasShowcaseHandle { controller })
}
