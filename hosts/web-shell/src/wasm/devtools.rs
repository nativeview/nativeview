//! Browser `wasm32` dev-only Elements & Styles DevTools dock (Mode B default + Mode A detached).
//!
//! Strictly gated under `feature = "dev"` so production Web WASM bundles ship zero DevTools bytes.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::wasm_hotreload::{ask_nv_dev, set_dev_status_listener};
use nativeview_backend_web_runtime::{
    MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession, WebSurfaceController,
    start_surface_app_with_mode,
};
use nativeview_devtools::{
    DevToolsCallbacks, DevToolsDockMode, DevToolsState, FnTransport, SharedTransport, SourceFn,
    build_devtools_app,
};
use nativeview_engine::Viewport;
use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse};
use nativeview_inspector_web::InspectorFlags;
use wasm_bindgen::prelude::*;

use crate::register_dev_web_systems;
use crate::wasm::shell::{WebAppController, set_inspector_flags_synced};

const DEVTOOLS_SURFACE_ID: u32 = 0xD700;

/// Mounted browser DevTools panel controller (isolated `WebAppSession` + `NodeStore`).
#[wasm_bindgen]
pub struct WebDevToolsController {
    inner: Rc<WebSurfaceController>,
    state: DevToolsState,
}

#[wasm_bindgen]
impl WebDevToolsController {
    /// Refreshes the element tree, warnings, and selected node details from the target app.
    pub fn refresh(&self) {
        self.run_state(|s| s.refresh());
    }

    /// Hit-tests the inspected app at logical viewport `(x, y)` and selects the resulting node.
    pub fn pick_at(&self, x: f32, y: f32) -> Option<u32> {
        self.run_state(|s| s.pick_at(x, y))
    }

    /// Switches the active dock mode (`"right"`, `"bottom"`, `"detached"`).
    pub fn set_dock_mode(&self, mode: &str) {
        if let Some(parsed) = DevToolsDockMode::parse(mode) {
            self.run_state(|s| s.set_dock_mode(parsed));
        }
    }

    /// Returns the live node count inside the isolated DevTools UI surface.
    pub fn node_count(&self) -> usize {
        self.inner.node_count()
    }

    /// Forwards a `nv dev` status/rollback message into the mounted DevTools panel.
    pub fn report_dev_status(&self, message: &str, is_error: bool) {
        self.run_state(|s| s.report_dev_status(message, is_error));
    }

    /// Unmounts the isolated DevTools surface cleanly.
    pub fn unmount(&self) {
        set_dev_status_listener(None);
        self.inner.unmount();
    }
}

impl WebDevToolsController {
    fn run_state<R>(&self, f: impl FnOnce(&DevToolsState) -> R) -> R {
        run_in_panel(&self.inner, || f(&self.state))
    }
}

/// Runs `f` in the reactive runtime of the panel, and draws what it changed.
fn run_in_panel<R>(panel: &WebSurfaceController, f: impl FnOnce() -> R) -> R {
    let mut f = Some(f);
    let res = panel
        .session()
        .borrow()
        .app()
        .as_any()
        .downcast_ref::<ReactiveWebApp>()
        .and_then(|rw| {
            let func = f.take()?;
            Some(rw.app().surface().run_in_runtime(func))
        });
    let out = res.unwrap_or_else(|| (f.expect("fallback closure"))());
    let _ = panel.pump_async_work();
    out
}

/// Asks `nv dev` over the connection of the page: the source is not in the browser. The answer comes
/// later, when `panel` may be gone.
fn ask_source(panel: Rc<RefCell<Weak<WebSurfaceController>>>) -> SourceFn {
    Rc::new(move |request, reply| {
        let error = |message: String| DevToolsResponse::Error { code: 503, message };
        let payload = match DevToolsRequest::Source(request).to_bytes() {
            Ok(payload) => payload,
            Err(e) => return reply(error(e.to_string())),
        };
        // Whoever comes first gets the reply: the answer, or the missing connection.
        let reply = Rc::new(Cell::new(Some(reply)));
        let (panel, later) = (panel.clone(), Rc::clone(&reply));
        let connected = ask_nv_dev(payload, move |bytes| {
            if let (Some(panel), Some(reply)) = (panel.borrow().upgrade(), later.take()) {
                let answer =
                    DevToolsResponse::from_bytes(&bytes).unwrap_or_else(|e| error(e.to_string()));
                run_in_panel(&panel, || reply(answer));
            }
        });
        if !connected && let Some(reply) = reply.take() {
            reply(error(
                "only `nv dev` can change the source, and this page is not connected to it"
                    .to_owned(),
            ));
        }
    })
}

/// Mounts the isolated DevTools UI inside `container_id`, inspecting `target` exclusively through
/// `NV_DEVTOOLS` binary requests (zero observer effect on `target`'s `NodeStore` or DOM).
#[wasm_bindgen]
pub fn mount_devtools_dock(
    target: &WebAppController,
    container_id: &str,
    dock_mode: Option<String>,
) -> Result<WebDevToolsController, JsValue> {
    let initial_dock = dock_mode
        .as_deref()
        .and_then(DevToolsDockMode::parse)
        .unwrap_or(DevToolsDockMode::Right);
    let target_session = target.inner_session();
    let transport: SharedTransport =
        Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
            let raw = match req.to_bytes() {
                Ok(b) => b,
                Err(e) => {
                    return DevToolsResponse::Error {
                        code: 400,
                        message: e.to_string(),
                    };
                }
            };
            let Ok(mut guard) = target_session.try_borrow_mut() else {
                return DevToolsResponse::Error {
                    code: 503,
                    message: "inspected web session busy".to_owned(),
                };
            };
            // Sync live Web DOM inspector overlay flags when requested over the protocol.
            if let DevToolsRequest::SetOverlay {
                flags: Some(bits), ..
            } = req
            {
                let _ = set_inspector_flags_synced(
                    &mut guard,
                    InspectorFlags::from_bits_truncate(*bits),
                );
            }
            let resp_bytes = guard.handle_devtools_request(&raw);
            DevToolsResponse::from_bytes(&resp_bytes).unwrap_or_else(|e| DevToolsResponse::Error {
                code: 500,
                message: e.to_string(),
            })
        })));

    let panel = Rc::new(RefCell::new(Weak::new()));
    let callbacks = DevToolsCallbacks {
        on_dock_change: Some(Rc::new(|mode: DevToolsDockMode| {
            notify_host_js("__nvOnDevToolsDockChange", JsValue::from_str(mode.as_str()));
        })),
        on_close: Some(Rc::new(|| {
            notify_host_js("__nvOnDevToolsClose", JsValue::UNDEFINED);
        })),
        source: Some(ask_source(Rc::clone(&panel))),
        has_dev_status_channel: true,
        ..DevToolsCallbacks::default()
    };

    let sid = SurfaceId::from_raw_or_null(DEVTOOLS_SURFACE_ID);
    let (dt_app, state) = build_devtools_app(sid, transport, initial_dock, callbacks);
    let rw = ReactiveWebApp::new(dt_app, |_| {}).with_backend_setup(register_dev_web_systems);

    let inner = Rc::new(start_surface_app_with_mode(
        "nv-devtools",
        sid,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |surface_id, backend, viewport| {
            WebAppSession::with_app(surface_id, Box::new(rw), backend, viewport)
        },
        SurfaceRuntimeHooks::default(),
    )?);
    *panel.borrow_mut() = Rc::downgrade(&inner);
    let panel_status = Rc::clone(&panel);
    let state_status = state.clone();
    set_dev_status_listener(Some(Rc::new(move |message: &str| {
        if let Some(p) = panel_status.borrow().upgrade() {
            run_in_panel(&p, || state_status.report_dev_status(message, false));
        }
    })));

    Ok(WebDevToolsController { inner, state })
}

fn notify_host_js(global_fn: &str, arg: JsValue) {
    let Some(win) = web_sys::window() else {
        return;
    };
    if let Ok(val) = js_sys::Reflect::get(&win, &JsValue::from_str(global_fn))
        && let Ok(func) = val.dyn_into::<js_sys::Function>()
    {
        let _ = func.call1(&win, &arg);
    }
}
