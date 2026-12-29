//! Browser `wasm32` mount entrypoint wiring `register_web_html_systems` for `web/index.html` and
//! live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_web_html_web::register_web_html_systems;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_tables(reg: &mut WebTableRegistry) {
    register_web_html_systems(reg);
}

/// Live handle keeping the mounted `nativeview-web-html` showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebHtmlShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebHtmlShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebHtmlShowcaseHandle {
    /// Flushes queued DOM events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>`.
#[wasm_bindgen]
pub fn start_web_html_showcase(container_id: &str) -> Result<WebHtmlShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(
        || ShowcaseApp::builder().build(),
        container_id,
        register_tables,
    )?;
    Ok(WebHtmlShowcaseHandle { controller })
}
