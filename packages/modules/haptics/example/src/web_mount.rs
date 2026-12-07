//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`start_surface_app_with_mode`) with `WebHaptics` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState`) and `HapticWebSystem` + `HapticsShowcaseApp`.

use std::sync::Arc;

use nativeview_abi::{NvHostCallbacks, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{
    next_web_surface_gen, start_surface_app_with_mode, DirectOpsEntry, MountMode, OwnedHostBridge,
    SurfaceRuntimeHooks, WebAppSession, WebDirectState, WebSurfaceController, DEFAULT_SURFACE_ID,
};
use nativeview_haptics::box_haptics_host_ops;
use nativeview_haptics_web::{HapticWebSystem, WebHaptics};
use wasm_bindgen::prelude::*;

use crate::app::HapticsShowcaseApp;

struct HapticsWebBridge {
    direct: Arc<WebDirectState>,
    force_ios_overlay: Option<bool>,
}

impl HapticsWebBridge {
    fn new(force_ios_overlay: Option<bool>) -> Self {
        let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
        let ops: Vec<Box<dyn DirectOpsEntry>> =
            vec![Box::new(box_haptics_host_ops(Arc::new(WebHaptics::default())))];
        Self {
            direct: WebDirectState::new(surface, ops),
            force_ios_overlay,
        }
    }
}

impl OwnedHostBridge for HapticsWebBridge {
    fn cancel_before_drop(&mut self) {
        self.direct.cancel_pending();
    }

    fn register_web_systems(&self, backend: &mut WebBackend) {
        let sys = match self.force_ios_overlay {
            Some(forced) => HapticWebSystem::with_ios_overlay_forced(forced),
            None => HapticWebSystem::new(),
        };
        backend.register_table_system(sys);
    }
}

/// Live handle returned to `web/index.html` keeping the mounted Haptics showcase alive.
#[wasm_bindgen]
pub struct WebHapticsShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebHapticsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebHapticsShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts the standalone Haptics showcase with optional forced iOS overlay mode (for tests).
pub fn mount_haptics_showcase_with_overlay(
    container_id: &str,
    force_ios_overlay: Option<bool>,
) -> Result<WebHapticsShowcaseHandle, JsValue> {
    let hooks = SurfaceRuntimeHooks {
        on_pre_boot_session: Some(Box::new(move |session, _| {
            let bridge = HapticsWebBridge::new(force_ios_overlay);
            let direct_env = bridge.direct.direct_env();
            let callbacks = NvHostCallbacks {
                host_ctx: core::ptr::null_mut(),
                invoke: None,
                channel_publish: None,
            };
            session.bind_owned_host_bridge(callbacks, direct_env, Box::new(bridge));
        })),
        ..SurfaceRuntimeHooks::default()
    };
    let controller = start_surface_app_with_mode(
        "haptics-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, HapticsShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;
    Ok(WebHapticsShowcaseHandle { controller })
}

/// Mounts the standalone Haptics showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_haptics_showcase(container_id: &str) -> Result<WebHapticsShowcaseHandle, JsValue> {
    mount_haptics_showcase_with_overlay(container_id, None)
}
