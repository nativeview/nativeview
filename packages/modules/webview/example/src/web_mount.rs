//! Browser `wasm32` mount entrypoint wiring real `WebWebView` Direct-FFI (`0x001B`) and
//! `install_webview_web` (`WebViewWebSystem` sandboxed `<iframe>`) via
//! `start_surface_app_with_mode` + `OwnedHostBridge` + `WebDirectState` + `WebHostDrainGuard`.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{NvHostCallbacks, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{
    next_web_surface_gen, start_surface_app_with_mode, DirectOpsEntry, MountMode, OwnedHostBridge,
    SurfaceRuntimeHooks, WebAppSession, WebDirectState, WebHostDrainGuard, WebSurfaceController,
    DEFAULT_SURFACE_ID,
};
use nativeview_webview_web::{
    install_webview_web, subscribe_web_web_view, web_web_view, web_web_view_host_ops,
};
use wasm_bindgen::prelude::*;

use crate::app::WebViewShowcaseApp;

struct WebViewWebBridge {
    // Field order: drop the event subscription before dropping `WebDirectState`.
    event_subscription: Option<Box<dyn Any>>,
    direct: Arc<WebDirectState>,
}

impl OwnedHostBridge for WebViewWebBridge {
    fn cancel_before_drop(&mut self) {
        self.event_subscription = None;
        self.direct.teardown();
    }

    fn register_web_systems(&self, backend: &mut WebBackend) {
        install_webview_web(backend);
    }
}

/// Live handle returned to `web/index.html` keeping the mounted WebView showcase alive.
#[wasm_bindgen]
pub struct WebWebViewShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebWebViewShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebWebViewShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI completions/push events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone WebView showcase inside DOM element `container_id`, wired to the
/// browser's live `WebWebView` Direct-FFI host and `WebViewWebSystem` (`<iframe>`).
#[wasm_bindgen]
pub fn mount_webview_showcase(container_id: &str) -> Result<WebWebViewShowcaseHandle, JsValue> {
    let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
    let webview = web_web_view();
    let ops: Vec<Box<dyn DirectOpsEntry>> =
        vec![Box::new(web_web_view_host_ops(Arc::clone(&webview)))];
    let direct = WebDirectState::new(surface, ops);
    let subscription = subscribe_web_web_view(&webview, direct.event_sink(), surface)
        .map_err(|status| JsValue::from_str(&format!("subscribe_web_web_view failed: {status:?}")))?;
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
                Box::new(WebViewWebBridge {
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
        "webview-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, WebViewShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;

    Ok(WebWebViewShowcaseHandle { controller, direct })
}
