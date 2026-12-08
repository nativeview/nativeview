//! Browser `wasm32` mount entrypoint wiring `WebWebAuth` Direct-FFI (`OwnedHostBridge` +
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
use nativeview_web_auth_web::{web_web_auth, web_web_auth_host_ops};
use wasm_bindgen::prelude::*;

use crate::app::WebAuthShowcaseApp;

struct WebAuthWebBridge {
    direct: Arc<WebDirectState>,
}

impl OwnedHostBridge for WebAuthWebBridge {
    fn cancel_before_drop(&mut self) {
        self.direct.teardown();
    }
}

/// Live handle returned to `web/index.html` keeping the mounted WebAuth showcase alive.
#[wasm_bindgen]
pub struct WebAuthShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebAuthShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebAuthShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI async completions synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone WebAuth showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_web_auth_showcase(container_id: &str) -> Result<WebAuthShowcaseHandle, JsValue> {
    let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
    let ops: Vec<Box<dyn DirectOpsEntry>> =
        vec![Box::new(web_web_auth_host_ops(web_web_auth()))];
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
                Box::new(WebAuthWebBridge { direct: direct_pre }),
            );
        })),
        on_attach_guards: Some(Box::new(move |_win, _el, session, _suspended, _snap| {
            let guard = WebHostDrainGuard::install(Rc::new(direct_guard), Rc::downgrade(session));
            (vec![Box::new(guard)], None)
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let controller = start_surface_app_with_mode(
        "web-auth-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, WebAuthShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;

    Ok(WebAuthShowcaseHandle { controller, direct })
}
