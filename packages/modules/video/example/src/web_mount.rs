//! Browser `wasm32` mount entrypoint wiring real `WebVideo` Direct-FFI (`0x001C`) and
//! `install_video_web` (`VideoWebSystem` `<video>`) via `start_surface_app_with_mode` +
//! `OwnedHostBridge` + `WebDirectState` + `WebHostDrainGuard`.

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
use nativeview_video_web::{
    install_video_web, subscribe_web_video, web_video, web_video_host_ops,
};
use wasm_bindgen::prelude::*;

use crate::app::VideoShowcaseApp;

struct VideoWebBridge {
    // Field order: drop the event subscription before dropping `WebDirectState`.
    event_subscription: Option<Box<dyn Any>>,
    direct: Arc<WebDirectState>,
}

impl OwnedHostBridge for VideoWebBridge {
    fn cancel_before_drop(&mut self) {
        self.event_subscription = None;
        self.direct.teardown();
    }

    fn register_web_systems(&self, backend: &mut WebBackend) {
        install_video_web(backend);
    }
}

/// Live handle returned to `web/index.html` keeping the mounted Video showcase alive.
#[wasm_bindgen]
pub struct WebVideoShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebVideoShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebVideoShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI push events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_direct_events(&self.direct);
    }
}

/// Mounts the standalone Video showcase inside DOM element `container_id`, wired to the
/// browser's live `WebVideo` Direct-FFI host and `VideoWebSystem` (`<video>`).
#[wasm_bindgen]
pub fn mount_video_showcase(container_id: &str) -> Result<WebVideoShowcaseHandle, JsValue> {
    let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
    let video = web_video();
    let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(web_video_host_ops(Arc::clone(&video)))];
    let direct = WebDirectState::new(surface, ops);
    let subscription = subscribe_web_video(&video, direct.event_sink(), surface)
        .map_err(|status| JsValue::from_str(&format!("subscribe_web_video failed: {status:?}")))?;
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
                Box::new(VideoWebBridge {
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
        "video-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, VideoShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;

    Ok(WebVideoShowcaseHandle { controller, direct })
}
