//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `MotionWebSystem`, `WebGestureSystem` (drag), and
//! `MotionShowcaseApp`, playing motion values through the WAAPI driver
//! (`install_motion_value_driver`).

use nativeview_backend_web::WebTableRegistry;
use nativeview_gestures_web::WebGestureSystem;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_motion::MotionValues;
use nativeview_motion_web::waapi_value::install_motion_value_driver;
use nativeview_motion_web::MotionWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::MotionShowcaseApp;

fn register_motion_web(reg: &mut WebTableRegistry) {
    reg.register(nativeview_image_web::ImageWebSystem::new());
    reg.register(MotionWebSystem::new());
    reg.register(WebGestureSystem::new());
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
        let _ = self.controller.pump_events();
    }
}

/// Mounts the standalone Motion showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_motion_showcase(container_id: &str) -> Result<WebMotionShowcaseHandle, JsValue> {
    let root = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(container_id));
    install_motion_value_driver(MotionValues::global(), root);
    let controller =
        mount_reactive_app_with(MotionShowcaseApp::new, container_id, register_motion_web)?;
    Ok(WebMotionShowcaseHandle { controller })
}
