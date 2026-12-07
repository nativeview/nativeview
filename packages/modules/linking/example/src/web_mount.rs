//! Browser `wasm32` mount entrypoint delegating to `nativeview-backend-web-runtime`
//! (`start_surface_app_with_mode`) with `WebLinking` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState`) and `LinkWebSystem` (`nv.link` -> `<a href target rel>`).

use std::sync::Arc;

use nativeview_abi::{NvHostCallbacks, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{
    next_web_surface_gen, start_surface_app_with_mode, DirectOpsEntry, MountMode, OwnedHostBridge,
    SurfaceRuntimeHooks, WebAppSession, WebDirectState, WebSurfaceController, DEFAULT_SURFACE_ID,
};
use nativeview_linking_web::{install_linking_web, web_linking_host_ops, WebLinking};
use wasm_bindgen::prelude::*;

use crate::app::LinkingShowcaseApp;

struct LinkingWebBridge {
    direct: Arc<WebDirectState>,
}

impl LinkingWebBridge {
    fn new() -> Self {
        let _ = WebLinking::install();
        let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
        let ops: Vec<Box<dyn DirectOpsEntry>> =
            vec![Box::new(web_linking_host_ops(Arc::new(WebLinking::default())))];
        Self {
            direct: WebDirectState::new(surface, ops),
        }
    }
}

impl OwnedHostBridge for LinkingWebBridge {
    fn cancel_before_drop(&mut self) {
        let _ = self.direct.cancel_pending();
        self.direct.notify_surface_teardown();
    }

    fn register_web_systems(&self, backend: &mut WebBackend) {
        install_linking_web(backend);
    }
}

/// Live handle returned to `web/index.html` keeping the mounted Linking showcase alive.
#[wasm_bindgen]
pub struct WebLinkingShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebLinkingShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebLinkingShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts the standalone Linking showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_linking_showcase(container_id: &str) -> Result<WebLinkingShowcaseHandle, JsValue> {
    let hooks = SurfaceRuntimeHooks {
        on_pre_boot_session: Some(Box::new(move |session, _| {
            let bridge = LinkingWebBridge::new();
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
        "linking-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, LinkingShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;
    Ok(WebLinkingShowcaseHandle { controller })
}
