//! Browser `wasm32` mount entrypoint wiring `WebBackend` + [`SvgWebSystem`] for `web/index.html`
//! and live headless-Chrome `wasm-bindgen-test` verification.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_svg_web::SvgWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_svg_web(reg: &mut WebTableRegistry) {
    reg.register(SvgWebSystem);
}

/// Live handle keeping a mounted browser graph layout showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebGraphLayoutShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebGraphLayoutShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebGraphLayoutShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using `WebBackend` + [`SvgWebSystem`].
#[wasm_bindgen]
pub fn start_graph_layout_showcase(
    container_id: &str,
) -> Result<WebGraphLayoutShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(ShowcaseApp::new, container_id, register_svg_web)?;
    Ok(WebGraphLayoutShowcaseHandle { controller })
}
