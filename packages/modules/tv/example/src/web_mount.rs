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
use nativeview_tv::WebTvPlatform;
use nativeview_tv_web::{WebTvConfig, WebTvController};
use wasm_bindgen::prelude::*;

use crate::app::{TvRemoteBridge, TvShowcaseApp};

/// Live handle returned to `web/index.html` keeping the mounted TV showcase and its
/// `WebTvController` alive until dropped or replaced by a remount.
#[wasm_bindgen]
pub struct WebTvShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebTvShowcaseHandle {
    fn drop(&mut self) {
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
    let mut config = WebTvConfig::detect();
    config.gamepad = true;
    mount_tv_showcase_with_config(container_id, config)
}

/// Mounts the standalone TV showcase for a specific [`WebTvPlatform`] (useful for exercising
/// Tizen / webOS hardware remote `keyCode`s in headless Chrome tests).
pub fn mount_tv_showcase_for_platform(
    container_id: &str,
    platform: WebTvPlatform,
) -> Result<WebTvShowcaseHandle, JsValue> {
    let mut config = WebTvConfig::for_platform(platform);
    config.gamepad = true;
    mount_tv_showcase_with_config(container_id, config)
}

/// Mounts the standalone TV showcase with an explicit [`WebTvConfig`], installing
/// `WebTvController` on the live mounted [`WebBackend`] in `on_pre_boot_session` and
/// uninstalling it cleanly via `on_attach_guards`'s teardown callback (covering both `Drop`
/// and remount-before-drop without leaking listeners or Gamepad rAF loops).
pub fn mount_tv_showcase_with_config(
    container_id: &str,
    config: WebTvConfig,
) -> Result<WebTvShowcaseHandle, JsValue> {
    let remote_bridge = Rc::new(TvRemoteBridge::new());
    let bridge_for_view = Rc::clone(&remote_bridge);
    let installed_tv: Rc<RefCell<Option<WebTvController>>> = Rc::new(RefCell::new(None));
    let tv_pre_boot = Rc::clone(&installed_tv);
    let tv_guards = Rc::clone(&installed_tv);
    let bridge_for_guards = Rc::clone(&remote_bridge);
    let platform = config.platform;

    let hooks = SurfaceRuntimeHooks {
        on_pre_boot_session: Some(Box::new(move |session, _should_hydrate| {
            let tv = WebTvController::install(session.backend_mut(), config);
            *tv_pre_boot.borrow_mut() = Some(tv);
        })),
        on_attach_guards: Some(Box::new(move |_win, _el, session, _suspended, _snap| {
            let Some(tv) = tv_guards.borrow_mut().take() else {
                return (Vec::new(), None);
            };
            let session_for_action = Rc::downgrade(session);
            let bridge = Rc::clone(&bridge_for_guards);
            tv.set_action_handler(move |action, _node| {
                let handled = bridge.dispatch(action, platform);
                if handled
                    && let Some(session_rc) = session_for_action.upgrade()
                    && let Ok(mut guard) = session_rc.try_borrow_mut()
                {
                    let _ = guard.render_and_submit();
                }
                handled
            });

            let session_for_teardown = Rc::downgrade(session);
            let bridge_for_teardown = Rc::clone(&bridge_for_guards);
            let teardown: Box<dyn FnOnce()> = Box::new(move || {
                bridge_for_teardown.clear();
                if let Some(session_rc) = session_for_teardown.upgrade()
                    && let Ok(mut guard) = session_rc.try_borrow_mut()
                {
                    tv.uninstall(guard.backend_mut());
                } else {
                    tv.disable_gamepad();
                    tv.clear_action_handler();
                }
            });
            (Vec::new(), Some(teardown))
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let controller = match start_surface_app_with_mode(
        "tv-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveRuntimeApp::from_view(sid, move || {
                TvShowcaseApp::new().remote_bridge(Some(bridge_for_view))
            });
            WebAppSession::new_reactive(sid, app, |_| {}, backend, vp)
        },
        hooks,
    ) {
        Ok(controller) => controller,
        Err(err) => {
            remote_bridge.clear();
            if let Some(tv) = installed_tv.borrow_mut().take() {
                tv.disable_gamepad();
                tv.clear_action_handler();
            }
            return Err(err);
        }
    };

    Ok(WebTvShowcaseHandle { controller })
}
