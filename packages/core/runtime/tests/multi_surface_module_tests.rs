//! Multi-surface shared `NveAppModule` integration tests:
//! - single staged `dlopen` (`staged_loads == 1`) & static-address parity across surfaces
//! - `NVE_RUNTIME_FLAG_HEADLESS` zero-scene controller surface
//! - atomic multi-surface `rt_module_reload` + snapshot/restore
//! - reverse teardown (`module_destroy` before `destroy(rt1/rt2)`)
//! - failed mid-reload rollback (`SceneBusy` on surface 2/2 & Gen 2 create failure)
//! - real `cdylib` cross-surface shared-state mutation waking & re-rendering peer via `NveHostCallbacks`
//! - `module_from_interface(None)` null safety (`[INV:multi-surface-shared-dylib]`).

#[path = "../../engine/tests/loader_common/mod.rs"]
mod loader_common;

use core::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};
use nve_abi::{
    NveBufferSlice, NveMapEntry, NveRuntimeApi, NveRuntimeConfig, NveRuntimeStatus, NveSceneView,
    NveStrSlice, NveValue, NVE_RUNTIME_ABI_VERSION, NVE_RUNTIME_FLAG_HEADLESS,
};
use nve_engine::loader::StagedDylib;
use nve_runtime::{nve_runtime_get_interface, RuntimeModule};

fn get_api() -> NveRuntimeApi {
    let ptr = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
    assert!(!ptr.is_null());
    // SAFETY: Static vtable returned for matching ABI version.
    unsafe { *ptr }
}

fn make_shared_module_cdylib_src(gen_tag: u32, fail_surface_id: u32) -> String {
    format!(
        r#"
{SHARED_ABI_DEFS}
use std::sync::atomic::{{AtomicU64, Ordering}};
use std::sync::Mutex;

static SHARED_COUNTER: AtomicU64 = AtomicU64::new(0);
static SHARED_VALUE: AtomicU64 = AtomicU64::new(1);
const GEN_TAG: u32 = {gen_tag};
const FAIL_SURFACE_ID: u32 = {fail_surface_id};
const SERVICE_WINDOW: u32 = 0x0002;
const METHOD_WINDOW_REQUEST_FRAME: u32 = 1;

struct PeerHost(NveHostCallbacks);
unsafe impl Send for PeerHost {{}}

static PEER_HOSTS: Mutex<Vec<(u32, PeerHost)>> = Mutex::new(Vec::new());

struct SurfaceInst {{
    surface_id: u32,
    key: Vec<u8>,
    restored_from_gen: u32,
    rendered_value: u64,
    render_calls: u64,
    snapshot_buf: Vec<u8>,
    empty_frame: [u8; 0],
}}

unsafe extern "C" fn s_create(surface_id: u32) -> *mut c_void {{
    if FAIL_SURFACE_ID != 0 && surface_id == FAIL_SURFACE_ID {{
        return std::ptr::null_mut();
    }}
    SHARED_COUNTER.fetch_add(1, Ordering::AcqRel);
    Box::into_raw(Box::new(SurfaceInst {{
        surface_id,
        key: Vec::new(),
        restored_from_gen: 0,
        rendered_value: 0,
        render_calls: 0,
        snapshot_buf: Vec::new(),
        empty_frame: [],
    }})) as *mut c_void
}}

unsafe extern "C" fn s_destroy(ctx: *mut c_void) {{
    if !ctx.is_null() {{
        let inst = unsafe {{ Box::from_raw(ctx as *mut SurfaceInst) }};
        if let Ok(mut peers) = PEER_HOSTS.lock() {{
            peers.retain(|(sid, _)| *sid != inst.surface_id);
        }}
    }}
}}

unsafe extern "C" fn s_render(ctx: *mut c_void, _ts: u64) -> NveBufferSlice {{
    let inst = unsafe {{ &mut *(ctx as *mut SurfaceInst) }};
    inst.rendered_value = SHARED_VALUE.load(Ordering::Acquire);
    inst.render_calls += 1;
    NveBufferSlice {{ ptr: inst.empty_frame.as_ptr(), len: 0 }}
}}

unsafe extern "C" fn s_dispatch(_ctx: *mut c_void, _events: NveEventBatch) -> u32 {{
    0
}}

unsafe extern "C" fn h_bind_host(ctx: *mut c_void, cb: *const NveHostCallbacks) {{
    if ctx.is_null() {{
        return;
    }}
    let inst = unsafe {{ &*(ctx as *const SurfaceInst) }};
    if let Ok(mut peers) = PEER_HOSTS.lock() {{
        peers.retain(|(sid, _)| *sid != inst.surface_id);
        if !cb.is_null() {{
            peers.push((inst.surface_id, PeerHost(unsafe {{ *cb }})));
        }}
    }}
}}

unsafe extern "C" fn h_dispatch_host_events(_ctx: *mut c_void, _batch: NveBufferSlice) -> u32 {{
    0
}}

unsafe extern "C" fn c_set_props(ctx: *mut c_void, entries: *const NveMapEntry, count: u32) -> u32 {{
    if ctx.is_null() || entries.is_null() {{
        return 0;
    }}
    let inst = unsafe {{ &mut *(ctx as *mut SurfaceInst) }};
    let slice = unsafe {{ std::slice::from_raw_parts(entries, count as usize) }};
    for entry in slice {{
        let kbytes = if entry.key.ptr.is_null() || entry.key.len == 0 {{
            &[][..]
        }} else {{
            unsafe {{ std::slice::from_raw_parts(entry.key.ptr, entry.key.len) }}
        }};
        if kbytes == b"surface_key" && entry.value.tag == 4 {{
            let ptr = entry.value.payload[0] as usize as *const u8;
            let len = entry.value.payload[1] as usize;
            if !ptr.is_null() && len > 0 {{
                inst.key = unsafe {{ std::slice::from_raw_parts(ptr, len) }}.to_vec();
            }}
        }} else if kbytes == b"shared_val" && entry.value.tag == 2 {{
            let next_val = entry.value.payload[0];
            SHARED_VALUE.store(next_val, Ordering::Release);
            let snapshot_peers: Vec<(u32, NveHostCallbacks)> = PEER_HOSTS
                .lock()
                .map(|g| g.iter().map(|(sid, p)| (*sid, p.0)).collect())
                .unwrap_or_default();
            for (_, cb) in snapshot_peers {{
                if let Some(invoke) = cb.invoke {{
                    let mut out_len = 0usize;
                    unsafe {{
                        let _ = invoke(
                            cb.host_ctx,
                            SERVICE_WINDOW,
                            METHOD_WINDOW_REQUEST_FRAME,
                            0,
                            NveBufferSlice {{ ptr: std::ptr::null(), len: 0 }},
                            std::ptr::null_mut(),
                            0,
                            &raw mut out_len,
                        );
                    }}
                }}
            }}
        }}
    }}
    1
}}

unsafe extern "C" fn c_drain(_ctx: *mut c_void) -> NveEventBatch {{
    NveEventBatch {{
        events: std::ptr::null(),
        bytes: std::ptr::null(),
        event_count: 0,
        bytes_len: 0,
    }}
}}

unsafe extern "C" fn d_hot_patch(_ctx: *mut c_void, _patch: NveBufferSlice) -> u32 {{
    0
}}

unsafe extern "C" fn d_snapshot(ctx: *mut c_void) -> NveBufferSlice {{
    let inst = unsafe {{ &mut *(ctx as *mut SurfaceInst) }};
    inst.snapshot_buf.clear();
    let static_addr = (&raw const SHARED_COUNTER) as usize as u64;
    let counter_val = SHARED_COUNTER.load(Ordering::Acquire);
    inst.snapshot_buf.extend_from_slice(&static_addr.to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&counter_val.to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&GEN_TAG.to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&inst.restored_from_gen.to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&inst.surface_id.to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&(inst.key.len() as u32).to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&inst.rendered_value.to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&inst.render_calls.to_le_bytes());
    inst.snapshot_buf.extend_from_slice(&inst.key);
    NveBufferSlice {{
        ptr: inst.snapshot_buf.as_ptr(),
        len: inst.snapshot_buf.len(),
    }}
}}

unsafe extern "C" fn d_restore(ctx: *mut c_void, state: NveBufferSlice) {{
    if ctx.is_null() || state.ptr.is_null() || state.len < 48 {{
        return;
    }}
    let inst = unsafe {{ &mut *(ctx as *mut SurfaceInst) }};
    let bytes = unsafe {{ std::slice::from_raw_parts(state.ptr, state.len) }};
    inst.restored_from_gen = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let key_len = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
    if 48 + key_len <= bytes.len() {{
        inst.key = bytes[48..48 + key_len].to_vec();
    }}
}}

static SURFACE_API: NveSurfaceApi = NveSurfaceApi {{
    create: s_create,
    destroy: s_destroy,
    render: s_render,
    dispatch_events: s_dispatch,
}};

static COMPONENT_API: NveComponentApi = NveComponentApi {{
    set_props: c_set_props,
    drain_emitted_events: c_drain,
}};

static DEV_API: NveDevApi = NveDevApi {{
    apply_hot_patch: d_hot_patch,
    snapshot_state: d_snapshot,
    restore_state: d_restore,
}};

static HOST_API: NveHostApi = NveHostApi {{
    bind_host: h_bind_host,
    dispatch_host_events: h_dispatch_host_events,
}};

#[unsafe(no_mangle)]
pub extern "C" fn nve_get_interface(interface_id: u32) -> *const c_void {{
    match interface_id {{
        1 => (&raw const SURFACE_API) as *const c_void,
        3 => (&raw const COMPONENT_API) as *const c_void,
        4 => (&raw const DEV_API) as *const c_void,
        5 => (&raw const HOST_API) as *const c_void,
        _ => std::ptr::null(),
    }}
}}
"#
    )
}

#[derive(Debug, PartialEq, Eq)]
struct DecodedSnapshot {
    static_addr: u64,
    counter_val: u64,
    gen_tag: u32,
    restored_from_gen: u32,
    surface_id: u32,
    rendered_value: u64,
    render_calls: u64,
    key: String,
}

fn decode_snapshot(bytes: &[u8]) -> DecodedSnapshot {
    assert!(bytes.len() >= 48, "snapshot too short: {}", bytes.len());
    let static_addr = u64::from_le_bytes(bytes[0..8].try_into().expect("addr"));
    let counter_val = u64::from_le_bytes(bytes[8..16].try_into().expect("counter"));
    let gen_tag = u32::from_le_bytes(bytes[16..20].try_into().expect("gen"));
    let restored_from_gen = u32::from_le_bytes(bytes[20..24].try_into().expect("restored"));
    let surface_id = u32::from_le_bytes(bytes[24..28].try_into().expect("sid"));
    let key_len = u32::from_le_bytes(bytes[28..32].try_into().expect("klen")) as usize;
    let rendered_value = u64::from_le_bytes(bytes[32..40].try_into().expect("rval"));
    let render_calls = u64::from_le_bytes(bytes[40..48].try_into().expect("rcalls"));
    let key = std::str::from_utf8(&bytes[48..48 + key_len])
        .expect("utf8 key")
        .to_owned();
    DecodedSnapshot {
        static_addr,
        counter_val,
        gen_tag,
        restored_from_gen,
        surface_id,
        rendered_value,
        render_calls,
        key,
    }
}

fn read_snapshot_via_runtime_c_abi(api: &NveRuntimeApi, rt: *mut c_void) -> DecodedSnapshot {
    let mut slice = NveBufferSlice::from_slice(&[]);
    // SAFETY: `rt` is a valid `SurfaceRuntime` handle created by `api.create`.
    let rc = unsafe { (api.snapshot_state)(rt, &raw mut slice) };
    assert_eq!(rc, NveRuntimeStatus::Ok.as_i32(), "snapshot_state failed");
    assert!(!slice.ptr.is_null() && slice.len >= 48);
    // SAFETY: `slice` is valid until the next runtime call on `rt`.
    let bytes = unsafe { std::slice::from_raw_parts(slice.ptr, slice.len) };
    decode_snapshot(bytes)
}

unsafe extern "C" fn count_wake(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` points to an `AtomicUsize` kept alive until `clear_wake_callback`.
        unsafe { &*(ctx as *const AtomicUsize) }.fetch_add(1, Ordering::AcqRel);
    }
}

static STAGED_LOAD_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn shared_dylib_multi_surface_static_parity_headless_and_atomic_reload() {
    let _serial = STAGED_LOAD_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDirGuard::new("multi-surface-module");
    let gen1_path = compile_test_cdylib(
        tmp.path(),
        "nve_ms_gen1",
        &make_shared_module_cdylib_src(1, 0),
    );
    let gen2_path = compile_test_cdylib(
        tmp.path(),
        "nve_ms_gen2",
        &make_shared_module_cdylib_src(2, 0),
    );

    let api = get_api();
    assert_eq!(api.abi_version, NVE_RUNTIME_ABI_VERSION);

    // Passing `None` (C `NULL`) to `module_from_interface` must return NULL cleanly (zero UB).
    // SAFETY: Valid C ABI call with null callback.
    assert!(unsafe { (api.module_from_interface)(None) }.is_null());

    let loads_before = StagedDylib::total_staged_loads();
    let gen1_str = gen1_path.to_str().expect("utf8 path");
    // SAFETY: `gen1_str` is valid UTF-8 for the duration of `module_load`.
    let module = unsafe { (api.module_load)(NveStrSlice::from_str(gen1_str)) };
    assert!(!module.is_null(), "module_load(gen1) must succeed");

    let cfg_headless = NveRuntimeConfig {
        width: 1.0,
        height: 1.0,
        scale_factor: 1.0,
        surface_id: 1,
        flags: NVE_RUNTIME_FLAG_HEADLESS,
        _reserved: 0,
    };
    let cfg_popover = NveRuntimeConfig {
        width: 340.0,
        height: 480.0,
        scale_factor: 2.0,
        surface_id: 2,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: Valid config structs passed to `api.create`.
    let rt1 = unsafe { (api.create)(&raw const cfg_headless) };
    // SAFETY: Valid config structs passed to `api.create`.
    let rt2 = unsafe { (api.create)(&raw const cfg_popover) };
    assert!(!rt1.is_null() && !rt2.is_null());

    // Headless surface allocates zero scene view.
    let mut headless_view = NveSceneView::default();
    assert_eq!(
        // SAFETY: Valid runtime handle and writable view.
        unsafe { (api.scene_acquire)(rt1, &raw mut headless_view) },
        NveRuntimeStatus::Ok.as_i32()
    );
    assert_eq!(headless_view.node_capacity, 0);
    assert_eq!(
        // SAFETY: Paired with `scene_acquire`.
        unsafe { (api.scene_release)(rt1) },
        NveRuntimeStatus::Ok.as_i32()
    );

    // Install wake callback on Surface 2 to observe cross-surface `cdylib` wakes.
    let wakes_s2 = Arc::new(AtomicUsize::new(0));
    assert_eq!(
        // SAFETY: `wakes_s2` outlives wake registration (cleared before destroy).
        unsafe { (api.set_wake_callback)(rt2, Some(count_wake), Arc::as_ptr(&wakes_s2) as *mut c_void) },
        NveRuntimeStatus::Ok.as_i32()
    );

    // Attach BOTH surfaces to the single shared module.
    assert_eq!(
        // SAFETY: Valid handles and UTF-8 slices.
        unsafe {
            (api.attach_module)(
                rt1,
                module,
                NveStrSlice::from_str("controller"),
                NveBufferSlice::from_slice(&[]),
            )
        },
        NveRuntimeStatus::Ok.as_i32()
    );
    assert_eq!(
        // SAFETY: Valid handles and UTF-8 slices.
        unsafe {
            (api.attach_module)(
                rt2,
                module,
                NveStrSlice::from_str("popover"),
                NveBufferSlice::from_slice(&[]),
            )
        },
        NveRuntimeStatus::Ok.as_i32()
    );

    // Exactly ONE staged dylib load for both surfaces.
    let loads_after_gen1 = StagedDylib::total_staged_loads();
    assert_eq!(loads_after_gen1 - loads_before, 1);

    let mut changed = 0u32;
    // SAFETY: Valid runtime handles.
    assert_eq!(unsafe { (api.tick)(rt1, 0.016, &raw mut changed) }, NveRuntimeStatus::Ok.as_i32());
    // SAFETY: Valid runtime handles.
    assert_eq!(unsafe { (api.tick)(rt2, 0.016, &raw mut changed) }, NveRuntimeStatus::Ok.as_i32());

    let snap1 = read_snapshot_via_runtime_c_abi(&api, rt1);
    let snap2 = read_snapshot_via_runtime_c_abi(&api, rt2);
    assert_ne!(snap1.static_addr, 0);
    assert_eq!(snap1.static_addr, snap2.static_addr);
    assert_eq!(snap1.counter_val, 2);
    assert_eq!(snap1.gen_tag, 1);
    assert_eq!(snap2.gen_tag, 1);
    assert_eq!(snap2.rendered_value, 1);
    assert_eq!(snap1.key, "controller");
    assert_eq!(snap2.key, "popover");

    // Cross-surface `cdylib` shared-state mutation on Surface 1 wakes Surface 2 via `NveHostCallbacks`
    // (`METHOD_WINDOW_REQUEST_FRAME`) and causes Surface 2 to re-render the new value (`99`).
    let wakes_before = wakes_s2.load(Ordering::Acquire);
    let prop = NveMapEntry::new("shared_val", NveValue::i64(99));
    assert_eq!(
        // SAFETY: Valid runtime handle and prop entry.
        unsafe { (api.set_props)(rt1, &raw const prop, 1, &raw mut changed) },
        NveRuntimeStatus::Ok.as_i32()
    );
    assert!(
        wakes_s2.load(Ordering::Acquire) > wakes_before,
        "mutating shared cdylib state on Surface 1 must wake Surface 2 via NveHostCallbacks"
    );
    // SAFETY: Valid runtime handle.
    assert_eq!(unsafe { (api.tick)(rt2, 0.016, &raw mut changed) }, NveRuntimeStatus::Ok.as_i32());
    let snap2_after = read_snapshot_via_runtime_c_abi(&api, rt2);
    assert_eq!(snap2_after.rendered_value, 99);
    assert!(snap2_after.render_calls > snap2.render_calls);

    // Atomic multi-surface reload to Gen 2.
    let gen2_str = gen2_path.to_str().expect("utf8 path");
    assert_eq!(
        // SAFETY: Valid module handle and UTF-8 slice.
        unsafe { (api.module_reload)(module, NveStrSlice::from_str(gen2_str), 1) },
        NveRuntimeStatus::Ok.as_i32()
    );
    assert_eq!(StagedDylib::total_staged_loads() - loads_after_gen1, 1);

    let snap1_g2 = read_snapshot_via_runtime_c_abi(&api, rt1);
    let snap2_g2 = read_snapshot_via_runtime_c_abi(&api, rt2);
    assert_eq!(snap1_g2.gen_tag, 2);
    assert_eq!(snap2_g2.gen_tag, 2);
    assert_eq!(snap1_g2.restored_from_gen, 1);
    assert_eq!(snap2_g2.restored_from_gen, 1);
    assert_eq!(snap1_g2.static_addr, snap2_g2.static_addr);
    assert_ne!(snap1_g2.static_addr, snap1.static_addr);
    assert_eq!(snap1_g2.key, "controller");
    assert_eq!(snap2_g2.key, "popover");

    let rust_mod = RuntimeModule::load(&gen1_path).expect("rust RuntimeModule::load");
    assert_eq!(rust_mod.generation(), 1);
    assert_eq!(rust_mod.attached_count(), 0);
    drop(rust_mod);

    // SAFETY: Clear wake callback and destroy all handles cleanly.
    unsafe {
        let _ = (api.set_wake_callback)(rt2, None, std::ptr::null_mut());
        (api.destroy)(rt1);
        (api.destroy)(rt2);
        (api.module_destroy)(module);
    }
}

#[test]
fn reverse_teardown_and_failed_reload_rollback_preserve_gen1() {
    let _serial = STAGED_LOAD_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDirGuard::new("multi-surface-rollback");
    let gen1_path = compile_test_cdylib(
        tmp.path(),
        "nve_ms_rb_gen1",
        &make_shared_module_cdylib_src(1, 0),
    );
    // Gen 2 intentionally fails `s_create` for `surface_id == 2` to verify zero mixed generations.
    let bad_gen2_path = compile_test_cdylib(
        tmp.path(),
        "nve_ms_rb_bad_gen2",
        &make_shared_module_cdylib_src(2, 2),
    );

    let api = get_api();
    let module =
        // SAFETY: Valid UTF-8 path slice.
        unsafe { (api.module_load)(NveStrSlice::from_str(gen1_path.to_str().expect("utf8"))) };
    assert!(!module.is_null());

    let cfg1 = NveRuntimeConfig {
        width: 320.0,
        height: 240.0,
        scale_factor: 1.0,
        surface_id: 1,
        flags: 0,
        _reserved: 0,
    };
    let cfg2 = NveRuntimeConfig {
        surface_id: 2,
        ..cfg1
    };
    // SAFETY: Valid configs.
    let rt1 = unsafe { (api.create)(&raw const cfg1) };
    // SAFETY: Valid configs.
    let rt2 = unsafe { (api.create)(&raw const cfg2) };
    assert!(!rt1.is_null() && !rt2.is_null());

    // SAFETY: Valid handles.
    unsafe {
        assert_eq!(
            (api.attach_module)(rt1, module, NveStrSlice::from_str("s1"), NveBufferSlice::EMPTY),
            NveRuntimeStatus::Ok.as_i32()
        );
        assert_eq!(
            (api.attach_module)(rt2, module, NveStrSlice::from_str("s2"), NveBufferSlice::EMPTY),
            NveRuntimeStatus::Ok.as_i32()
        );
    }

    // (1) Failed mid-reload due to `SceneBusy` on Surface 2 of 2: must roll back completely!
    let mut held_view = NveSceneView::default();
    assert_eq!(
        // SAFETY: Valid runtime handle.
        unsafe { (api.scene_acquire)(rt2, &raw mut held_view) },
        NveRuntimeStatus::Ok.as_i32()
    );
    // SAFETY: Valid module handle and UTF-8 slice.
    let busy_rc = unsafe {
        (api.module_reload)(
            module,
            NveStrSlice::from_str(gen1_path.to_str().expect("utf8")),
            1,
        )
    };
    assert_eq!(busy_rc, NveRuntimeStatus::Busy.as_i32());
    assert_eq!(
        // SAFETY: Release held scene lock.
        unsafe { (api.scene_release)(rt2) },
        NveRuntimeStatus::Ok.as_i32()
    );
    assert_eq!(read_snapshot_via_runtime_c_abi(&api, rt1).gen_tag, 1);
    assert_eq!(read_snapshot_via_runtime_c_abi(&api, rt2).gen_tag, 1);

    // (2) Failed mid-reload due to Gen 2 `s_create` returning NULL for Surface 2 of 2:
    //     Surface 1 must NOT be left on Gen 2!
    // SAFETY: Valid module handle and UTF-8 slice.
    let fail_rc = unsafe {
        (api.module_reload)(
            module,
            NveStrSlice::from_str(bad_gen2_path.to_str().expect("utf8")),
            1,
        )
    };
    assert_ne!(fail_rc, NveRuntimeStatus::Ok.as_i32());
    assert_eq!(read_snapshot_via_runtime_c_abi(&api, rt1).gen_tag, 1);
    assert_eq!(read_snapshot_via_runtime_c_abi(&api, rt2).gen_tag, 1);

    // (3) Reverse teardown: destroy `module` BEFORE `rt1` and `rt2`.
    //     Both surfaces retain their own `Arc<StagedDylib>` and keep ticking until destroyed.
    // SAFETY: Valid handles; reverse teardown order explicitly supported.
    unsafe {
        (api.module_destroy)(module);
        let mut changed = 0u32;
        assert_eq!((api.tick)(rt1, 0.016, &raw mut changed), NveRuntimeStatus::Ok.as_i32());
        assert_eq!((api.tick)(rt2, 0.016, &raw mut changed), NveRuntimeStatus::Ok.as_i32());
        assert_eq!(read_snapshot_via_runtime_c_abi(&api, rt1).gen_tag, 1);
        assert_eq!(read_snapshot_via_runtime_c_abi(&api, rt2).gen_tag, 1);
        (api.destroy)(rt1);
        (api.destroy)(rt2);
    }
}
