//! Lightweight `wasm32` browser DOM mount entry for `nativeview-example-app-scene-demo`.
//!
//! Wires `WebBackend::mount_into`, `WebAppScene` (DOM `[popover]`, Document PiP, MV3 extension
//! action badge / `navigator.setAppBadge`), `WebDesktopMenu`, direct event routing (`set_event_sink`),
//! `SharedAtom` wake scheduling (`SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME`), and live browser
//! window resize tracking.
//!
//! Note: `WebAppScene` creates browser child containers (`window.open`, `documentPictureInPicture`,
//! and DOM `[popover]`) and emits lifecycle/state/display events back into this mounted surface;
//! full multi-window VDOM child mounting lives in `hosts/web-shell`.

use core::ffi::c_void;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use nativeview_abi::{
    DirectOpsHeader, EventBatchBuf, FrameId, HostServiceId, InterfaceId,
    METHOD_WINDOW_REQUEST_FRAME, NV_DIRECT_ABI_VERSION, NvBufferSlice, NvDirectEventSink,
    NvDirectHostEnv, NvHostCallbacks, NvMapEntry, NvModStatus, NvPropsRef, NvStrSlice, NvValue,
    OwnedHostOps, SERVICE_WINDOW, SurfaceId, SurfaceToken, sink_bytes,
};
use nativeview_app::ReactiveMultiSurfaceNvApp;
use nativeview_app_scene::{NvModAppSceneHostOps, box_app_scene_host_ops};
use nativeview_app_scene_web::WebAppScene;
use nativeview_backend_web::WebBackend;
use nativeview_desktop_menu::{NvModDesktopMenuHostOps, box_desktop_menu_host_ops};
use nativeview_desktop_menu_web::WebDesktopMenu;
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::AppSceneDemoApp;

struct PendingDirectEvent {
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    payload: Vec<u8>,
}

/// Heap-pinned Direct-FFI ops & callback state allocated via `Box::into_raw` and freed strictly
/// after `app.bind_direct_host(None)` and `app.bind_host(None)` in `WebDemoSession::drop`.
struct DemoWebOps {
    app_scene_backend: Arc<WebAppScene>,
    app_scene: OwnedHostOps<NvModAppSceneHostOps>,
    desktop_menu: OwnedHostOps<NvModDesktopMenuHostOps>,
    pending_events: RefCell<VecDeque<PendingDirectEvent>>,
    session_weak: RefCell<Weak<RefCell<WebDemoSession>>>,
}

unsafe extern "C" fn resolve_demo_web_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    if env_ctx.is_null() {
        return core::ptr::null();
    }
    // SAFETY: `env_ctx` is a stable `Box::into_raw` pointer owned by `WebDemoSession` and freed
    // strictly after `app.bind_direct_host(None)` in `Drop`.
    let ops = unsafe { &*(env_ctx as *const DemoWebOps) };
    let candidate = if ops.app_scene.interface_id() == interface_id
        && ops.app_scene.schema_hash() == schema_hash
    {
        ops.app_scene.as_ptr().cast::<c_void>()
    } else if ops.desktop_menu.interface_id() == interface_id
        && ops.desktop_menu.schema_hash() == schema_hash
    {
        ops.desktop_menu.as_ptr().cast::<c_void>()
    } else {
        return core::ptr::null();
    };
    // SAFETY: `candidate` points to an `OwnedHostOps` header owned by `ops`.
    if unsafe {
        DirectOpsHeader::validate_prefix(candidate, interface_id, schema_hash, expected_size)
    } {
        candidate
    } else {
        core::ptr::null()
    }
}

unsafe extern "C" fn emit_demo_web_event(
    sink_ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    if sink_ctx.is_null() {
        return NvModStatus::NotFound.as_i32();
    }
    // SAFETY: `sink_ctx` points to the pinned `DemoWebOps` kept alive until `app_scene_backend.set_event_sink(None)` in `Drop`.
    let ops = unsafe { &*(sink_ctx as *const DemoWebOps) };
    // SAFETY: Caller guarantees `(ptr, len)` is readable for the duration of the callback.
    let Some(bytes) = (unsafe { sink_bytes(ptr, len) }) else {
        return NvModStatus::Codec.as_i32();
    };
    ops.pending_events
        .borrow_mut()
        .push_back(PendingDirectEvent {
            service_id,
            event_id,
            flags,
            payload: bytes.to_vec(),
        });
    if let Some(rc) = ops.session_weak.borrow().upgrade() {
        schedule_demo_pump(rc);
    }
    NvModStatus::Ok.as_i32()
}

unsafe extern "C" fn invoke_demo_web_host(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    _req_id: u64,
    _payload: NvBufferSlice,
    _out_buf: *mut u8,
    _out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if service_id == SERVICE_WINDOW && method_id == METHOD_WINDOW_REQUEST_FRAME {
        if !host_ctx.is_null() {
            // SAFETY: `host_ctx` points to the pinned `DemoWebOps` cleared via `app.bind_host(None)` before free.
            let ops = unsafe { &*(host_ctx as *const DemoWebOps) };
            if let Some(rc) = ops.session_weak.borrow().upgrade() {
                schedule_demo_pump(rc);
            }
        }
        if !out_len.is_null() {
            // SAFETY: Caller provides a valid writable pointer when non-null.
            unsafe { *out_len = 0 };
        }
        return 0;
    }
    -2
}

fn schedule_demo_pump(session: Rc<RefCell<WebDemoSession>>) {
    if let Ok(mut guard) = session.try_borrow_mut() {
        guard.pump_all();
        return;
    }
    let owner_key = Rc::as_ptr(&session) as usize;
    let weak = Rc::downgrade(&session);
    drop(session);
    nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
        if let Some(session) = weak.upgrade()
            && let Ok(mut guard) = session.try_borrow_mut()
        {
            guard.pump_all();
        }
    });
}

fn read_browser_viewport(window: &web_sys::Window) -> Viewport {
    let width = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(380.0) as f32;
    let height = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(420.0) as f32;
    let scale_factor = window.device_pixel_ratio() as f32;
    Viewport {
        width: width.max(280.0),
        height: height.max(200.0),
        scale_factor: scale_factor.max(1.0),
    }
}

struct WebDemoSession {
    surface_key: String,
    frame_id: FrameId,
    app: ReactiveMultiSurfaceNvApp<AppSceneDemoApp>,
    backend: WebBackend,
    window: web_sys::Window,
    resize_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
    // Stable raw pointer allocated via `Box::into_raw`; never moved after creation and freed
    // strictly after unbinding `app` and `app_scene_backend` in `Drop`.
    raw_ops: *mut DemoWebOps,
}

impl Drop for WebDemoSession {
    fn drop(&mut self) {
        if let Some(cb) = self.resize_cb.take() {
            let _ = self
                .window
                .remove_event_listener_with_callback("resize", cb.as_ref().unchecked_ref());
        }
        self.backend.detach_dom();
        self.app.bind_direct_host(None);
        self.app.bind_host(None);
        if !self.raw_ops.is_null() {
            // SAFETY: `raw_ops` came from `Box::into_raw` in `start_app_scene_demo`; all host
            // callbacks and event sinks referencing it are detached before freeing it.
            let ops = unsafe { Box::from_raw(self.raw_ops) };
            ops.app_scene_backend.set_event_sink(None);
            self.raw_ops = core::ptr::null_mut();
            drop(ops);
        }
    }
}

impl WebDemoSession {
    fn commit_next_frame(&mut self) {
        self.frame_id = self.frame_id.next();
        let _ = self
            .app
            .surface_mut()
            .commit_to(self.frame_id, &mut self.backend);
    }

    fn drain_direct_events(&mut self) -> bool {
        if self.raw_ops.is_null() {
            return false;
        }
        // SAFETY: `raw_ops` remains valid for the lifetime of `WebDemoSession`.
        let drained: Vec<PendingDirectEvent> = unsafe { &*self.raw_ops }
            .pending_events
            .borrow_mut()
            .drain(..)
            .collect();
        let mut changed = false;
        for ev in drained {
            if self
                .app
                .dispatch_direct_event(ev.service_id, ev.event_id, ev.flags, &ev.payload)
            {
                changed = true;
            }
        }
        changed
    }

    fn pump_all(&mut self) {
        let mut events = EventBatchBuf::new();
        self.backend.drain_events(&mut events);
        let dom_changed = !events.is_empty() && self.app.dispatch_events(events.as_validated());
        let direct_changed = self.drain_direct_events();
        let atom_changed = self.app.surface_mut().poll_work(std::task::Waker::noop());
        if dom_changed || direct_changed || atom_changed {
            self.commit_next_frame();
        }
    }

    fn on_window_resize(&mut self) {
        let vp = read_browser_viewport(&self.window);
        self.backend.set_viewport(SurfaceId::ROOT, vp);
        self.commit_next_frame();
    }
}

/// Live handle returned to JS (`popup.js` / `index.html`) owning the mounted demo session.
#[wasm_bindgen]
pub struct WebDemoHandle {
    session: Rc<RefCell<WebDemoSession>>,
}

#[wasm_bindgen]
impl WebDemoHandle {
    #[wasm_bindgen(getter)]
    pub fn surface_key(&self) -> String {
        self.session.borrow().surface_key.clone()
    }

    pub fn pump(&self) {
        if let Ok(mut guard) = self.session.try_borrow_mut() {
            guard.pump_all();
        }
    }
}

/// Mounts `AppSceneDemoApp` into `#<container_id>` on `wasm32` using `WebBackend`,
/// `WebAppScene`, and `WebDesktopMenu`.
#[wasm_bindgen]
pub fn start_app_scene_demo(
    container_id: &str,
    surface_key: &str,
) -> Result<WebDemoHandle, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window unavailable"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("document unavailable"))?;
    let container = document
        .get_element_by_id(container_id)
        .ok_or_else(|| JsValue::from_str("mount container element not found"))?;

    let mut backend = WebBackend::mount_into(container);
    backend.set_viewport(SurfaceId::ROOT, read_browser_viewport(&window));

    let app_scene = Arc::new(WebAppScene::new());
    let desktop_menu = Arc::new(WebDesktopMenu::new());
    let raw_ops = Box::into_raw(Box::new(DemoWebOps {
        app_scene_backend: Arc::clone(&app_scene),
        app_scene: box_app_scene_host_ops(Arc::clone(&app_scene)),
        desktop_menu: box_desktop_menu_host_ops(desktop_menu),
        pending_events: RefCell::new(VecDeque::new()),
        session_weak: RefCell::new(Weak::new()),
    }));
    let env_ptr = raw_ops.cast::<c_void>();
    app_scene.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: env_ptr,
        emit_fn: Some(emit_demo_web_event),
    }));

    let env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        env_ctx: env_ptr,
        get_host_ops: Some(resolve_demo_web_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };

    let mut app = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    let key_entries = [NvMapEntry {
        key: NvStrSlice::from_str("surface_key"),
        value: NvValue::from_str(surface_key),
    }];
    // SAFETY: `key_entries` is valid for the synchronous `set_props` call.
    let _ = app.set_props(unsafe { NvPropsRef::from_slice(&key_entries) });
    app.bind_host(Some(NvHostCallbacks {
        host_ctx: env_ptr,
        invoke: Some(invoke_demo_web_host),
        channel_publish: None,
    }));
    app.bind_direct_host(Some(env));

    let frame_id = FrameId(1);
    if let Err(err) = app.surface_mut().commit_to(frame_id, &mut backend) {
        app.bind_direct_host(None);
        app.bind_host(None);
        app_scene.set_event_sink(None);
        // SAFETY: `raw_ops` was just created above and is now detached from `app` and `app_scene`.
        unsafe { drop(Box::from_raw(raw_ops)) };
        return Err(JsValue::from_str(&format!(
            "initial frame commit failed: {err}"
        )));
    }

    let session = Rc::new(RefCell::new(WebDemoSession {
        surface_key: surface_key.to_owned(),
        frame_id,
        app,
        backend,
        window: window.clone(),
        resize_cb: None,
        raw_ops,
    }));

    // SAFETY: `raw_ops` is owned by `session` and valid while `session` is alive.
    *unsafe { &*raw_ops }.session_weak.borrow_mut() = Rc::downgrade(&session);

    let weak_events = Rc::downgrade(&session);
    session.borrow_mut().backend.set_on_event(move || {
        if let Some(rc) = weak_events.upgrade() {
            schedule_demo_pump(rc);
        }
    });

    let weak_resize = Rc::downgrade(&session);
    let resize_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        if let Some(rc) = weak_resize.upgrade()
            && let Ok(mut guard) = rc.try_borrow_mut()
        {
            guard.on_window_resize();
        }
    });
    let _ = window.add_event_listener_with_callback("resize", resize_cb.as_ref().unchecked_ref());
    session.borrow_mut().resize_cb = Some(resize_cb);

    Ok(WebDemoHandle { session })
}
