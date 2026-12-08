//! Browser `wasm32` mount entrypoints wiring `WebBackend`, [`DateTextWebSystem`], and
//! [`DateTextTickHook`] for explicit mounting from `web/index.html` and deterministic headless
//! Chrome tests.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_date_text::DateTextTickHook;
use nativeview_date_text_web::DateTextWebSystem;
use nativeview_engine::{TickPriority, WallClock};
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;
use crate::state::REFERENCE_EPOCH_S;

fn browser_now_epoch_ms(_monotonic_ms: u64) -> i64 {
    js_sys::Date::now() as i64
}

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

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using live wall-clock [`DateTextWebSystem`] and
/// [`DateTextTickHook`].
#[wasm_bindgen]
pub fn start_date_text_showcase(container_id: &str) -> Result<WebDateTextShowcaseHandle, JsValue> {
    let now_s = (js_sys::Date::now() * 0.001) as i64;
    let controller = mount_reactive_app_with(
        move || ShowcaseApp::new().initial_anchor_s(now_s),
        container_id,
        register_live_date_text_web,
    )?;
    if let Ok(mut session) = controller.session().try_borrow_mut() {
        let hook = DateTextTickHook::with_wall_clock(WallClock::custom(browser_now_epoch_ms));
        let _ = session.add_tick_hook_with_priority(TickPriority::TIMER, Box::new(hook));
    }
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
