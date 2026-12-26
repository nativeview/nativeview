//! Browser `wasm32` mount entrypoints wiring `WebBackend` and [`DateTextWebSystem`]
//! for explicit mounting from `web/index.html` and deterministic headless
//! Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_date_text_web::DateTextWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;
use crate::state::REFERENCE_EPOCH_S;

fn register_live_date_text_web(reg: &mut WebTableRegistry) {
    reg.register(DateTextWebSystem::new());
}

fn register_pinned_date_text_web(reg: &mut WebTableRegistry) {
    reg.register(DateTextWebSystem::with_fixed_now(REFERENCE_EPOCH_S));
}

/// Live handle keeping a mounted browser `DateText` showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebDateTextShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebDateTextShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebDateTextShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` with a [`DateTextWebSystem`] that follows the clock.
#[wasm_bindgen]
pub fn start_date_text_showcase(container_id: &str) -> Result<WebDateTextShowcaseHandle, JsValue> {
    let now_s = (js_sys::Date::now() * 0.001) as i64;
    let controller = mount_reactive_app_with(
        move || ShowcaseApp::new().initial_anchor_s(now_s),
        container_id,
        register_live_date_text_web,
    )?;
    Ok(WebDateTextShowcaseHandle { controller })
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` pinned deterministically to [`REFERENCE_EPOCH_S`]
/// (`2024-02-29T14:05:09Z`) for zero-flake browser tests.
#[wasm_bindgen]
pub fn start_date_text_showcase_pinned(
    container_id: &str,
) -> Result<WebDateTextShowcaseHandle, JsValue> {
    let controller = mount_reactive_app_with(
        ShowcaseApp::new,
        container_id,
        register_pinned_date_text_web,
    )?;
    Ok(WebDateTextShowcaseHandle { controller })
}
