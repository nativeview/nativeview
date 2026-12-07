//! Browser `wasm32` mount entrypoint registering [`ShaderWebSystem`] with [`ShowcaseApp`].

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_shader_web::ShaderWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_shader_web(reg: &mut WebTableRegistry) {
    reg.register(ShaderWebSystem::new());
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebShaderShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebShaderShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebShaderShowcaseHandle {
    /// Flushes queued DOM events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using `WebBackend` + `ShaderWebSystem`.
#[wasm_bindgen]
pub fn start_shader_showcase(container_id: &str) -> Result<WebShaderShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(ShowcaseApp::new, container_id, register_shader_web)?;
    Ok(WebShaderShowcaseHandle { controller })
}
