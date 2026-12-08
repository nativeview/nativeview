//! Browser `wasm32` mount entrypoint wiring `WebBackend` + `WebElementWebSystem`
//! for `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
use nativeview_web_element_web::WebElementWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::WebElementShowcaseApp;

fn register_tables(reg: &mut WebTableRegistry) {
    reg.register(WebElementWebSystem);
}

/// Live handle keeping a mounted browser web-element showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebElementShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebElementShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebElementShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`WebElementShowcaseApp`] into `#<container_id>` with [`WebElementWebSystem`] registered.
#[wasm_bindgen]
pub fn start_web_element_showcase(
    container_id: &str,
) -> Result<WebElementShowcaseHandle, JsValue> {
    let controller = start_surface_app_with_mode(
        "app",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveWebApp::from_view(
                sid,
                || WebElementShowcaseApp::builder().build(),
                register_tables,
            );
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;
    Ok(WebElementShowcaseHandle { controller })
}
