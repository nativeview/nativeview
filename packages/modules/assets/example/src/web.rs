//! Browser `wasm32` mount entrypoint wiring `ImageWebSystem` (`asset_web_url` -> `assets/<rel>`)
//! for `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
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
                || ShowcaseApp::builder().build(),
                register_tables,
            );
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;
    Ok(WebAssetsShowcaseHandle { controller })
}
