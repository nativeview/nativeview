//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `BlurWebSystem` + `BlurShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_blur_web::BlurWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::BlurShowcaseApp;

fn register_blur_web(reg: &mut WebTableRegistry) {
    reg.register(BlurWebSystem);
}

/// Live handle returned to `web/index.html` keeping the mounted Blur showcase alive.
#[wasm_bindgen]
pub struct WebBlurShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebBlurShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebBlurShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self
            .controller
            .session()
            .try_borrow_mut()
            .map(|mut s| s.pump_events());
    }
}

/// Mounts the standalone Blur showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_blur_showcase(container_id: &str) -> Result<WebBlurShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(BlurShowcaseApp::new, container_id, register_blur_web)?;
    Ok(WebBlurShowcaseHandle { controller })
}
