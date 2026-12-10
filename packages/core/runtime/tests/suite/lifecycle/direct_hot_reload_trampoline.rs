//! Tier-2 hot-reload mid-flight async & push-event torture test for Direct-First Hybrid FFI.
//!
//! Compiles two real `cdylib`s (`Gen1`, `Gen2`) exporting `NV_IFACE_SURFACE`, `NV_IFACE_DEV`,
//! and `NV_IFACE_DIRECT_HOST` (ID 6), attaches `Gen1` to `SurfaceRuntime`, launches 16 concurrent
//! async host calls on background threads + continuous retained `ThemeSnapshot` push events, and
//! triggers `load_app_module(Gen2)` mid-flight to prove:
//! 1. All 16 `host_cancel(old_token, req_id)` callbacks fire strictly BEFORE `Gen1::destroy` and
//!    `dlclose(Gen1)` (verified via monotonic sequence log).
//! 2. Late `nv_runtime_direct_async_done` calls for `Gen1` fired AFTER `dlclose(Gen1)` return
//!    safely with zero crash, zero UAF, and zero delivery to `Gen2`.
//! 3. Retained `ThemeSnapshot` events replay onto `Gen2` automatically on attach.
//! 4. Dropping `SurfaceRuntime` while background threads hammer late `async_done` & `event_emit`
//!    completes cleanly with zero UAF / panic.

use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_test_support::loader_common::{compile_test_cdylib, SHARED_ABI_DEFS};
use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, HostServiceId, InterfaceId, NvAsyncBytesDone,
    NvDirectCancelFn, NvModStatus, SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION,
    NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_engine::Viewport;
use nv_runtime::{
    nv_runtime_direct_async_done, nv_runtime_direct_event_emit, RuntimeBuilder,
};

const TEST_SERVICE_ID: u32 = 0x10AB_CD01;
const TEST_SCHEMA_HASH: u64 = nativeview_abi::xxh64(b"nv.test.direct_hot_reload_trampoline", 0);
const TEST_EVENT_THEME: u32 = 1;
const IN_FLIGHT: usize = 16;

#[repr(C)]
struct MockAsyncHostOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
    start_async: unsafe extern "C" fn(
        *mut c_void,
        SurfaceToken,
        u64,
        NvAsyncBytesDone,
        *mut c_void,
    ) -> i32,
    cancel: NvDirectCancelFn,
    report_destroyed: unsafe extern "C" fn(*mut c_void, u32),
    report_event_received: unsafe extern "C" fn(*mut c_void, u32, u32),
    report_completion_received: unsafe extern "C" fn(*mut c_void, u32, u64),
}

struct HostState {
    started: Mutex<Vec<(SurfaceToken, u64, NvAsyncBytesDone, *mut c_void)>>,
    cancelled: Mutex<Vec<(SurfaceToken, u64)>>,
    timeline: Mutex<Vec<String>>,
    gen1_destroyed: AtomicBool,
    gen2_events: AtomicUsize,
    gen2_last_theme: Mutex<u32>,
    gen2_completions: AtomicUsize,
    gen1_completions: AtomicUsize,
}

// SAFETY: pointers in `started` are only `NULL` (`done_ctx`), never dereferenced.
unsafe impl Send for HostState {}
// SAFETY: all mutable fields are synchronized via `Mutex` or atomics; `done_ctx` is never dereferenced.
unsafe impl Sync for HostState {}

unsafe extern "C" fn mock_start_async(
    ctx: *mut c_void,
    surface: SurfaceToken,
    req_id: u64,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    // SAFETY: `ctx` points to the live `HostState` registered for this test.
    let st = unsafe { &*ctx.cast::<HostState>() };
    st.started
        .lock()
        .expect("started lock")
        .push((surface, req_id, on_done, done_ctx));
    NvModStatus::Ok.as_i32()
}

unsafe extern "C" fn mock_cancel(ctx: *mut c_void, surface: SurfaceToken, req_id: u64) {
    // SAFETY: `ctx` points to the live `HostState` registered for this test.
    let st = unsafe { &*ctx.cast::<HostState>() };
    assert!(
        !st.gen1_destroyed.load(Ordering::Acquire),
        "host_cancel MUST fire strictly BEFORE Gen1::destroy"
    );
    st.cancelled.lock().expect("cancelled lock").push((surface, req_id));
    st.timeline
        .lock()
        .expect("timeline lock")
        .push(format!("cancel:{req_id}"));
}

unsafe extern "C" fn mock_report_destroyed(ctx: *mut c_void, gen_num: u32) {
    // SAFETY: `ctx` points to the live `HostState` registered for this test.
    let st = unsafe { &*ctx.cast::<HostState>() };
    if gen_num == 1 {
        st.gen1_destroyed.store(true, Ordering::Release);
    }
    st.timeline
        .lock()
        .expect("timeline lock")
        .push(format!("destroy:gen{gen_num}"));
}

unsafe extern "C" fn mock_report_event(ctx: *mut c_void, gen_num: u32, theme_val: u32) {
    // SAFETY: `ctx` points to the live `HostState` registered for this test.
    let st = unsafe { &*ctx.cast::<HostState>() };
    if gen_num == 2 {
        st.gen2_events.fetch_add(1, Ordering::SeqCst);
        *st.gen2_last_theme.lock().expect("last theme lock") = theme_val;
    }
}

unsafe extern "C" fn mock_report_completion(ctx: *mut c_void, gen_num: u32, local_req: u64) {
    // SAFETY: `ctx` points to the live `HostState` registered for this test.
    let st = unsafe { &*ctx.cast::<HostState>() };
    if gen_num == 1 {
        st.gen1_completions.fetch_add(1, Ordering::SeqCst);
    } else if gen_num == 2 {
        st.gen2_completions.fetch_add(1, Ordering::SeqCst);
    }
    st.timeline
        .lock()
        .expect("timeline lock")
        .push(format!("complete:gen{gen_num}:{local_req}"));
}

const CDYLIB_BODY: &str = r#"
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SurfaceToken { pub surface_id: u32, pub reload_gen: u32 }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DirectOpsHeader {
    pub abi_version: u32,
    pub struct_size: u32,
    pub interface_id: u32,
    pub reserved: u32,
    pub schema_hash: u64,
}

type NvAsyncBytesDone = unsafe extern "C" fn(*mut c_void, u64, i32, *const u8, usize);
type NvDirectCancelFn = unsafe extern "C" fn(*mut c_void, SurfaceToken, u64);

#[repr(C)]
struct MockAsyncHostOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
    start_async: unsafe extern "C" fn(*mut c_void, SurfaceToken, u64, NvAsyncBytesDone, *mut c_void) -> i32,
    cancel: NvDirectCancelFn,
    report_destroyed: unsafe extern "C" fn(*mut c_void, u32),
    report_event_received: unsafe extern "C" fn(*mut c_void, u32, u32),
    report_completion_received: unsafe extern "C" fn(*mut c_void, u32, u64),
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvDirectHostEnv {
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface: SurfaceToken,
    pub env_ctx: *mut c_void,
    pub get_host_ops: Option<unsafe extern "C" fn(*mut c_void, u32, u64, usize) -> *const c_void>,
    pub alloc_async_slot: Option<unsafe extern "C" fn(*mut c_void, SurfaceToken, u64, Option<NvDirectCancelFn>, *mut c_void) -> u64>,
    pub cancel_async_slot: Option<unsafe extern "C" fn(*mut c_void, u64) -> i32>,
    pub async_done: Option<NvAsyncBytesDone>,
    pub wake: Option<unsafe extern "C" fn(*mut c_void)>,
}

#[repr(C)]
pub struct NvDirectHostApi {
    pub bind_direct_host: unsafe extern "C" fn(*mut c_void, *const NvDirectHostEnv),
    pub dispatch_direct_completion:
        unsafe extern "C" fn(*mut c_void, u64, i32, *const u8, usize) -> u32,
    pub dispatch_direct_event:
        unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const u8, usize) -> u32,
}

struct App {
    ops: Option<*const MockAsyncHostOps>,
    local_closures: Vec<(u64, Box<dyn FnOnce(i32, &[u8])>)>,
}

unsafe extern "C" fn create(_: u32) -> *mut c_void {
    Box::into_raw(Box::new(App { ops: None, local_closures: Vec::new() })).cast()
}

unsafe extern "C" fn destroy(h: *mut c_void) {
    let app = unsafe { Box::from_raw(h.cast::<App>()) };
    if let Some(ops) = app.ops {
        unsafe { ((*ops).report_destroyed)((*ops).host_ctx, GEN_NUM) };
    }
    drop(app);
}

unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice {
    NvBufferSlice { ptr: std::ptr::null(), len: 0 }
}

unsafe extern "C" fn dispatch_events(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }

unsafe extern "C" fn bind_direct_host(h: *mut c_void, env_ptr: *const NvDirectHostEnv) {
    let app = unsafe { &mut *h.cast::<App>() };
    if env_ptr.is_null() {
        app.local_closures.clear();
        return;
    }
    let env = unsafe { *env_ptr };
    assert_eq!(env.abi_version, 1, "NvDirectHostEnv abi_version mismatch");
    assert!(
        (env.struct_size as usize) >= core::mem::size_of::<NvDirectHostEnv>(),
        "NvDirectHostEnv struct_size too small"
    );
    let Some(get_ops) = env.get_host_ops else { return };
    let raw = unsafe {
        get_ops(env.env_ctx, TEST_SERVICE_ID, TEST_SCHEMA_HASH, core::mem::size_of::<MockAsyncHostOps>())
    };
    if raw.is_null() { return; }
    let ops = raw.cast::<MockAsyncHostOps>();
    app.ops = Some(ops);

    if GEN_NUM == 1 {
        let alloc = env.alloc_async_slot.expect("alloc_async_slot");
        let done_fn = env.async_done.expect("async_done");
        for i in 1..=16u64 {
            let req_id = unsafe {
                alloc(env.env_ctx, env.surface, i, Some((*ops).cancel), (*ops).host_ctx)
            };
            assert!(req_id != 0, "alloc_async_slot returned 0");
            let ops_copy = ops;
            app.local_closures.push((i, Box::new(move |_st, _bytes| {
                unsafe { ((*ops_copy).report_completion_received)((*ops_copy).host_ctx, GEN_NUM, i) };
            })));
            let rc = unsafe { ((*ops).start_async)((*ops).host_ctx, env.surface, req_id, done_fn, std::ptr::null_mut()) };
            assert_eq!(rc, 0);
        }
    } else if GEN_NUM == 2 {
        let alloc = env.alloc_async_slot.expect("alloc_async_slot");
        let done_fn = env.async_done.expect("async_done");
        let local_id = 99u64;
        let req_id = unsafe {
            alloc(env.env_ctx, env.surface, local_id, Some((*ops).cancel), (*ops).host_ctx)
        };
        assert!(req_id != 0, "gen2 alloc_async_slot returned 0");
        let ops_copy = ops;
        app.local_closures.push((local_id, Box::new(move |st, bytes| {
            assert_eq!(st, 0);
            assert_eq!(bytes, b"gen2-live");
            unsafe { ((*ops_copy).report_completion_received)((*ops_copy).host_ctx, GEN_NUM, local_id) };
        })));
        let rc = unsafe { ((*ops).start_async)((*ops).host_ctx, env.surface, req_id, done_fn, std::ptr::null_mut()) };
        assert_eq!(rc, 0);
    }
}

unsafe extern "C" fn dispatch_direct_completion(
    h: *mut c_void,
    local_req_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) -> u32 {
    let app = unsafe { &mut *h.cast::<App>() };
    let bytes = if len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    if let Some(pos) = app.local_closures.iter().position(|(id, _)| *id == local_req_id) {
        let (_, cb) = app.local_closures.swap_remove(pos);
        cb(status, bytes);
        return 1;
    }
    if let Some(ops) = app.ops {
        unsafe { ((*ops).report_completion_received)((*ops).host_ctx, GEN_NUM, local_req_id) };
    }
    0
}

unsafe extern "C" fn dispatch_direct_event(
    h: *mut c_void,
    service_id: u32,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> u32 {
    let app = unsafe { &mut *h.cast::<App>() };
    if service_id == TEST_SERVICE_ID && event_id == 1 && len >= 4 && !ptr.is_null() {
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        let val = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if let Some(ops) = app.ops {
            unsafe { ((*ops).report_event_received)((*ops).host_ctx, GEN_NUM, val) };
        }
        return 1;
    }
    0
}

static SURFACE: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };
static DIRECT: NvDirectHostApi = NvDirectHostApi {
    bind_direct_host,
    dispatch_direct_completion,
    dispatch_direct_event,
};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
    match id {
        NV_IFACE_SURFACE => (&raw const SURFACE).cast(),
        NV_IFACE_DIRECT_HOST => (&raw const DIRECT).cast(),
        _ => std::ptr::null(),
    }
}
"#;

#[test]
fn tier2_hot_reload_cancels_16_mid_flight_async_before_dlclose_and_replays_retained_events() {
    let _serial = crate::common::serialize_staged_loads();
    let dir = std::env::temp_dir().join(format!(
        "nv_direct_hot_reload_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");

    let build_gen = |name: &str, gen_num: u32| {
        let src = format!(
            "{SHARED_ABI_DEFS}\nconst GEN_NUM: u32 = {gen_num};\nconst TEST_SERVICE_ID: u32 = 0x{TEST_SERVICE_ID:08X};\nconst TEST_SCHEMA_HASH: u64 = 0x{TEST_SCHEMA_HASH:016X};\n{CDYLIB_BODY}"
        );
        compile_test_cdylib(&dir, name, &src)
    };
    let gen1_path = build_gen("direct_gen1", 1);
    let gen2_path = build_gen("direct_gen2", 2);

    let host_state = Arc::new(HostState {
        started: Mutex::new(Vec::new()),
        cancelled: Mutex::new(Vec::new()),
        timeline: Mutex::new(Vec::new()),
        gen1_destroyed: AtomicBool::new(false),
        gen2_events: AtomicUsize::new(0),
        gen2_last_theme: Mutex::new(0),
        gen2_completions: AtomicUsize::new(0),
        gen1_completions: AtomicUsize::new(0),
    });

    let ops = Box::new(MockAsyncHostOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<MockAsyncHostOps>() as u32,
            interface_id: InterfaceId(TEST_SERVICE_ID),
            reserved: 0,
            schema_hash: TEST_SCHEMA_HASH,
        },
        host_ctx: Arc::as_ptr(&host_state).cast_mut().cast(),
        start_async: mock_start_async,
        cancel: mock_cancel,
        report_destroyed: mock_report_destroyed,
        report_event_received: mock_report_event,
        report_completion_received: mock_report_completion,
    });
    let ops_ptr = (&*ops as *const MockAsyncHostOps).cast::<c_void>();
    // SAFETY: `ops` stays pinned and alive until `unregister` at the end of this test.
    let reg_st = unsafe {
        DirectHostRegistry::global().register(
            InterfaceId(TEST_SERVICE_ID),
            TEST_SCHEMA_HASH,
            ops_ptr,
            size_of::<MockAsyncHostOps>(),
        )
    };
    assert_eq!(reg_st, NvModStatus::Ok);

    // Emit a retained theme event before/during Gen1 so Gen2 receives it on reload.
    let theme_bytes = 0xCAFE_1234u32.to_le_bytes();
    // SAFETY: `theme_bytes` is a valid 4-byte slice for the duration of this call.
    let ev_rc = unsafe {
        nv_runtime_direct_event_emit(
            core::ptr::null_mut(),
            SurfaceToken::NULL,
            HostServiceId(TEST_SERVICE_ID),
            TEST_EVENT_THEME,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            theme_bytes.as_ptr(),
            theme_bytes.len(),
        )
    };
    assert_eq!(ev_rc, NvModStatus::Ok.as_i32());

    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::new(11, 1))
        .viewport(Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 })
        .build();

    // Load Gen1 -> launches all 16 async calls into DirectAsyncSlab.
    rt.load_app_module(&gen1_path, false).expect("load Gen1");
    let gen1_token = rt.direct_surface_token().expect("gen1 token");
    assert_eq!(host_state.started.lock().unwrap().len(), IN_FLIGHT);
    let in_flight: Vec<_> = host_state.started.lock().unwrap().clone();

    // Background thread continuously emits retained ThemeSnapshot updates during reload.
    let stop_events = Arc::new(AtomicBool::new(false));
    let stop_events_c = Arc::clone(&stop_events);
    let emitter = thread::spawn(move || {
        let mut seq = 1u32;
        while !stop_events_c.load(Ordering::Acquire) {
            let b = (0xCAFE_0000u32 | (seq & 0xFFFF)).to_le_bytes();
            // SAFETY: `b` is a valid 4-byte stack slice for the duration of this call.
            let _ = unsafe {
                nv_runtime_direct_event_emit(
                    core::ptr::null_mut(),
                    SurfaceToken::NULL,
                    HostServiceId(TEST_SERVICE_ID),
                    TEST_EVENT_THEME,
                    NV_DIRECT_EVENT_FLAG_RETAINED,
                    b.as_ptr(),
                    b.len(),
                )
            };
            seq = seq.wrapping_add(1);
            thread::yield_now();
        }
    });

    // Reload Gen1 -> Gen2 mid-flight!
    rt.load_app_module(&gen2_path, false).expect("reload Gen2");
    let gen2_token = rt.direct_surface_token().expect("gen2 token");
    assert_ne!(gen1_token, gen2_token);

    // Verify all 16 cancel callbacks fired strictly BEFORE Gen1::destroy (which ran before dlclose).
    let cancelled = host_state.cancelled.lock().unwrap().clone();
    assert_eq!(cancelled.len(), IN_FLIGHT, "all 16 in-flight ops must be cancelled");
    for &(tok, _) in &cancelled {
        assert_eq!(tok, gen1_token, "cancel must carry old Gen1 SurfaceToken");
    }
    assert!(host_state.gen1_destroyed.load(Ordering::Acquire), "Gen1 must be destroyed");
    let timeline = host_state.timeline.lock().unwrap().clone();
    let destroy_pos = timeline.iter().position(|e| e == "destroy:gen1").expect("destroy:gen1 recorded");
    let cancel_count_before_destroy = timeline[..destroy_pos]
        .iter()
        .filter(|e| e.starts_with("cancel:"))
        .count();
    assert_eq!(
        cancel_count_before_destroy, IN_FLIGHT,
        "all 16 host_cancel calls must precede destroy:gen1"
    );

    // Now fire late `nv_runtime_direct_async_done` from 16 background threads AFTER Gen1 is dlclosed!
    let late_threads: Vec<_> = in_flight
        .iter()
        .map(|&(_tok, req_id, on_done, done_ctx)| {
            let raw_ctx = done_ctx as usize;
            thread::spawn(move || {
                let payload = b"late-gen1-result";
                // SAFETY: `on_done` is the non-reloaded `nv_runtime_direct_async_done` symbol.
                unsafe {
                    on_done(
                        raw_ctx as *mut c_void,
                        req_id,
                        NvModStatus::Ok.as_i32(),
                        payload.as_ptr(),
                        payload.len(),
                    );
                }
            })
        })
        .collect();
    for t in late_threads {
        t.join().expect("late completion thread");
    }

    // Tick Gen2 -> retained ThemeSnapshot replays cleanly, and ZERO late Gen1 completions reach Gen2!
    let _ = rt.tick(0.016);
    assert!(
        host_state.gen2_events.load(Ordering::SeqCst) >= 1,
        "Gen2 must receive replayed retained ThemeSnapshot"
    );
    assert_eq!(
        *host_state.gen2_last_theme.lock().unwrap() & 0xFFFF_0000,
        0xCAFE_0000
    );
    assert_eq!(
        host_state.gen2_completions.load(Ordering::SeqCst),
        0,
        "stale Gen1 completions must NEVER be delivered to Gen2"
    );

    // Complete Gen2's own live async slot and verify exact payload delivery through (ptr, len) ABI!
    let gen2_req = host_state
        .started
        .lock()
        .unwrap()
        .iter()
        .find(|&&(tok, _, _, _)| tok == gen2_token)
        .copied()
        .expect("Gen2 must have started its own async op");
    let live_payload = b"gen2-live";
    // SAFETY: `gen2_req.2` is the non-reloaded `nv_runtime_direct_async_done` symbol.
    unsafe {
        (gen2_req.2)(
            gen2_req.3,
            gen2_req.1,
            NvModStatus::Ok.as_i32(),
            live_payload.as_ptr(),
            live_payload.len(),
        );
    }
    let _ = rt.tick(0.016);
    assert_eq!(
        host_state.gen2_completions.load(Ordering::SeqCst),
        1,
        "Gen2 must receive its own live async completion with exact payload"
    );

    // Drop SurfaceRuntime WHILE background threads hammer late async_done and event_emit -> 0 UAF!
    let hammer_stop = Arc::new(AtomicBool::new(false));
    let hammer_stop_c = Arc::clone(&hammer_stop);
    let stale_ids: Vec<u64> = in_flight.iter().map(|x| x.1).collect();
    let hammer = thread::spawn(move || {
        let start = Instant::now();
        while !hammer_stop_c.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(2) {
            for &id in &stale_ids {
                // SAFETY: `nv_runtime_direct_async_done` is thread-safe and tolerates stale/dropped IDs.
                unsafe {
                    nv_runtime_direct_async_done(
                        core::ptr::null_mut(),
                        id,
                        NvModStatus::Ok.as_i32(),
                        b"x".as_ptr(),
                        1,
                    );
                }
            }
            thread::yield_now();
        }
    });

    drop(rt);
    thread::sleep(Duration::from_millis(15));
    hammer_stop.store(true, Ordering::Release);
    stop_events.store(true, Ordering::Release);
    hammer.join().expect("hammer thread");
    emitter.join().expect("emitter thread");

    assert!(DirectHostRegistry::global().unregister(
        InterfaceId(TEST_SERVICE_ID),
        TEST_SCHEMA_HASH,
        ops_ptr
    ));
    drop(ops);
    let _ = std::fs::remove_dir_all(&dir);
}
