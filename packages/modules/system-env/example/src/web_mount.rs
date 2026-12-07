//! Browser `wasm32` mount entrypoint wiring real `WebSystemEnv` (`matchMedia`, `devicePixelRatio`,
//! `navigator.language`, `Intl`) over Direct-FFI (`OwnedHostBridge` + `WebDirectState` +
//! `WebHostDrainGuard`) into `nativeview-backend-web-runtime`.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{NvHostCallbacks, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    next_web_surface_gen, start_surface_app_with_mode, DirectOpsEntry, MountMode, OwnedHostBridge,
    SurfaceRuntimeHooks, WebAppSession, WebDirectState, WebHostDrainGuard, WebSurfaceController,
    DEFAULT_SURFACE_ID,
};
use nativeview_system_env_web::{web_system_env_host_ops, WebSystemEnv, WebSystemEnvHost};
use wasm_bindgen::prelude::*;

use crate::app::SystemEnvShowcaseApp;

struct SystemEnvWebBridge {
    // Field order: drop the event subscription before dropping `WebDirectState`.
    event_subscription: Option<Box<dyn Any>>,
    direct: Arc<WebDirectState>,
}

impl OwnedHostBridge for SystemEnvWebBridge {
    fn cancel_before_drop(&mut self) {
        self.event_subscription = None;
        self.direct.teardown();
    }
}

/// Live handle returned to `web/index.html` keeping the mounted System Env showcase alive.
#[wasm_bindgen]
pub struct WebSystemEnvShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebSystemEnvShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebSystemEnvShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI push events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone System Env showcase inside DOM element `container_id`, wired to the
/// browser's live `WebSystemEnv` Direct-FFI provider.
#[wasm_bindgen]
pub fn mount_system_env_showcase(
    container_id: &str,
) -> Result<WebSystemEnvShowcaseHandle, JsValue> {
    let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
    let env_host = Arc::new(WebSystemEnv::default());
    let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(web_system_env_host_ops(env_host))];
    let direct = WebDirectState::new(surface, ops);
    let subscription = WebSystemEnvHost::subscribe(direct.event_sink(), surface).map_err(|status| {
        JsValue::from_str(&format!("WebSystemEnvHost::subscribe failed: {status:?}"))
    })?;
    let event_subscription = Some(Box::new(subscription) as Box<dyn Any>);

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
                Box::new(SystemEnvWebBridge {
                    event_subscription,
                    direct: direct_pre,
                }),
            );
        })),
        on_attach_guards: Some(Box::new(move |_win, _el, session, _suspended, _snap| {
            let guard = WebHostDrainGuard::install(Rc::new(direct_guard), Rc::downgrade(session));
            (vec![Box::new(guard)], None)
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let controller = start_surface_app_with_mode(
        "system-env-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, SystemEnvShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;

    Ok(WebSystemEnvShowcaseHandle { controller, direct })
}
