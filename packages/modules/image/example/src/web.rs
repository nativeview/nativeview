//! Browser `wasm32` mount entrypoint wiring `WebBackend` + [`ImageWebSystem`] for explicit
//! mounting from `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_image_web::ImageWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_image_web(reg: &mut WebTableRegistry) {
    reg.register(ImageWebSystem::new());
}

/// Live handle keeping a mounted browser `Image` showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebImageShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebImageShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebImageShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using [`ImageWebSystem`].
#[wasm_bindgen]
pub fn start_image_showcase(container_id: &str) -> Result<WebImageShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(ShowcaseApp::new, container_id, register_image_web)?;
    Ok(WebImageShowcaseHandle { controller })
}
