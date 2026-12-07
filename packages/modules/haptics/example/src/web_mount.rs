//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `HapticWebSystem` + `HapticsShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_haptics_web::HapticWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::HapticsShowcaseApp;

fn register_haptics_web(reg: &mut WebTableRegistry) {
    reg.register(HapticWebSystem::new());
}

/// Live handle returned to `web/index.html` keeping the mounted Haptics showcase alive.
#[wasm_bindgen]
pub struct WebHapticsShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebHapticsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebHapticsShowcaseHandle {
    /// Pumps any queued browser DOM events synchronously (useful in headless browser tests).
    pub fn pump(&self) -> bool {
        self.controller
            .session()
            .try_borrow_mut()
            .is_ok_and(|mut session| session.pump_events().is_ok())
    }
}

/// Mounts the standalone Haptics showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_haptics_showcase(container_id: &str) -> Result<WebHapticsShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(HapticsShowcaseApp::new, container_id, register_haptics_web)?;
    Ok(WebHapticsShowcaseHandle { controller })
}
