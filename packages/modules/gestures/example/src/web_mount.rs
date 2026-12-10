//! Browser (`wasm32`) mount: the Gesture Lab on `WebBackend` with `WebGestureSystem`, which feeds
//! DOM pointer, ctrl + wheel and Safari `gesture*` events into the shared recognition engine and
//! writes each gesture node's CSS `touch-action`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_gestures_web::WebGestureSystem;
use wasm_bindgen::prelude::*;

use crate::app::GestureShowcaseApp;

fn register_gestures_web(reg: &mut WebTableRegistry) {
    reg.register(WebGestureSystem::new());
}

/// Keeps the mounted showcase alive; dropping it unmounts the surface.
#[wasm_bindgen]
pub struct WebGesturesShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebGesturesShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebGesturesShowcaseHandle {
    /// Dispatches queued DOM events now (browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts the Gesture Lab inside the DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_gestures_showcase(container_id: &str) -> Result<WebGesturesShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(GestureShowcaseApp::new, container_id, register_gestures_web)?;
    Ok(WebGesturesShowcaseHandle { controller })
}
