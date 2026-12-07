//! Browser `wasm32` mount entrypoint wiring `WebClipboard` Direct-FFI (`OwnedHostBridge` +
//! `WebDirectState` + `WebHostDrainGuard`) into `nativeview-backend-web-runtime`.

use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{NvHostCallbacks, NvHostEventBatchBuilder, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    next_web_surface_gen, start_surface_app_with_mode, DirectOpsEntry, MountMode, OwnedHostBridge,
    SurfaceRuntimeHooks, WebAppSession, WebDirectCompletion, WebDirectEvent, WebDirectState,
    WebHostDrainBackend, WebHostDrainGuard, WebSurfaceController, DEFAULT_SURFACE_ID,
};
use nativeview_clipboard_web::{web_clipboard, web_clipboard_host_ops};
use wasm_bindgen::prelude::*;

use crate::app::ClipboardShowcaseApp;

fn teardown_direct_state(direct: &WebDirectState) {
    direct.set_on_ready(None);
    let _ = direct.cancel_pending();
    direct.notify_surface_teardown();
}

struct ClipboardWebBridge {
    direct: Arc<WebDirectState>,
}

impl OwnedHostBridge for ClipboardWebBridge {
    fn cancel_before_drop(&mut self) {
        teardown_direct_state(&self.direct);
    }
}

struct ClipboardDrainBackend {
    direct: Arc<WebDirectState>,
}

impl WebHostDrainBackend for ClipboardDrainBackend {
    fn owner_key(&self) -> usize {
        Arc::as_ptr(&self.direct) as usize
    }

    fn drain_into_session(
        &self,
        session: &mut WebAppSession,
        _batch_builder: &mut NvHostEventBatchBuilder,
        completions: &mut Vec<WebDirectCompletion>,
        events: &mut Vec<WebDirectEvent>,
    ) -> bool {
        let count = self.direct.drain_into(completions, events);
        if count > 0 {
            let _ = session.dispatch_direct_items(completions, events);
        }
        self.direct.has_queued()
    }

    fn install_wakes(&self, schedule: Arc<dyn Fn() + Send + Sync>) {
        self.direct.set_on_ready(Some(schedule));
    }

    fn clear_wakes_and_cancel(&self) {
        teardown_direct_state(&self.direct);
    }
}

/// Live handle returned to `web/index.html` keeping the mounted Clipboard showcase alive.
#[wasm_bindgen]
pub struct WebClipboardShowcaseHandle {
    controller: WebSurfaceController,
    direct: Arc<WebDirectState>,
}

impl Drop for WebClipboardShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebClipboardShowcaseHandle {
    /// Flushes queued DOM events and ready Direct-FFI async completions synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
        if self.direct.has_queued()
            && let Ok(mut session) = self.controller.session().try_borrow_mut()
        {
            let mut completions = Vec::new();
            let mut events = Vec::new();
            if self.direct.drain_into(&mut completions, &mut events) > 0 {
                let _ = session.dispatch_direct_items(&completions, &events);
            }
        }
    }
}

/// Mounts the standalone Clipboard showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_clipboard_showcase(container_id: &str) -> Result<WebClipboardShowcaseHandle, JsValue> {
    let surface = SurfaceToken::new(DEFAULT_SURFACE_ID, next_web_surface_gen());
    let ops: Vec<Box<dyn DirectOpsEntry>> =
        vec![Box::new(web_clipboard_host_ops(web_clipboard()))];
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
                Box::new(ClipboardWebBridge { direct: direct_pre }),
            );
        })),
        on_attach_guards: Some(Box::new(move |_win, _el, session, _suspended, _snap| {
            let guard = WebHostDrainGuard::install(
                Rc::new(ClipboardDrainBackend {
                    direct: direct_guard,
                }),
                Rc::downgrade(session),
            );
            (vec![Box::new(guard)], None)
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let controller = start_surface_app_with_mode(
        "clipboard-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, ClipboardShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;

    Ok(WebClipboardShowcaseHandle { controller, direct })
}
