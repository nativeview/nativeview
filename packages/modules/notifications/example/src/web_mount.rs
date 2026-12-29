//! Browser `wasm32` mount entrypoint wiring `WebNotifications` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState` + `WebHostDrainGuard`) into `nativeview-backend-web-runtime`.

use std::sync::Arc;

use nativeview_backend_web_runtime::{
    mount_direct_reactive_app, WebDirectState, WebSurfaceController,
};
use nativeview_notifications_web::{web_notifications, web_notifications_host_ops};
use wasm_bindgen::prelude::*;

use crate::app::NotificationsShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted Notifications showcase alive.
#[wasm_bindgen]
pub struct WebNotificationsShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebNotificationsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebNotificationsShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI async completions synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone Notifications showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_notifications_showcase(
    container_id: &str,
) -> Result<WebNotificationsShowcaseHandle, JsValue> {
    let (controller, direct) = mount_direct_reactive_app(
        "notifications-showcase",
        container_id,
        vec![Box::new(web_notifications_host_ops(web_notifications()))],
        |_, _| Ok(None),
        None,
        NotificationsShowcaseApp::new,
    )?;
    Ok(WebNotificationsShowcaseHandle { controller, direct })
}
