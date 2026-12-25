//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `GaugeWebSystem` + `ShowcaseApp`.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use nativeview_gauge_web::GaugeWebSystem;
use nativeview_motion_web::MotionWebSystem;
use nativeview_svg_web::SvgWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;
use crate::dials::DialGallery;

fn register_gauge_web(reg: &mut WebTableRegistry) {
    reg.register(GaugeWebSystem);
    reg.register(SvgWebSystem);
    reg.register(MotionWebSystem::new());
}

/// Live handle returned to `web/index.html` keeping the mounted browser showcase alive.
#[wasm_bindgen]
pub struct WebGaugeShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebGaugeShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebGaugeShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` using `WebBackend` + `GaugeWebSystem`.
#[wasm_bindgen]
pub fn start_gauge_showcase(container_id: &str) -> Result<WebGaugeShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_gauge_web)?;
    Ok(WebGaugeShowcaseHandle { controller })
}

/// Mounts the self-playing [`DialGallery`] into `#<container_id>` (or resting at `still` when set).
#[wasm_bindgen]
pub fn start_dial_gallery(
    container_id: &str,
    dark: bool,
    still: Option<usize>,
) -> Result<WebGaugeShowcaseHandle, JsValue> {
    let root = move || DialGallery::builder().dark(dark).still(still).build();
    let controller = mount_reactive_app_with(root, container_id, register_gauge_web)?;
    Ok(WebGaugeShowcaseHandle { controller })
}
