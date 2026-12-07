//! Browser `wasm32` mount entrypoint wiring `BrowserStorage` (`window.localStorage`) plus
//! `OwnedHostBridge` + `WebDirectState` into `nativeview-backend-web-runtime`.

use std::sync::Arc;

use nativeview_abi::{NvHostCallbacks, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    next_web_surface_gen, start_surface_app_with_mode, MountMode, OwnedHostBridge,
    SurfaceRuntimeHooks, WebAppSession, WebDirectState, WebSurfaceController, DEFAULT_SURFACE_ID,
};
use nativeview_storage::StorageBackend;
use nativeview_storage_web::{BrowserStorage, DEFAULT_STORAGE_KEY_PREFIX};
use wasm_bindgen::prelude::*;

use crate::app::StorageShowcaseApp;
use crate::state::StorageBackendHandle;

struct StorageWebBridge {
    direct: Arc<WebDirectState>,
}

impl StorageWebBridge {
    fn new() -> Self {
        let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
        Self {
            direct: WebDirectState::new(surface, Vec::new()),
        }
    }
}

impl OwnedHostBridge for StorageWebBridge {
    fn cancel_before_drop(&mut self) {
        let _ = self.direct.cancel_pending();
        self.direct.notify_surface_teardown();
    }
}

/// Live handle returned to `web/index.html` keeping the mounted Storage showcase alive.
#[wasm_bindgen]
pub struct WebStorageShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebStorageShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebStorageShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts the standalone Storage showcase inside DOM element `container_id` with an explicit
/// `localStorage` key prefix (allowing isolated test prefixes without polluting app keys).
pub fn mount_storage_showcase_with_prefix(
    container_id: &str,
    key_prefix: &str,
) -> Result<WebStorageShowcaseHandle, JsValue> {
    let storage: Arc<dyn StorageBackend> = Arc::new(BrowserStorage::with_prefix(key_prefix));
    let handle_ctx = StorageBackendHandle::new(storage);
    let hooks = SurfaceRuntimeHooks {
        on_pre_boot_session: Some(Box::new(|session, _| {
            let bridge = StorageWebBridge::new();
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
        "storage-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveRuntimeApp::from_view(sid, StorageShowcaseApp::new)
                .with_context(handle_ctx);
            WebAppSession::new_reactive(sid, app, |_| {}, backend, vp)
        },
        hooks,
    )?;

    Ok(WebStorageShowcaseHandle { controller })
}

/// Mounts the standalone Storage showcase inside DOM element `container_id` using the default
/// `BrowserStorage` (`window.localStorage`) prefix.
#[wasm_bindgen]
pub fn mount_storage_showcase(container_id: &str) -> Result<WebStorageShowcaseHandle, JsValue> {
    mount_storage_showcase_with_prefix(container_id, DEFAULT_STORAGE_KEY_PREFIX)
}
