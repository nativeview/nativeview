//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`mount_reactive_app_with`) with `register_accessibility_web_tables`
//! (`TableSemanticsWebSystem` + `SetSemanticsWebSystem`) and `AccessibilityShowcaseApp`.

use nativeview_accessibility_web::register_accessibility_web_tables;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use wasm_bindgen::prelude::*;

use crate::app::AccessibilityShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted Accessibility showcase alive.
#[wasm_bindgen]
pub struct WebAccessibilityShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebAccessibilityShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebAccessibilityShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts the standalone Accessibility showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_accessibility_showcase(
    container_id: &str,
) -> Result<WebAccessibilityShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(
        AccessibilityShowcaseApp::new,
        container_id,
        register_accessibility_web_tables,
    )?;
    Ok(WebAccessibilityShowcaseHandle { controller })
}
