//! Browser `wasm32` mount entrypoint wiring `ImageWebSystem` (`asset_web_url` -> `assets/<rel>`)
//! for `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_image_web::ImageWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_tables(reg: &mut WebTableRegistry) {
    reg.register(ImageWebSystem::new());
}

/// Live handle keeping the mounted `nativeview-assets` showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebAssetsShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebAssetsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebAssetsShowcaseHandle {
    /// Flushes queued DOM events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>`.
#[wasm_bindgen]
pub fn start_assets_showcase(container_id: &str) -> Result<WebAssetsShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(
        || ShowcaseApp::builder().build(),
        container_id,
        register_tables,
    )?;
    Ok(WebAssetsShowcaseHandle { controller })
}
