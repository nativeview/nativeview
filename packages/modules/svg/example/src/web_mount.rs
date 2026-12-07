//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `SvgWebSystem` + `ShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_svg_web::SvgWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_svg_web(reg: &mut WebTableRegistry) {
    reg.register(SvgWebSystem);
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebSvgShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebSvgShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebSvgShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` using `WebBackend` + `SvgWebSystem`.
#[wasm_bindgen]
pub fn start_svg_showcase(container_id: &str) -> Result<WebSvgShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_svg_web)?;
    Ok(WebSvgShowcaseHandle { controller })
}
