//! Browser `wasm32` mount entrypoint wiring `WebBackend` + [`CanvasWebSystem`] via
//! [`start_surface_app_with_mode`] for `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
use nativeview_canvas_web::CanvasWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_media_fit_web(reg: &mut WebTableRegistry) {
    reg.register(CanvasWebSystem::new());
}

/// Live handle keeping a mounted browser media-fit showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebMediaFitShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebMediaFitShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebMediaFitShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using [`start_surface_app_with_mode`] and
/// [`CanvasWebSystem`].
#[wasm_bindgen]
pub fn start_media_fit_showcase(
    container_id: &str,
) -> Result<WebMediaFitShowcaseHandle, JsValue> {
    let controller = start_surface_app_with_mode(
        "media-fit-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        |sid, backend, vp| {
            let app = ReactiveWebApp::from_view(sid, ShowcaseApp::new, register_media_fit_web);
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;
    Ok(WebMediaFitShowcaseHandle { controller })
}
