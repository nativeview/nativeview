//! Browser `wasm32` mount entrypoint wiring `WebBackend` + [`TextInputWebSystem`] for explicit
//! mounting from `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_text_input_web::TextInputWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_text_input_web(reg: &mut WebTableRegistry) {
    reg.register(TextInputWebSystem::new());
}

/// Live handle keeping a mounted browser `TextInput` showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebTextInputShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebTextInputShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebTextInputShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using [`TextInputWebSystem`].
#[wasm_bindgen]
pub fn start_text_input_showcase(container_id: &str) -> Result<WebTextInputShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_text_input_web)?;
    Ok(WebTextInputShowcaseHandle { controller })
}
