//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `MotionWebSystem` + `MotionShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_motion_web::MotionWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::MotionShowcaseApp;

fn register_motion_web(reg: &mut WebTableRegistry) {
    reg.register(MotionWebSystem::new());
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebMotionShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebMotionShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebMotionShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless tests).
    pub fn flush(&self) {
        if let Ok(mut guard) = self.controller.session().try_borrow_mut() {
            let _ = guard.pump_events();
        }
    }
}

/// Mounts the standalone Motion showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_motion_showcase(container_id: &str) -> Result<WebMotionShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(MotionShowcaseApp::new, container_id, register_motion_web)?;
    Ok(WebMotionShowcaseHandle { controller })
}
