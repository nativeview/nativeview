//! Browser `wasm32` mount entrypoint wiring real `WebVideo` Direct-FFI (`0x001C`) and
//! `install_video_web` (`VideoWebSystem` `<video>`) via `start_surface_app_with_mode` +
//! `OwnedHostBridge` + `WebDirectState` + `WebHostDrainGuard`.

use std::any::Any;
use std::sync::Arc;

use nativeview_backend_web_runtime::{
    mount_direct_reactive_app, WebDirectState, WebSurfaceController,
};
use nativeview_video_web::{
    install_video_web, subscribe_web_video, web_video, web_video_host_ops,
};
use wasm_bindgen::prelude::*;

use crate::app::VideoShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted Video showcase alive.
#[wasm_bindgen]
pub struct WebVideoShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebVideoShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebVideoShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI push events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone Video showcase inside DOM element `container_id`, wired to the
/// browser's live `WebVideo` Direct-FFI host and `VideoWebSystem` (`<video>`).
#[wasm_bindgen]
pub fn mount_video_showcase(container_id: &str) -> Result<WebVideoShowcaseHandle, JsValue> {
    let video = web_video();
    let video_sub = Arc::clone(&video);
    let (controller, direct) = mount_direct_reactive_app(
        "video-showcase",
        container_id,
        vec![Box::new(web_video_host_ops(video))],
        move |surface, direct| {
            let sub = subscribe_web_video(&video_sub, direct.event_sink(), surface)?;
            Ok(Some(Box::new(sub) as Box<dyn Any>))
        },
        Some(install_video_web),
        VideoShowcaseApp::new,
    )?;
    Ok(WebVideoShowcaseHandle { controller, direct })
}
