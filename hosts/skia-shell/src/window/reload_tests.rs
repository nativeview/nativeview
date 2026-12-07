//! Tier-2 `cdylib` hot-reload host-services re-binding tests verifying `NV_IFACE_HOST = 5`
//! callbacks and direct `#[repr(C)]` `ThemeSnapshot` delivery stay non-dangling across reloads.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use winit::window::Theme as WinitTheme;

use super::services_tests::{make_memory_services, DIRECT_REGISTRY_TEST_LOCK};
use super::{DesktopApp, DesktopHostBridge, HotAppSlot};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nv_skia_host_reload_{prefix}_{}_{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn compile_test_cdylib(dir: &Path, name: &str, source: &str) -> PathBuf {
    let src_path = dir.join(format!("{name}.rs"));
    std::fs::write(&src_path, source).expect("write test cdylib source");
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    };
    let out_path = dir.join(format!("lib{name}.{ext}"));
    let status = Command::new("rustc")
        .arg("--crate-type=cdylib")
        .arg("--edition=2024")
        .arg(&src_path)
        .arg("-o")
        .arg(&out_path)
        .status()
        .expect("invoke rustc for test cdylib");
    assert!(status.success(), "rustc failed compiling {name}");
    out_path
}

#[test]
fn hot_app_slot_binds_host_services_rebinds_across_tier2_reload_without_dangling_pointers() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = TempDirGuard::new("skia-host-reload");
    let sys_env_svc = nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID.raw();
    let sys_env_hash = nativeview_system_env::NV_MOD_SYSTEM_ENV_SCHEMA_HASH;
    let cdylib_src = format!(
        r#"
        use std::ffi::c_void;

        const SYS_ENV_SVC: u32 = {sys_env_svc};
        const SYS_ENV_HASH: u64 = {sys_env_hash};

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvBufferSlice {{ pub ptr: *const u8, pub len: usize }}

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct SurfaceToken {{ pub surface_id: u32, pub reload_gen: u32 }}

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvHostCallbacks {{
            pub host_ctx: *mut c_void,
            pub invoke: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, NvBufferSlice, *mut u8, usize, *mut usize) -> i32>,
            pub channel_publish: Option<unsafe extern "C" fn(*mut c_void, u32, u32, NvBufferSlice) -> i32>,
        }}

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvDirectHostEnv {{
            pub abi_version: u32,
            pub struct_size: u32,
            pub surface: SurfaceToken,
            pub env_ctx: *mut c_void,
            pub get_host_ops: Option<unsafe extern "C" fn(*mut c_void, u32, u64, usize) -> *const c_void>,
            pub alloc_async_slot: Option<unsafe extern "C" fn(*mut c_void, SurfaceToken, u64, Option<unsafe extern "C" fn(*mut c_void, u64)>, *mut c_void) -> u64>,
            pub cancel_async_slot: Option<unsafe extern "C" fn(*mut c_void, u64) -> i32>,
            pub async_done: Option<unsafe extern "C" fn(*mut c_void, u64, i32, *const u8, usize)>,
            pub wake: Option<unsafe extern "C" fn(*mut c_void)>,
        }}

        #[repr(C)]
        pub struct NvModSystemEnvHostOps {{
            pub abi_version: u32,
            pub struct_size: u32,
            pub interface_id: u32,
            pub reserved: u32,
            pub schema_hash: u64,
            pub host_ctx: *mut c_void,
            pub get_theme: Option<unsafe extern "C" fn(*mut c_void, SurfaceToken, *mut [u8; 12]) -> i32>,
            pub get_locale: Option<unsafe extern "C" fn(*mut c_void, SurfaceToken, Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>, *mut c_void) -> i32>,
        }}

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvEventBatch {{
            pub events: *const c_void,
            pub bytes: *const u8,
            pub event_count: u32,
            pub bytes_len: u32,
        }}

        #[repr(C)]
        pub struct NvSurfaceApi {{
            pub create: unsafe extern "C" fn(u32) -> *mut c_void,
            pub destroy: unsafe extern "C" fn(*mut c_void),
            pub render: unsafe extern "C" fn(*mut c_void, u64) -> NvBufferSlice,
            pub dispatch_events: unsafe extern "C" fn(*mut c_void, NvEventBatch) -> u32,
            pub poll_work: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
            pub set_wake_callback: Option<unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void)>,
        }}

        #[repr(C)]
        pub struct NvDevApi {{
            pub apply_hot_patch: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
            pub snapshot_state: unsafe extern "C" fn(*mut c_void) -> NvBufferSlice,
            pub restore_state: unsafe extern "C" fn(*mut c_void, NvBufferSlice),
        }}

        #[repr(C)]
        pub struct NvHostApi {{
            pub bind_host: unsafe extern "C" fn(*mut c_void, *const NvHostCallbacks),
            pub dispatch_host_events: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
        }}

        #[repr(C)]
        pub struct NvDirectHostApi {{
            pub bind_direct_host: unsafe extern "C" fn(*mut c_void, *const NvDirectHostEnv),
            pub dispatch_direct_completion: unsafe extern "C" fn(*mut c_void, u64, i32, *const u8, usize) -> u32,
            pub dispatch_direct_event: unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const u8, usize) -> u32,
        }}

        struct LiveHostCdylib {{
            cb: Option<NvHostCallbacks>,
            direct: Option<NvDirectHostEnv>,
            theme_updates: u32,
            reloads_preserved: u32,
            last_theme_scheme: u8,
            frame_buf: Vec<u8>,
            state_buf: Vec<u8>,
        }}

        unsafe extern "C" fn create(_: u32) -> *mut c_void {{
            Box::into_raw(Box::new(LiveHostCdylib {{
                cb: None,
                direct: None,
                theme_updates: 0,
                reloads_preserved: 1,
                last_theme_scheme: 0,
                frame_buf: Vec::new(),
                state_buf: Vec::new(),
            }})) as *mut c_void
        }}

        unsafe extern "C" fn destroy(h: *mut c_void) {{
            if !h.is_null() {{
                unsafe {{ drop(Box::from_raw(h as *mut LiveHostCdylib)); }}
            }}
        }}

        unsafe extern "C" fn render(h: *mut c_void, frame_id: u64) -> NvBufferSlice {{
            let app = unsafe {{ &mut *(h as *mut LiveHostCdylib) }};
            // Invoke NvModSystemEnvHostOps::get_theme directly through NvDirectHostEnv on every
            // render to prove DirectEnvState & host-ops leases stay non-dangling across reloads!
            let mut scheme = 0u8;
            if let Some(env) = app.direct
                && let Some(get_ops) = env.get_host_ops
            {{
                let ptr = unsafe {{
                    get_ops(
                        env.env_ctx,
                        SYS_ENV_SVC,
                        SYS_ENV_HASH,
                        std::mem::size_of::<NvModSystemEnvHostOps>(),
                    )
                }};
                if !ptr.is_null() {{
                    let ops = unsafe {{ &*(ptr as *const NvModSystemEnvHostOps) }};
                    if let Some(get_theme) = ops.get_theme {{
                        let mut raw = [0u8; 12];
                        let st = unsafe {{ get_theme(ops.host_ctx, env.surface, &mut raw) }};
                        if st == 0 {{
                            scheme = raw[0];
                        }}
                    }}
                }}
            }}
            app.last_theme_scheme = scheme;
            app.frame_buf = format!(
                "f={{frame_id}};bound={{}};themes={{}};state={{}};scheme={{}}",
                u8::from(app.direct.is_some()),
                app.theme_updates,
                app.reloads_preserved,
                app.last_theme_scheme,
            )
            .into_bytes();
            NvBufferSlice {{ ptr: app.frame_buf.as_ptr(), len: app.frame_buf.len() }}
        }}

        unsafe extern "C" fn dispatch_events(h: *mut c_void, ev: NvEventBatch) -> u32 {{
            let app = unsafe {{ &mut *(h as *mut LiveHostCdylib) }};
            if ev.event_count > 0 {{
                app.reloads_preserved += 1;
                return 1;
            }}
            0
        }}

        unsafe extern "C" fn apply_hot_patch(_: *mut c_void, _: NvBufferSlice) -> u32 {{ 0 }}

        unsafe extern "C" fn snapshot_state(h: *mut c_void) -> NvBufferSlice {{
            let app = unsafe {{ &mut *(h as *mut LiveHostCdylib) }};
            app.state_buf = app.reloads_preserved.to_le_bytes().to_vec();
            NvBufferSlice {{ ptr: app.state_buf.as_ptr(), len: app.state_buf.len() }}
        }}

        unsafe extern "C" fn restore_state(h: *mut c_void, s: NvBufferSlice) {{
            let app = unsafe {{ &mut *(h as *mut LiveHostCdylib) }};
            if s.len == 4 && !s.ptr.is_null() {{
                let bytes = unsafe {{ std::slice::from_raw_parts(s.ptr, 4) }};
                app.reloads_preserved = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            }}
        }}

        unsafe extern "C" fn bind_host(h: *mut c_void, cb: *const NvHostCallbacks) {{
            let app = unsafe {{ &mut *(h as *mut LiveHostCdylib) }};
            app.cb = if cb.is_null() {{ None }} else {{ Some(unsafe {{ *cb }}) }};
        }}

        unsafe extern "C" fn dispatch_host_events(_: *mut c_void, _: NvBufferSlice) -> u32 {{ 0 }}

        unsafe extern "C" fn bind_direct_host(h: *mut c_void, env: *const NvDirectHostEnv) {{
            let app = unsafe {{ &mut *(h as *mut LiveHostCdylib) }};
            app.direct = if env.is_null() {{ None }} else {{ Some(unsafe {{ *env }}) }};
        }}

        unsafe extern "C" fn dispatch_direct_completion(_: *mut c_void, _: u64, _: i32, _: *const u8, _: usize) -> u32 {{ 0 }}

        unsafe extern "C" fn dispatch_direct_event(
            h: *mut c_void,
            service_id: u32,
            event_id: u32,
            _flags: u32,
            ptr: *const u8,
            len: usize,
        ) -> u32 {{
            let app = unsafe {{ &mut *(h as *mut LiveHostCdylib) }};
            if service_id == SYS_ENV_SVC && event_id == 1 && len == 12 && !ptr.is_null() {{
                app.theme_updates += 1;
                return 1;
            }}
            0
        }}

        static SURFACE_API: NvSurfaceApi = NvSurfaceApi {{
            create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None,
        }};
        static DEV_API: NvDevApi = NvDevApi {{ apply_hot_patch, snapshot_state, restore_state }};
        static HOST_API: NvHostApi = NvHostApi {{ bind_host, dispatch_host_events }};
        static DIRECT_API: NvDirectHostApi = NvDirectHostApi {{
            bind_direct_host, dispatch_direct_completion, dispatch_direct_event,
        }};

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {{
            match id {{
                8 => &SURFACE_API as *const NvSurfaceApi as *const c_void,
                4 => &DEV_API as *const NvDevApi as *const c_void,
                5 => &HOST_API as *const NvHostApi as *const c_void,
                6 => &DIRECT_API as *const NvDirectHostApi as *const c_void,
                _ => std::ptr::null(),
            }}
        }}
        "#
    );

    let dylib = compile_test_cdylib(dir.path(), "skia_host_reload_app", &cdylib_src);
    let (_mem, services) = make_memory_services();

    let mut slot = HotAppSlot::load(&dylib, SurfaceId::ROOT).expect("load cdylib into HotAppSlot");
    assert!(slot.has_host_interface());
    assert!(slot.has_direct_host_interface());
    assert!(slot.bind_host_services(Some(Arc::clone(services.core_services()))));

    // Gen 1 received seeded retained theme_changed via DirectEventHub and invokes Direct get_theme live.
    assert_eq!(slot.render(FrameId(1)), b"f=1;bound=1;themes=1;state=1;scheme=1");
    let mut tick = nativeview_abi::EventBatchBuf::new();
    tick.push_press(SurfaceId::ROOT, NodeId::new(2, 0), nativeview_abi::TimestampUs(1), 0.0, 0.0);
    assert!(slot.dispatch_events(tick.as_validated()));

    // Update theme to Dark -> DirectEventHub queues theme_changed -> drain delivers it live!
    let _ = services.update_global_theme_from_winit(WinitTheme::Dark);
    services.publish_global_theme_direct();
    assert!(slot.drain_direct_host_events());
    assert_eq!(slot.render(FrameId(2)), b"f=2;bound=1;themes=2;state=2;scheme=2");

    // Tier-2 reload preserves state=2, seeds retained Dark snapshot onto Gen 2, zero dangling pointers.
    let gen2 = slot.reload(&dylib, SurfaceId::ROOT).expect("reload gen 2");
    assert_eq!(gen2, 2);
    assert_eq!(slot.render(FrameId(3)), b"f=3;bound=1;themes=1;state=2;scheme=2");
    assert!(slot.dispatch_events(tick.as_validated()));

    // Unbind cleanly clears direct env (scheme becomes 0, bound=0).
    assert!(slot.bind_host_services(None));
    assert_eq!(slot.render(FrameId(4)), b"f=4;bound=0;themes=1;state=3;scheme=0");

    // Re-bind + drop slot safely without dangling pointers.
    assert!(slot.bind_host_services(Some(Arc::clone(services.core_services()))));
    drop(slot);
    assert_eq!(Arc::strong_count(&services), 1);
}

#[test]
fn skia_host_services_distinct_request_ids_take_async_panic_guard_and_rebind_cancel() {
    use nativeview_host_services::{
        CompletionSink, FfiHostServices, HandlerReply, HostServiceHandler, HostServiceProvider,
        HostServiceRegistry, InvokeResult, ServiceError,
    };

    const TEST_SVC: u32 = 0x1001;

    struct PendingOrPanicHandler;
    impl HostServiceHandler for PendingOrPanicHandler {
        fn service_id(&self) -> u32 {
            TEST_SVC
        }
        fn handle(
            &self,
            method_id: u32,
            _request_id: u64,
            _request: &[u8],
            _done: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            match method_id {
                1 => Ok(HandlerReply::Pending),
                9 => panic!("skia handler panic across extern C"),
                _ => Err(ServiceError::Unsupported),
            }
        }
    }

    let reg = Arc::new(HostServiceRegistry::new().with_handler(PendingOrPanicHandler));
    let svc = crate::services::SkiaHostServices::with_provider(
        Arc::clone(&reg) as Arc<dyn HostServiceProvider>
    );

    // invoke_raw MUST allocate distinct non-zero request IDs and forward take_async_response.
    let InvokeResult::Pending { request_id: id1 } =
        svc.invoke_raw(TEST_SVC, 1, &[]).unwrap()
    else {
        panic!("expected Pending 1");
    };
    let InvokeResult::Pending { request_id: id2 } =
        svc.invoke_raw(TEST_SVC, 1, &[]).unwrap()
    else {
        panic!("expected Pending 2");
    };
    assert_ne!(id1, 0);
    assert_ne!(id2, 0);
    assert_ne!(id1, id2);

    assert!(reg.completion_sink().complete_ok(id1, b"resp-1".to_vec()));
    assert!(reg.completion_sink().complete_ok(id2, b"resp-2".to_vec()));
    assert_eq!(svc.take_async_response(id1), Some(Ok(b"resp-1".to_vec())));
    assert_eq!(svc.take_async_response(id2), Some(Ok(b"resp-2".to_vec())));

    // Panicking handler over SkiaHostServices::callbacks() converts to InternalError (no unwind).
    let ffi = FfiHostServices::with_callbacks(svc.callbacks());
    assert!(matches!(
        ffi.invoke_sync(TEST_SVC, 9, &[]),
        Err(ServiceError::InternalError(_))
    ));
    assert_eq!(reg.completion_sink().in_flight_count(), 0);

    // Pending request on host cancels cleanly via SkiaHostServices::cancel_pending().
    let InvokeResult::Pending { request_id: id3 } =
        svc.invoke_raw(TEST_SVC, 1, &[]).unwrap()
    else {
        panic!("expected Pending 3");
    };
    assert_eq!(svc.cancel_pending(), 1);
    assert_eq!(
        svc.take_async_response(id3),
        Some(Err(ServiceError::Cancelled))
    );
}

#[test]
fn hot_app_slot_async_delivery_transactional_reload_no_double_bind_and_sibling_isolation() {
    use std::sync::atomic::AtomicUsize;

    use nativeview_abi::{ColorRgba, NvHostEventBatchBuilder};
    use nativeview_engine::Viewport;
    use nativeview_host_services::{
        CompletionSink, HandlerReply, HostServiceHandler, HostServiceProvider, HostServiceRegistry,
        ServiceError,
    };

    use super::{DesktopPreviewOptions, DesktopSession, DesktopWindowHost};

    const TEST_SVC: u32 = 0x1002;

    // Mock cdylib that initiates a Pending lean host service call (request_id = 1) inside
    // `bind_host`, counts how many times `bind_host` was invoked per instance, and records every
    // delivered Response record `(req_id, status, payload)` from `dispatch_host_events`.
    let dir = TempDirGuard::new("skia-async-reload");
    let cdylib_src = r#"
        use std::ffi::c_void;

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvBufferSlice { pub ptr: *const u8, pub len: usize }

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvHostCallbacks {
            pub host_ctx: *mut c_void,
            pub invoke: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, NvBufferSlice, *mut u8, usize, *mut usize) -> i32>,
            pub channel_publish: Option<unsafe extern "C" fn(*mut c_void, u32, u32, NvBufferSlice) -> i32>,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvEventBatch {
            pub events: *const c_void,
            pub bytes: *const u8,
            pub event_count: u32,
            pub bytes_len: u32,
        }

        #[repr(C)]
        pub struct NvSurfaceApi {
            pub create: unsafe extern "C" fn(u32) -> *mut c_void,
            pub destroy: unsafe extern "C" fn(*mut c_void),
            pub render: unsafe extern "C" fn(*mut c_void, u64) -> NvBufferSlice,
            pub dispatch_events: unsafe extern "C" fn(*mut c_void, NvEventBatch) -> u32,
            pub poll_work: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
            pub set_wake_callback: Option<unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void)>,
        }

        #[repr(C)]
        pub struct NvHostApi {
            pub bind_host: unsafe extern "C" fn(*mut c_void, *const NvHostCallbacks),
            pub dispatch_host_events: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
        }

        struct AsyncCdylib {
            bind_calls: u32,
            resp_count: u32,
            cancelled_count: u32,
            last_payload: String,
            frame_buf: Vec<u8>,
        }

        unsafe extern "C" fn create(_: u32) -> *mut c_void {
            Box::into_raw(Box::new(AsyncCdylib {
                bind_calls: 0,
                resp_count: 0,
                cancelled_count: 0,
                last_payload: String::new(),
                frame_buf: Vec::new(),
            })) as *mut c_void
        }

        unsafe extern "C" fn destroy(h: *mut c_void) {
            if !h.is_null() {
                unsafe { drop(Box::from_raw(h as *mut AsyncCdylib)); }
            }
        }

        unsafe extern "C" fn render(h: *mut c_void, _: u64) -> NvBufferSlice {
            let app = unsafe { &mut *(h as *mut AsyncCdylib) };
            app.frame_buf = format!(
                "binds={};resps={};cancels={};last={}",
                app.bind_calls, app.resp_count, app.cancelled_count, app.last_payload
            )
            .into_bytes();
            NvBufferSlice { ptr: app.frame_buf.as_ptr(), len: app.frame_buf.len() }
        }

        unsafe extern "C" fn dispatch_events(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }

        unsafe extern "C" fn bind_host(h: *mut c_void, cb: *const NvHostCallbacks) {
            let app = unsafe { &mut *(h as *mut AsyncCdylib) };
            if cb.is_null() {
                return;
            }
            app.bind_calls += 1;
            let c = unsafe { *cb };
            if let Some(invoke) = c.invoke {
                let mut out_len = 0usize;
                // Always starts Pending call with caller request_id = 1 (simulates per-dylib static reset).
                let _ = unsafe {
                    invoke(
                        c.host_ctx,
                        0x1002,
                        1,
                        1,
                        NvBufferSlice { ptr: std::ptr::null(), len: 0 },
                        std::ptr::null_mut(),
                        0,
                        &mut out_len,
                    )
                };
            }
        }

        unsafe extern "C" fn dispatch_host_events(h: *mut c_void, payload: NvBufferSlice) -> u32 {
            let app = unsafe { &mut *(h as *mut AsyncCdylib) };
            if payload.len < 8 || payload.ptr.is_null() {
                return 0;
            }
            let bytes = unsafe { std::slice::from_raw_parts(payload.ptr, payload.len) };
            if &bytes[0..4] != b"NVHB" {
                return 0;
            }
            let count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
            let mut off = 8usize;
            let mut handled = 0u32;
            for _ in 0..count {
                if off + 32 > bytes.len() { break; }
                let kind = bytes[off];
                let status = i32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]);
                let plen = u32::from_le_bytes([bytes[off + 24], bytes[off + 25], bytes[off + 26], bytes[off + 27]]) as usize;
                let pstart = off + 32;
                let pend = pstart + plen;
                if pend > bytes.len() { break; }
                if kind == 1 {
                    app.resp_count += 1;
                    if status == -6 {
                        app.cancelled_count += 1;
                    } else if status == 0 {
                        app.last_payload = String::from_utf8_lossy(&bytes[pstart..pend]).into_owned();
                    }
                    handled = 1;
                }
                off = (pend + 7) & !7;
            }
            handled
        }

        static SURFACE_API: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };
        static HOST_API: NvHostApi = NvHostApi { bind_host, dispatch_host_events };

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            match id {
                8 => &SURFACE_API as *const NvSurfaceApi as *const c_void,
                5 => &HOST_API as *const NvHostApi as *const c_void,
                _ => std::ptr::null(),
            }
        }
    "#;
    let dylib = compile_test_cdylib(dir.path(), "skia_async_reload_app", cdylib_src);

    struct CapturePendingHandler {
        ids: std::sync::Mutex<Vec<u64>>,
    }
    impl HostServiceHandler for CapturePendingHandler {
        fn service_id(&self) -> u32 {
            TEST_SVC
        }
        fn handle(
            &self,
            _: u32,
            request_id: u64,
            _: &[u8],
            _: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            self.ids.lock().unwrap().push(request_id);
            Ok(HandlerReply::Pending)
        }
    }

    let handler = Arc::new(CapturePendingHandler {
        ids: std::sync::Mutex::new(Vec::new()),
    });
    let reg = Arc::new(HostServiceRegistry::new().with_handler_arc(handler.clone()));
    let svc = crate::services::SkiaHostServices::with_provider(
        Arc::clone(&reg) as Arc<dyn HostServiceProvider>
    );
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_c = Arc::clone(&wakes);
    svc.core.attach_wake_sink(Arc::new(move || {
        wakes_c.fetch_add(1, Ordering::SeqCst);
    }));

    // 1. Primary + secondary slots share one SkiaHostServices; both initiate request_id=1 on bind.
    let mut primary = HotAppSlot::load(&dylib, SurfaceId::ROOT).expect("load primary");
    assert!(primary.bind_host_services(Some(Arc::clone(svc.core_services()))));
    let mut secondary = HotAppSlot::load(&dylib, SurfaceId::new(2, 0)).expect("load secondary");
    assert!(secondary.bind_host_services(Some(Arc::clone(svc.core_services()))));
    assert_eq!(reg.completion_sink().in_flight_count(), 2);
    let (primary_host_id, secondary_host_id) = {
        let ids = handler.ids.lock().unwrap();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        (ids[0], ids[1])
    };

    // Dropping secondary discards ONLY secondary's pending request; primary stays alive!
    drop(secondary);
    assert_eq!(reg.completion_sink().in_flight_count(), 1);
    assert!(!reg.completion_sink().complete_ok(secondary_host_id, b"stale-sec".to_vec()));

    // Failed transactional reload leaves Gen 1 alive with its in-flight request completely intact!
    assert!(primary.reload(&dir.path().join("missing.dylib"), SurfaceId::ROOT).is_err());
    assert_eq!(reg.completion_sink().in_flight_count(), 1);

    // Complete primary's pending request -> wake fires -> DesktopWindowHost drains and delivers!
    assert!(reg.completion_sink().complete_ok(primary_host_id, b"gen1-ok".to_vec()));
    assert!(wakes.load(Ordering::SeqCst) >= 1);
    let session = DesktopSession::new(
        primary,
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    let mut host = DesktopWindowHost::from_primary_session_with_bridge(
        DesktopPreviewOptions::default(),
        session,
        Arc::clone(&svc) as Arc<dyn nativeview_backend_skia_desktop::DesktopHostBridge>,
    );
    assert!(host.drain_host_service_batches());
    assert_eq!(
        host.session_mut().app_mut().render(FrameId(1)),
        b"binds=1;resps=1;cancels=0;last=gen1-ok"
    );

    // 2. Successful Tier-2 reload: bind_host called ONCE on Gen 2 (binds=1), Gen 1 pending
    //    discarded silently (no Cancelled delivered to Gen 2), and Gen 2's own Pending succeeds!
    assert!(host.session_mut().app_mut().bind_host_services(Some(Arc::clone(svc.core_services()))));
    let gen1_rebound_id = *handler.ids.lock().unwrap().last().unwrap();
    assert_eq!(reg.completion_sink().in_flight_count(), 1);

    let gen2 = host.session_mut().app_mut().reload(&dylib, SurfaceId::ROOT).expect("reload gen 2");
    assert_eq!(gen2, 2);
    // Gen 1's old request was discarded without queuing Cancelled; only Gen 2's new request lives.
    assert_eq!(reg.completion_sink().in_flight_count(), 1);
    assert_eq!(reg.completion_sink().queued_count(), 0);
    assert!(!reg.completion_sink().complete_ok(gen1_rebound_id, b"late-gen1".to_vec()));

    let gen2_host_id = *handler.ids.lock().unwrap().last().unwrap();
    assert_ne!(gen2_host_id, gen1_rebound_id);
    assert!(reg.completion_sink().complete_ok(gen2_host_id, b"gen2-clean".to_vec()));
    let mut b = NvHostEventBatchBuilder::new();
    let owner = host.session().host_owner_tag();
    assert_eq!(svc.drain_batch_for_owner_into(owner, &mut b), 1);
    assert!(host.session_mut().dispatch_host_batch(b.as_bytes()));
    assert_eq!(
        host.session_mut().app_mut().render(FrameId(2)),
        b"binds=1;resps=1;cancels=0;last=gen2-clean"
    );
}

#[test]
fn hot_app_reload_unbinds_before_destroy_snapshots_once_and_multi_window_broadcasts_reach_all() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    use nativeview_abi::{
        NvHostEventBatchBuilder, NvHostEventBatchRef, NvHostEventKind, SERVICE_WINDOW,
    };
    use nativeview_host_services::{
        CompletionSink, HandlerReply, HostServiceHandler, HostServiceProvider, HostServiceRegistry,
        ServiceError,
    };

    const TEST_SVC: u32 = 0x1003;

    // Test cdylib verifying:
    //  1. `destroy` ALWAYS observes `cb.is_none()` (unbind precedes destroy on reload AND Drop).
    //  2. `HotAppSlot::reload` invokes `snapshot_state` EXACTLY ONCE (no double snapshot).
    let dir = TempDirGuard::new("skia-unbind-snapshot");
    let marker_file = dir.path().join("lifecycle.log");
    let cdylib_src = format!(
        r#"
        use std::ffi::c_void;
        use std::io::Write;

        const LOG_PATH: &str = {log_path:?};

        fn append_log(line: &str) {{
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG_PATH) {{
                let _ = writeln!(f, "{{line}}");
            }}
        }}

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvBufferSlice {{ pub ptr: *const u8, pub len: usize }}

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvHostCallbacks {{
            pub host_ctx: *mut c_void,
            pub invoke: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, NvBufferSlice, *mut u8, usize, *mut usize) -> i32>,
            pub channel_publish: Option<unsafe extern "C" fn(*mut c_void, u32, u32, NvBufferSlice) -> i32>,
        }}

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct NvEventBatch {{
            pub events: *const c_void,
            pub bytes: *const u8,
            pub event_count: u32,
            pub bytes_len: u32,
        }}

        #[repr(C)]
        pub struct NvSurfaceApi {{
            pub create: unsafe extern "C" fn(u32) -> *mut c_void,
            pub destroy: unsafe extern "C" fn(*mut c_void),
            pub render: unsafe extern "C" fn(*mut c_void, u64) -> NvBufferSlice,
            pub dispatch_events: unsafe extern "C" fn(*mut c_void, NvEventBatch) -> u32,
            pub poll_work: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
            pub set_wake_callback: Option<unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void)>,
        }}

        #[repr(C)]
        pub struct NvDevApi {{
            pub apply_hot_patch: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
            pub snapshot_state: unsafe extern "C" fn(*mut c_void) -> NvBufferSlice,
            pub restore_state: unsafe extern "C" fn(*mut c_void, NvBufferSlice),
        }}

        #[repr(C)]
        pub struct NvHostApi {{
            pub bind_host: unsafe extern "C" fn(*mut c_void, *const NvHostCallbacks),
            pub dispatch_host_events: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
        }}

        struct ProbeCdylib {{
            cb: Option<NvHostCallbacks>,
            state_buf: Vec<u8>,
        }}

        unsafe extern "C" fn create(_: u32) -> *mut c_void {{
            Box::into_raw(Box::new(ProbeCdylib {{ cb: None, state_buf: vec![1, 2, 3, 4] }})) as *mut c_void
        }}

        unsafe extern "C" fn destroy(h: *mut c_void) {{
            if !h.is_null() {{
                let app = unsafe {{ Box::from_raw(h as *mut ProbeCdylib) }};
                append_log(if app.cb.is_none() {{ "destroy:unbound" }} else {{ "destroy:BOUND_BUG" }});
            }}
        }}

        unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice {{
            NvBufferSlice {{ ptr: std::ptr::null(), len: 0 }}
        }}
        unsafe extern "C" fn dispatch_events(_: *mut c_void, _: NvEventBatch) -> u32 {{ 0 }}
        unsafe extern "C" fn apply_hot_patch(_: *mut c_void, _: NvBufferSlice) -> u32 {{ 0 }}
        unsafe extern "C" fn snapshot_state(h: *mut c_void) -> NvBufferSlice {{
            let app = unsafe {{ &mut *(h as *mut ProbeCdylib) }};
            append_log("snapshot_state");
            NvBufferSlice {{ ptr: app.state_buf.as_ptr(), len: app.state_buf.len() }}
        }}
        unsafe extern "C" fn restore_state(_: *mut c_void, _: NvBufferSlice) {{}}
        unsafe extern "C" fn bind_host(h: *mut c_void, cb: *const NvHostCallbacks) {{
            let app = unsafe {{ &mut *(h as *mut ProbeCdylib) }};
            app.cb = if cb.is_null() {{ None }} else {{ Some(unsafe {{ *cb }}) }};
        }}
        unsafe extern "C" fn dispatch_host_events(_: *mut c_void, _: NvBufferSlice) -> u32 {{ 0 }}

        static SURFACE_API: NvSurfaceApi = NvSurfaceApi {{ create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None }};
        static DEV_API: NvDevApi = NvDevApi {{ apply_hot_patch, snapshot_state, restore_state }};
        static HOST_API: NvHostApi = NvHostApi {{ bind_host, dispatch_host_events }};

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {{
            match id {{
                8 => &SURFACE_API as *const NvSurfaceApi as *const c_void,
                4 => &DEV_API as *const NvDevApi as *const c_void,
                5 => &HOST_API as *const NvHostApi as *const c_void,
                _ => std::ptr::null(),
            }}
        }}
        "#,
        log_path = marker_file.to_string_lossy()
    );
    let dylib = compile_test_cdylib(dir.path(), "skia_unbind_snapshot_probe", &cdylib_src);
    let (_mem, services) = make_memory_services();
    let mut slot = HotAppSlot::load(&dylib, SurfaceId::ROOT).expect("load probe");
    assert!(slot.bind_host_services(Some(Arc::clone(services.core_services()))));
    let gen2 = slot.reload(&dylib, SurfaceId::ROOT).expect("reload probe");
    assert_eq!(gen2, 2);
    drop(slot);

    let log = std::fs::read_to_string(&marker_file).expect("read lifecycle log");
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(
        lines.iter().filter(|&&l| l == "snapshot_state").count(),
        1,
        "HotAppSlot::reload must call snapshot_state exactly once, got log: {lines:?}"
    );
    assert!(
        !lines.contains(&"destroy:BOUND_BUG"),
        "HotAppInstance must call bind_host(None) BEFORE destroy on reload & drop, got: {lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|&&l| l == "destroy:unbound").count(),
        2,
        "both Gen 1 reload drop and Gen 2 final drop must observe unbound host"
    );

    // Multi-window SkiaHostServices broadcast vs owner-scoped drain isolation (owner_tag == 0
    // never steals nonzero owners' Responses; broadcasts drain separately for all windows).
    struct SimplePending;
    impl HostServiceHandler for SimplePending {
        fn service_id(&self) -> u32 {
            TEST_SVC
        }
        fn handle(
            &self,
            _: u32,
            _: u64,
            _: &[u8],
            _: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            Ok(HandlerReply::Pending)
        }
    }
    let reg = Arc::new(HostServiceRegistry::new().with_handler(SimplePending));
    let svc = crate::services::SkiaHostServices::with_provider(
        Arc::clone(&reg) as Arc<dyn HostServiceProvider>,
    );
    let sink = reg.completion_sink();
    let h0 = sink.register_in_flight_for_owner(0, 1, TEST_SVC, 1).unwrap();
    let h1 = sink.register_in_flight_for_owner(10, 1, TEST_SVC, 1).unwrap();
    let h2 = sink.register_in_flight_for_owner(20, 1, TEST_SVC, 1).unwrap();
    sink.push_event(SERVICE_WINDOW, 1, b"insets".to_vec());
    sink.push_channel(3, false, b"msg".to_vec());
    assert!(sink.complete_ok(h0, b"w0".to_vec()));
    assert!(sink.complete_ok(h1, b"w1".to_vec()));
    assert!(sink.complete_ok(h2, b"w2".to_vec()));

    let mut bcast = NvHostEventBatchBuilder::new();
    assert_eq!(svc.drain_broadcasts_into(&mut bcast), 2);
    let bc_recs: Vec<_> = NvHostEventBatchRef::parse(bcast.as_bytes()).unwrap().iter().collect();
    assert_eq!(bc_recs[0].kind, NvHostEventKind::Push);
    assert_eq!(bc_recs[1].kind, NvHostEventKind::Channel);

    let mut w0_b = NvHostEventBatchBuilder::new();
    let mut w1_b = NvHostEventBatchBuilder::new();
    let mut w2_b = NvHostEventBatchBuilder::new();
    assert_eq!(svc.drain_batch_for_owner_into(0, &mut w0_b), 1);
    assert_eq!(svc.drain_batch_for_owner_into(10, &mut w1_b), 1);
    assert_eq!(svc.drain_batch_for_owner_into(20, &mut w2_b), 1);
    assert_eq!(NvHostEventBatchRef::parse(w0_b.as_bytes()).unwrap().iter().next().unwrap().payload, b"w0");
    assert_eq!(NvHostEventBatchRef::parse(w1_b.as_bytes()).unwrap().iter().next().unwrap().payload, b"w1");
    assert_eq!(NvHostEventBatchRef::parse(w2_b.as_bytes()).unwrap().iter().next().unwrap().payload, b"w2");
}
