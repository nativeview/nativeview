//! Browser `wasm32` mount entrypoint wiring `WebClipboard` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState` + `WebHostDrainGuard`) into `nativeview-backend-web-runtime`.

use std::sync::Arc;

use nativeview_backend_web_runtime::{
    mount_direct_reactive_app, WebDirectState, WebSurfaceController,
};
use nativeview_clipboard_web::{web_clipboard, web_clipboard_host_ops};
use wasm_bindgen::prelude::*;

use crate::app::ClipboardShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted Clipboard showcase alive.
#[wasm_bindgen]
pub struct WebClipboardShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebClipboardShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebClipboardShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI async completions synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone Clipboard showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_clipboard_showcase(container_id: &str) -> Result<WebClipboardShowcaseHandle, JsValue> {
    let (controller, direct) = mount_direct_reactive_app(
        "clipboard-showcase",
        container_id,
        vec![Box::new(web_clipboard_host_ops(web_clipboard()))],
        |_, _| Ok(None),
        None,
        ClipboardShowcaseApp::new,
    )?;
    Ok(WebClipboardShowcaseHandle { controller, direct })
}
