//! Browser `wasm32` mount entrypoint wiring `ReactiveWebApp` through
//! `nativeview-backend-web-runtime::start_surface_app_with_mode` for `web/index.html` and live
//! headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_tables(_reg: &mut WebTableRegistry) {}

/// Live handle keeping the mounted browser adaptive-paint showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebAdaptivePaintShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebAdaptivePaintShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebAdaptivePaintShowcaseHandle {
    /// Flushes any queued DOM events synchronously (used by headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` via [`start_surface_app_with_mode`].
#[wasm_bindgen]
pub fn start_adaptive_paint_showcase(
    container_id: &str,
) -> Result<WebAdaptivePaintShowcaseHandle, JsValue> {
    let controller = start_surface_app_with_mode(
        "adaptive-paint-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveWebApp::from_view(sid, ShowcaseApp::new, register_tables);
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;
    Ok(WebAdaptivePaintShowcaseHandle { controller })
}
