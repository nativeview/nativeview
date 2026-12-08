//! Browser `wasm32` mount entrypoint wiring `WebBackend`, `CameraWebSystem`, and `WebCamera`.

use core::ffi::c_void;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::{
    DirectOpsHeader, EventBatchBuf, FrameId, HostServiceId, InterfaceId, NV_DIRECT_ABI_VERSION,
    NvDirectCancelFn, NvDirectEventSink, NvDirectHostEnv, NvModStatus, OwnedHostOps, SurfaceId,
    SurfaceToken, sink_bytes,
};
use nativeview_backend_web::WebBackend;
use nativeview_camera::NvModCameraHostOps;
use nativeview_camera_web::{
    subscribe_web_camera, web_camera, web_camera_host_ops, CameraWebSystem, WebCamera,
    WebCameraEvents,
};
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_system_env::NvModSystemEnvHostOps;
use nativeview_system_env_web::{WebSystemEnv, WebSystemEnvHost, web_system_env_host_ops};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::{CameraDemoNvApp, create_camera_demo_app};

static NEXT_WEB_ASYNC_ID: AtomicU64 = AtomicU64::new(1);

struct PendingEvent {
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    payload: Vec<u8>,
}

struct PendingCompletion {
    local_req_id: u64,
    status: i32,
    payload: Vec<u8>,
}

struct AsyncSlotEntry {
    surface: SurfaceToken,
    local_req_id: u64,
    cancel_fn: Option<NvDirectCancelFn>,
    cancel_ctx: *mut c_void,
}

/// The demo's single surface.
const DEMO_SURFACE: SurfaceToken = SurfaceToken::new(SurfaceId::ROOT, 1);

/// Heap-pinned Direct-FFI runtime table for the standalone browser camera demo.
struct CameraWebRuntime {
    camera: Arc<WebCamera>,
    camera_events: RefCell<Option<WebCameraEvents>>,
    camera_ops: OwnedHostOps<NvModCameraHostOps>,
    system_env_ops: OwnedHostOps<NvModSystemEnvHostOps>,
    async_slots: RefCell<HashMap<u64, AsyncSlotEntry>>,
    completions: RefCell<VecDeque<PendingCompletion>>,
    events: RefCell<VecDeque<PendingEvent>>,
    session_weak: RefCell<Weak<RefCell<CameraWebSession>>>,
}

thread_local! {
    static ACTIVE_RUNTIME_PTR: RefCell<*mut CameraWebRuntime> = const { RefCell::new(core::ptr::null_mut()) };
}

fn trigger_session_pump(runtime: &CameraWebRuntime) {
    let Some(session) = runtime.session_weak.borrow().upgrade() else {
        return;
    };
    if let Ok(mut guard) = session.try_borrow_mut() {
        guard.pump_cycle();
        return;
    }
    let owner_key = Rc::as_ptr(&session) as usize;
    let weak = Rc::downgrade(&session);
    drop(session);
    nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
        if let Some(session) = weak.upgrade()
            && let Ok(mut guard) = session.try_borrow_mut()
        {
            guard.pump_cycle();
        }
    });
}

#[inline]
fn is_live_runtime_ptr(env_ctx: *mut c_void) -> bool {
    !env_ctx.is_null()
        && ACTIVE_RUNTIME_PTR.with(|c| *c.borrow() == env_ctx.cast::<CameraWebRuntime>())
}

unsafe extern "C" fn web_camera_resolve_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    if !is_live_runtime_ptr(env_ctx) {
        return core::ptr::null();
    }
    // SAFETY: `is_live_runtime_ptr` verified `env_ctx` is the active `CameraWebRuntime`.
    let rt = unsafe { &*(env_ctx as *const CameraWebRuntime) };
    let ptr = if rt.camera_ops.interface_id() == interface_id
        && rt.camera_ops.schema_hash() == schema_hash
    {
        rt.camera_ops.as_ptr().cast::<c_void>()
    } else if rt.system_env_ops.interface_id() == interface_id
        && rt.system_env_ops.schema_hash() == schema_hash
    {
        rt.system_env_ops.as_ptr().cast::<c_void>()
    } else {
        return core::ptr::null();
    };
    // SAFETY: `ptr` points to a host-ops table owned by `rt`.
    if unsafe { DirectOpsHeader::validate_prefix(ptr, interface_id, schema_hash, expected_size) } {
        ptr
    } else {
        core::ptr::null()
    }
}

unsafe extern "C" fn web_camera_alloc_slot(
    env_ctx: *mut c_void,
    surface: SurfaceToken,
    local_req_id: u64,
    cancel_fn: Option<NvDirectCancelFn>,
    cancel_ctx: *mut c_void,
) -> u64 {
    if !is_live_runtime_ptr(env_ctx) {
        return 0;
    }
    // SAFETY: `is_live_runtime_ptr` verified `env_ctx` is the active `CameraWebRuntime`.
    let rt = unsafe { &*(env_ctx as *const CameraWebRuntime) };
    let req_id = NEXT_WEB_ASYNC_ID.fetch_add(1, Ordering::Relaxed);
    rt.async_slots.borrow_mut().insert(
        req_id,
        AsyncSlotEntry {
            surface: surface.canonicalize(),
            local_req_id,
            cancel_fn,
            cancel_ctx,
        },
    );
    req_id
}

unsafe extern "C" fn web_camera_cancel_slot(env_ctx: *mut c_void, request_id: u64) -> i32 {
    if !is_live_runtime_ptr(env_ctx) {
        return NvModStatus::NotFound.as_i32();
    }
    // SAFETY: `is_live_runtime_ptr` verified `env_ctx` is the active `CameraWebRuntime`.
    let rt = unsafe { &*(env_ctx as *const CameraWebRuntime) };
    let Some(entry) = rt.async_slots.borrow_mut().remove(&request_id) else {
        return NvModStatus::NotFound.as_i32();
    };
    if let Some(cancel) = entry.cancel_fn {
        // SAFETY: `cancel_ctx` remains valid while `rt.camera_ops` is alive.
        unsafe { cancel(entry.cancel_ctx, entry.surface, request_id) };
    }
    NvModStatus::Ok.as_i32()
}

unsafe extern "C" fn web_camera_async_done(
    _user_ctx: *mut c_void,
    request_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let rt_ptr = ACTIVE_RUNTIME_PTR.with(|c| *c.borrow());
    if rt_ptr.is_null() {
        return;
    }
    // SAFETY: `ACTIVE_RUNTIME_PTR` is cleared in `Drop` strictly before freeing `CameraWebRuntime`.
    let rt = unsafe { &*rt_ptr };
    let Some(entry) = rt.async_slots.borrow_mut().remove(&request_id) else {
        return;
    };
    // SAFETY: Direct-FFI callee guarantees `(ptr, len)` is valid during this callback.
    let (final_status, payload) = match unsafe { sink_bytes(ptr, len) } {
        Some(bytes) => (status, bytes.to_vec()),
        None => (NvModStatus::Codec.as_i32(), Vec::new()),
    };
    rt.completions.borrow_mut().push_back(PendingCompletion {
        local_req_id: entry.local_req_id,
        status: final_status,
        payload,
    });
    trigger_session_pump(rt);
}

unsafe extern "C" fn web_camera_wake(env_ctx: *mut c_void) {
    if !is_live_runtime_ptr(env_ctx) {
        return;
    }
    // SAFETY: `is_live_runtime_ptr` verified `env_ctx` is the active `CameraWebRuntime`.
    let rt = unsafe { &*(env_ctx as *const CameraWebRuntime) };
    trigger_session_pump(rt);
}

unsafe extern "C" fn web_camera_emit_event(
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
    // SAFETY: `sink_ctx` points to `CameraWebRuntime`, whose `camera_events` subscription (the
    // only route here) drops with it.
    let rt = unsafe { &*(sink_ctx as *const CameraWebRuntime) };
    // SAFETY: Caller guarantees `(ptr, len)` is readable for the duration of the callback.
    let Some(bytes) = (unsafe { sink_bytes(ptr, len) }) else {
        return NvModStatus::Codec.as_i32();
    };
    rt.events.borrow_mut().push_back(PendingEvent {
        service_id,
        event_id,
        flags,
        payload: bytes.to_vec(),
    });
    trigger_session_pump(rt);
    NvModStatus::Ok.as_i32()
}

fn measure_viewport(window: &web_sys::Window) -> Viewport {
    let w = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(960.0) as f32;
    let h = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(820.0) as f32;
    Viewport {
        width: w.max(320.0),
        height: h.max(320.0),
        scale_factor: (window.device_pixel_ratio() as f32).max(1.0),
    }
}

struct CameraWebSession {
    frame_id: FrameId,
    app: Option<CameraDemoNvApp>,
    backend: WebBackend,
    window: web_sys::Window,
    resize_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
    theme_watcher: Option<nativeview_hybrid_web::EventSubscription>,
    raw_runtime: *mut CameraWebRuntime,
}

impl Drop for CameraWebSession {
    fn drop(&mut self) {
        self.theme_watcher.take();
        if let Some(cb) = self.resize_cb.take() {
            let _ = self
                .window
                .remove_event_listener_with_callback("resize", cb.as_ref().unchecked_ref());
        }
        self.backend.detach_dom();
        if let Some(mut app) = self.app.take() {
            app.bind_direct_host(None);
            // Drop `app` while `raw_runtime` is still live so `on_cleanup` can cancel pending
            // requests and close active sessions safely before `raw_runtime` is freed.
            drop(app);
        }
        ACTIVE_RUNTIME_PTR.with(|c| {
            if *c.borrow() == self.raw_runtime {
                *c.borrow_mut() = core::ptr::null_mut();
            }
        });
        if !self.raw_runtime.is_null() {
            // SAFETY: `raw_runtime` came from `Box::into_raw` and is now detached from `app` and TLS.
            let rt = unsafe { Box::from_raw(self.raw_runtime) };
            nativeview_camera::spec::CameraBackend::on_surface_teardown(&*rt.camera, DEMO_SURFACE);
            self.raw_runtime = core::ptr::null_mut();
            drop(rt);
        }
    }
}

impl CameraWebSession {
    fn commit_frame(&mut self) {
        let Some(app) = self.app.as_mut() else {
            return;
        };
        self.frame_id = self.frame_id.next();
        let _ = app
            .surface_mut()
            .commit_to(self.frame_id, &mut self.backend);
    }

    fn drain_camera_queues(&mut self) -> bool {
        let (Some(app), false) = (self.app.as_mut(), self.raw_runtime.is_null()) else {
            return false;
        };
        // SAFETY: `raw_runtime` stays valid for the lifetime of `CameraWebSession`.
        let rt = unsafe { &*self.raw_runtime };
        let completions: Vec<PendingCompletion> = rt.completions.borrow_mut().drain(..).collect();
        let events: Vec<PendingEvent> = rt.events.borrow_mut().drain(..).collect();
        let mut dirty = false;
        for done in completions {
            if app.dispatch_direct_completion(done.local_req_id, done.status, &done.payload) {
                dirty = true;
            }
        }
        for ev in events {
            if app.dispatch_direct_event(ev.service_id, ev.event_id, ev.flags, &ev.payload) {
                dirty = true;
            }
        }
        dirty
    }

    fn pump_cycle(&mut self) {
        let mut batch = EventBatchBuf::new();
        self.backend.drain_events(&mut batch);
        let dom_dirty = !batch.is_empty()
            && self
                .app
                .as_mut()
                .is_some_and(|app| app.dispatch_events(batch.as_validated()));
        let direct_dirty = self.drain_camera_queues();
        if dom_dirty || direct_dirty {
            self.commit_frame();
        }
    }
}

/// Live handle returned to `web/index.html` keeping the mounted browser demo alive.
#[wasm_bindgen]
pub struct WebCameraDemoHandle {
    session: Rc<RefCell<CameraWebSession>>,
}

#[wasm_bindgen]
impl WebCameraDemoHandle {
    pub fn pump(&self) {
        if let Ok(mut guard) = self.session.try_borrow_mut() {
            guard.pump_cycle();
        }
    }
}

/// Mounts [`crate::CameraDemoApp`] into `#<container_id>` using `WebBackend` + `CameraWebSystem`
/// + `WebCamera` (`getUserMedia`, photo capture, and `MediaRecorder` video recording).
#[wasm_bindgen]
pub fn start_camera_demo(container_id: &str) -> Result<WebCameraDemoHandle, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window unavailable"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("document unavailable"))?;
    let container = document
        .get_element_by_id(container_id)
        .ok_or_else(|| JsValue::from_str("mount container element not found"))?;

    let mut backend = WebBackend::mount_into(container);
    backend
        .table_registry_mut()
        .register(CameraWebSystem::new());
    backend.set_viewport(SurfaceId::ROOT, measure_viewport(&window));

    let camera = web_camera();
    let system_env = Arc::new(WebSystemEnv::default());
    let raw_runtime = Box::into_raw(Box::new(CameraWebRuntime {
        camera: Arc::clone(&camera),
        camera_events: RefCell::new(None),
        camera_ops: web_camera_host_ops(Arc::clone(&camera)),
        system_env_ops: web_system_env_host_ops(Arc::clone(&system_env)),
        async_slots: RefCell::new(HashMap::new()),
        completions: RefCell::new(VecDeque::new()),
        events: RefCell::new(VecDeque::new()),
        session_weak: RefCell::new(Weak::new()),
    }));
    ACTIVE_RUNTIME_PTR.with(|c| *c.borrow_mut() = raw_runtime);

    let env_ptr = raw_runtime.cast::<c_void>();
    let event_sink = NvDirectEventSink {
        sink_ctx: env_ptr,
        emit_fn: Some(web_camera_emit_event),
    };
    // SAFETY: `raw_runtime` was just allocated and stays alive until the session frees it.
    *unsafe { &*raw_runtime }.camera_events.borrow_mut() =
        subscribe_web_camera(&camera, event_sink, DEMO_SURFACE).ok();
    let theme_watcher = WebSystemEnvHost::subscribe(event_sink, SurfaceToken::NULL).ok();

    let env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: DEMO_SURFACE,
        env_ctx: env_ptr,
        get_host_ops: Some(web_camera_resolve_ops),
        alloc_async_slot: Some(web_camera_alloc_slot),
        cancel_async_slot: Some(web_camera_cancel_slot),
        async_done: Some(web_camera_async_done),
        wake: Some(web_camera_wake),
    };

    let mut app = create_camera_demo_app(SurfaceId::ROOT);
    app.bind_direct_host(Some(env));

    let frame_id = FrameId(1);
    if let Err(err) = app.surface_mut().commit_to(frame_id, &mut backend) {
        drop(theme_watcher);
        app.bind_direct_host(None);
        drop(app);
        ACTIVE_RUNTIME_PTR.with(|c| {
            if *c.borrow() == raw_runtime {
                *c.borrow_mut() = core::ptr::null_mut();
            }
        });
        // SAFETY: `raw_runtime` was just allocated above and detached from `app`, `camera`, and TLS.
        unsafe { drop(Box::from_raw(raw_runtime)) };
        return Err(JsValue::from_str(&format!(
            "initial camera frame commit failed: {err}"
        )));
    }

    let session = Rc::new(RefCell::new(CameraWebSession {
        frame_id,
        app: Some(app),
        backend,
        window: window.clone(),
        resize_cb: None,
        theme_watcher,
        raw_runtime,
    }));

    // SAFETY: `raw_runtime` is owned by `session` and alive here.
    *unsafe { &*raw_runtime }.session_weak.borrow_mut() = Rc::downgrade(&session);

    let weak_events = Rc::downgrade(&session);
    session.borrow_mut().backend.set_on_event(move || {
        if let Some(rc) = weak_events.upgrade()
            && let Ok(mut guard) = rc.try_borrow_mut()
        {
            guard.pump_cycle();
        }
    });

    let weak_resize = Rc::downgrade(&session);
    let resize_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        if let Some(rc) = weak_resize.upgrade()
            && let Ok(mut guard) = rc.try_borrow_mut()
        {
            let vp = measure_viewport(&guard.window);
            guard.backend.set_viewport(SurfaceId::ROOT, vp);
            guard.commit_frame();
        }
    });
    let _ = window.add_event_listener_with_callback("resize", resize_cb.as_ref().unchecked_ref());
    session.borrow_mut().resize_cb = Some(resize_cb);

    Ok(WebCameraDemoHandle { session })
}
