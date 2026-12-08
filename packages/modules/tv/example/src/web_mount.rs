//! Browser `wasm32` mount entrypoint wiring `WebTvController` (`nativeview-tv-web`) with
//! spatial navigation, vendor remote key normalization, and Gamepad polling into
//! `nativeview-backend-web-runtime`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    start_surface_app_with_mode, MountMode, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, DEFAULT_SURFACE_ID,
};
use nativeview_tv_web::{WebTvConfig, WebTvController};
use wasm_bindgen::prelude::*;

use crate::app::TvShowcaseApp;

/// Live handle returned to `web/index.html` keeping the mounted TV showcase and its
/// `WebTvController` alive until dropped.
#[wasm_bindgen]
pub struct WebTvShowcaseHandle {
    controller: WebSurfaceController,
    tv: Option<WebTvController>,
}

impl Drop for WebTvShowcaseHandle {
    fn drop(&mut self) {
        if let Some(tv) = self.tv.take() {
            tv.disable_gamepad();
            tv.clear_action_handler();
        }
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebTvShowcaseHandle {
    /// Flushes queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts the standalone TV showcase inside DOM element `container_id` with an active
/// `WebTvController` (auto-detecting platform remote keys and enabling Gamepad polling).
#[wasm_bindgen]
pub fn mount_tv_showcase(container_id: &str) -> Result<WebTvShowcaseHandle, JsValue> {
    let installed_tv: Rc<RefCell<Option<WebTvController>>> = Rc::new(RefCell::new(None));
    let tv_slot = Rc::clone(&installed_tv);

    let controller = start_surface_app_with_mode(
        "tv-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, mut backend, vp| {
            let mut config = WebTvConfig::detect();
            config.gamepad = true;
            let tv = WebTvController::install(&mut backend, config);
            *tv_slot.borrow_mut() = Some(tv);
            let app = ReactiveRuntimeApp::from_view(sid, TvShowcaseApp::new);
            WebAppSession::new_reactive(sid, app, |_| {}, backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;

    let tv = installed_tv.borrow_mut().take();
    Ok(WebTvShowcaseHandle { controller, tv })
}
