//! Browser `wasm32` mount entrypoint wiring `WebBackend` + `IslandWebSystem` +
//! `IslandRegionWebSystem` for `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
use nativeview_island_web::{IslandWebSystem, register_island_systems};
use wasm_bindgen::prelude::*;

use crate::app::IslandShowcaseApp;

fn register_tables(reg: &mut WebTableRegistry) {
    register_island_systems(reg, IslandWebSystem::new());
}

/// Live handle keeping a mounted browser island showcase surface alive until dropped.
#[wasm_bindgen]
pub struct IslandShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for IslandShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl IslandShowcaseHandle {
    /// Flushes any queued DOM events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`IslandShowcaseApp`] into `#<container_id>` with `IslandWebSystem` and
/// `IslandRegionWebSystem` registered.
#[wasm_bindgen]
pub fn start_island_showcase(container_id: &str) -> Result<IslandShowcaseHandle, JsValue> {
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
                || IslandShowcaseApp::builder().build(),
                register_tables,
            );
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;
    Ok(IslandShowcaseHandle { controller })
}
