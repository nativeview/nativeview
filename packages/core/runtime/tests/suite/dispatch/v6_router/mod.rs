//! Runtime ABI v6 `RuntimeHostRouter` contract tests:
//! - Cross-thread `complete_host_request` / `push_host_event` / `publish_host_channel`
//! - Central `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME -> WakeBridge`
//! - Staged `cdylib` reload (`load_app_module`) `bind_host(None)`-before-destroy + stale
//!   `owner_tag` drop isolation so Gen 2 never receives Gen 1's late completions.

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, OnceLock};

use nativeview_test_support::loader_common::{compile_test_cdylib, dylib_ext, SHARED_ABI_DEFS};
use nativeview_abi::{
    EventBatchBuf, FrameId, HostRequestId, HostServiceId, NodeId, NvBufferSlice,
    NvHostCallbacks, NvHostEventBatchRef, NvHostStatus, NvRuntimeApi, NvRuntimeConfig,
    NvRuntimeHandle, NvRuntimeStatus, NvSceneView, NvStrSlice, SurfaceId, TimestampUs,
    ValidatedEvents, METHOD_WINDOW_REQUEST_FRAME, NV_CHANNEL_FLAG_RETAIN,
    NV_RUNTIME_ABI_VERSION, SERVICE_WINDOW,
};
use nativeview_engine::{AppFrame, RuntimeApp, Viewport, WakeBridge};
use nativeview_host_services::{
    HostCallbackBridge, HostEvent, HostServiceProvider, InvokeResult, ResponseBuf, ServiceError,
};
use nv_runtime::{nv_runtime_get_interface, RuntimeBuilder, SurfaceRuntime};

const OK: i32 = NvRuntimeStatus::Ok as i32;

fn get_api() -> NvRuntimeApi {
    let ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    assert!(!ptr.is_null());
    // SAFETY: Static vtable for matching Runtime ABI v6.
    unsafe { *ptr }
}

fn str_slice(path: &Path) -> NvStrSlice {
    NvStrSlice::from_str(path.to_str().expect("UTF-8 test path"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nv-v6-host-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const HOST_CDYLIB_BODY: &str = r#"
const SERVICE_TEST: u32 = 0x1001;
const METHOD_ASYNC: u32 = 7;
const METHOD_UNBIND_MARKER: u32 = 99;

struct App {
    host: Option<NvHostCallbacks>,
    unbound_before_destroy: bool,
    log: Vec<u8>,
}

unsafe extern "C" fn create(_: u32) -> *mut c_void {
    Box::into_raw(Box::new(App { host: None, unbound_before_destroy: false, log: Vec::new() })).cast()
}

unsafe extern "C" fn destroy(h: *mut c_void) {
    let app = unsafe { Box::from_raw(h.cast::<App>()) };
    assert!(app.unbound_before_destroy, "bind_host(None) must run before destroy");
}

unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice {
    NvBufferSlice { ptr: std::ptr::null(), len: 0 }
}

unsafe extern "C" fn dispatch_events(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }

unsafe extern "C" fn bind_host(h: *mut c_void, cb: *const NvHostCallbacks) {
    let app = unsafe { &mut *h.cast::<App>() };
    if cb.is_null() {
        if let Some(prev) = app.host.take()
            && let Some(invoke) = prev.invoke
        {
            let mut out_len = 0usize;
            let _ = unsafe {
                invoke(
                    prev.host_ctx,
                    SERVICE_TEST,
                    METHOD_UNBIND_MARKER,
                    99,
                    NvBufferSlice { ptr: std::ptr::null(), len: 0 },
                    std::ptr::null_mut(),
                    0,
                    &mut out_len,
                )
            };
        }
        app.unbound_before_destroy = true;
        return;
    }
    let callbacks = unsafe { *cb };
    app.host = Some(callbacks);
    if let Some(invoke) = callbacks.invoke {
        let mut out_len = 0usize;
        let _ = unsafe {
            invoke(
                callbacks.host_ctx,
                SERVICE_WINDOW,
                METHOD_WINDOW_REQUEST_FRAME,
                0,
                NvBufferSlice { ptr: std::ptr::null(), len: 0 },
                std::ptr::null_mut(),
                0,
                &mut out_len,
            )
        };
        let _ = unsafe {
            invoke(
                callbacks.host_ctx,
                SERVICE_TEST,
                METHOD_ASYNC,
                1,
                NvBufferSlice { ptr: GEN_TAG.as_ptr(), len: GEN_TAG.len() },
                std::ptr::null_mut(),
                0,
                &mut out_len,
            )
        };
    }
}

unsafe extern "C" fn dispatch_host_events(h: *mut c_void, batch: NvBufferSlice) -> u32 {
    let app = unsafe { &mut *h.cast::<App>() };
    if batch.len == 0 || batch.ptr.is_null() {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(batch.ptr, batch.len) };
    app.log.extend_from_slice(GEN_TAG);
    app.log.push(b'|');
    app.log.extend_from_slice(bytes);
    1
}

unsafe extern "C" fn apply_hot_patch(_: *mut c_void, _: NvBufferSlice) -> u32 { 0 }
unsafe extern "C" fn snapshot_state(h: *mut c_void) -> NvBufferSlice {
    let app = unsafe { &*h.cast::<App>() };
    NvBufferSlice { ptr: app.log.as_ptr(), len: app.log.len() }
}
unsafe extern "C" fn restore_state(_: *mut c_void, _: NvBufferSlice) {}

static SURFACE: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };
static DEV: NvDevApi = NvDevApi { apply_hot_patch, snapshot_state, restore_state };
static HOST: NvHostApi = NvHostApi { bind_host, dispatch_host_events };

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
    match id {
        NV_IFACE_SURFACE => (&raw const SURFACE).cast(),
        NV_IFACE_DEV => (&raw const DEV).cast(),
        NV_IFACE_HOST => (&raw const HOST).cast(),
        _ => std::ptr::null(),
    }
}
"#;

struct HostCdylibFixtures {
    gen1: PathBuf,
    gen2: PathBuf,
}

fn host_fixtures() -> &'static HostCdylibFixtures {
    static FIX: OnceLock<HostCdylibFixtures> = OnceLock::new();
    FIX.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nv-runtime-v6-host-cdylib");
        std::fs::create_dir_all(&dir).expect("host fixture dir");
        let build = |name: &str, tag: &str| {
            let src = format!(
                "{SHARED_ABI_DEFS}\nconst SERVICE_WINDOW: u32 = {};\nconst METHOD_WINDOW_REQUEST_FRAME: u32 = {};\nconst GEN_TAG: &[u8] = b\"{tag}\";\n{HOST_CDYLIB_BODY}",
                nativeview_abi::SERVICE_WINDOW,
                nativeview_abi::METHOD_WINDOW_REQUEST_FRAME,
            );
            compile_test_cdylib(&dir, name, &src)
        };
        HostCdylibFixtures {
            gen1: build("nv_host_gen1", "GEN1"),
            gen2: build("nv_host_gen2", "GEN2"),
        }
    })
}


struct SharedCallbackApp {
    slot: Arc<Mutex<Option<NvHostCallbacks>>>,
    received_batches: Arc<Mutex<Vec<Vec<u8>>>>,
    request_frame_on_render: Arc<AtomicBool>,
    request_frame_on_event: Arc<AtomicBool>,
    request_frame_on_bind: Arc<AtomicBool>,
    on_host_events: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl SharedCallbackApp {
    fn new(slot: Arc<Mutex<Option<NvHostCallbacks>>>) -> Self {
        Self {
            slot,
            received_batches: Arc::new(Mutex::new(Vec::new())),
            request_frame_on_render: Arc::new(AtomicBool::new(false)),
            request_frame_on_event: Arc::new(AtomicBool::new(false)),
            request_frame_on_bind: Arc::new(AtomicBool::new(false)),
            on_host_events: None,
        }
    }

    fn trigger_request_frame(&self) {
        if let Some(cb) = *self.slot.lock().expect("slot lock")
            && let Some(invoke) = cb.invoke
        {
            let mut out_len = 0usize;
            // SAFETY: Bound `cb` is active during owner-thread app callbacks.
            unsafe {
                let _ = invoke(
                    cb.host_ctx,
                    SERVICE_WINDOW,
                    METHOD_WINDOW_REQUEST_FRAME,
                    0,
                    NvBufferSlice::EMPTY,
                    std::ptr::null_mut(),
                    0,
                    &mut out_len,
                );
            }
        }
    }
}

impl RuntimeApp for SharedCallbackApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if self.request_frame_on_render.swap(false, Ordering::AcqRel) {
            self.trigger_request_frame();
        }
        AppFrame::Clean
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        if self.request_frame_on_event.swap(false, Ordering::AcqRel) {
            self.trigger_request_frame();
            return true;
        }
        false
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        *self.slot.lock().expect("slot lock") = callbacks;
        if callbacks.is_some() && self.request_frame_on_bind.swap(false, Ordering::AcqRel) {
            self.trigger_request_frame();
        }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if !batch.is_empty() {
            self.received_batches
                .lock()
                .expect("batches lock")
                .push(batch.to_vec());
            if let Some(ref hook) = self.on_host_events {
                hook();
            }
        }
        false
    }
}

struct MockProvider {
    exec_count: AtomicUsize,
    channels: Mutex<Vec<(u32, bool, Vec<u8>)>>,
    pending_ids: Mutex<Vec<u64>>,
    panic_method: u32,
    reentrant_on_method: Option<(u32, Arc<dyn Fn() + Send + Sync>)>,
}

impl MockProvider {
    fn new() -> Self {
        Self {
            exec_count: AtomicUsize::new(0),
            channels: Mutex::new(Vec::new()),
            pending_ids: Mutex::new(Vec::new()),
            panic_method: 0,
            reentrant_on_method: None,
        }
    }
}

impl HostServiceProvider for MockProvider {
    fn invoke_raw_with_id(
        &self,
        _service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if let Some((m, ref cb)) = self.reentrant_on_method
            && m == method_id
        {
            cb();
        }
        if self.panic_method != 0 && method_id == self.panic_method {
            #[expect(clippy::panic, reason = "synthetic provider panic test")]
            {
                panic!("synthetic provider panic");
            }
        }
        self.exec_count.fetch_add(1, Ordering::AcqRel);
        match method_id {
            1 => Ok(InvokeResult::Ready(ResponseBuf::from_slice_or_vec(request))),
            2 => {
                // Oversized 8 KiB response to trigger `BufferTooSmall` retry caching.
                let mut big = vec![0x5Au8; 8192];
                big[0] = request.first().copied().unwrap_or(0);
                Ok(InvokeResult::Ready(ResponseBuf::from_vec(big)))
            }
            3 => {
                self.pending_ids.lock().expect("pending lock").push(request_id);
                Ok(InvokeResult::Pending { request_id })
            }
            4 => Err(ServiceError::NotFound),
            _ => Err(ServiceError::Unsupported),
        }
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        self.channels
            .lock()
            .expect("channels lock")
            .push((channel_id, retain, payload.to_vec()));
        Ok(())
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        Vec::new()
    }
}


mod event_observer;
mod host_invoke;
mod reentrancy_and_batch;
mod reload_and_lifecycle;
