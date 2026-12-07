//! Browser `wasm32` mount entrypoint wiring `WebNotifications` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState` + `WebHostDrainGuard`) into `nativeview-backend-web-runtime`.

use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{NvHostCallbacks, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    next_web_surface_gen, start_surface_app_with_mode, DirectOpsEntry, MountMode, OwnedHostBridge,
    SurfaceRuntimeHooks, WebAppSession, WebDirectState, WebHostDrainGuard, WebSurfaceController,
    DEFAULT_SURFACE_ID,
};
use nativeview_notifications_web::{web_notifications, web_notifications_host_ops};
use wasm_bindgen::prelude::*;

use crate::app::NotificationsShowcaseApp;

struct NotificationsWebBridge {
    direct: Arc<WebDirectState>,
}

impl OwnedHostBridge for NotificationsWebBridge {
    fn cancel_before_drop(&mut self) {
        self.direct.teardown();
    }
}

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
    let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
    let ops: Vec<Box<dyn DirectOpsEntry>> =
        vec![Box::new(web_notifications_host_ops(web_notifications()))];
    let direct = WebDirectState::new(surface, ops);

    let direct_pre = Arc::clone(&direct);
    let direct_guard = Arc::clone(&direct);
    let hooks = SurfaceRuntimeHooks {
        on_pre_boot_session: Some(Box::new(move |session, _| {
            let direct_env = direct_pre.direct_env();
            let callbacks = NvHostCallbacks {
                host_ctx: core::ptr::null_mut(),
                invoke: None,
                channel_publish: None,
            };
            session.bind_owned_host_bridge(
                callbacks,
                direct_env,
                Box::new(NotificationsWebBridge { direct: direct_pre }),
            );
        })),
        on_attach_guards: Some(Box::new(move |_win, _el, session, _suspended, _snap| {
            let guard = WebHostDrainGuard::install(Rc::new(direct_guard), Rc::downgrade(session));
            (vec![Box::new(guard)], None)
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let controller = start_surface_app_with_mode(
        "notifications-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, NotificationsShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;

    Ok(WebNotificationsShowcaseHandle { controller, direct })
}
