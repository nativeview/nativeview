//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `SvgWebSystem` + `TextInputWebSystem`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_svg_web::SvgWebSystem;
use nativeview_text_input_web::TextInputWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_icons_web(reg: &mut WebTableRegistry) {
    reg.register(SvgWebSystem);
    reg.register(TextInputWebSystem::new());
}

/// Live handle keeping the mounted browser icons showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebIconsShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebIconsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebIconsShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` using `SvgWebSystem` + `TextInputWebSystem`.
#[wasm_bindgen]
pub fn start_icons_showcase(container_id: &str) -> Result<WebIconsShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_icons_web)?;
    Ok(WebIconsShowcaseHandle { controller })
}
