//! Browser `wasm32` mount entrypoint wiring `WebBackend` for explicit mounting from
//! `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_scroll_physics_web(_reg: &mut WebTableRegistry) {}

/// Live handle keeping a mounted browser scroll-physics showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebScrollPhysicsShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebScrollPhysicsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebScrollPhysicsShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>`.
#[wasm_bindgen]
pub fn start_scroll_physics_showcase(
    container_id: &str,
) -> Result<WebScrollPhysicsShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(
        ShowcaseApp::new,
        container_id,
        register_scroll_physics_web,
    )?;
    Ok(WebScrollPhysicsShowcaseHandle { controller })
}
