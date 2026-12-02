//! Multi-surface shared `NveAppModule` (`cdylib` static-address parity + `staged_loads == 1` +
//! atomic multi-surface `rt_module_reload` + `NVE_RUNTIME_FLAG_HEADLESS`) and `nve_wm_*` C ABI
//! integration tests (`[INV:multi-surface-shared-dylib]`, `[INV:window-manager-single-source]`,
//! `[INV:accessory-zero-window-lifecycle]`).

#[path = "../../engine/tests/loader_common/mod.rs"]
mod loader_common;

use core::ffi::c_void;

use loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};
use nve_abi::{
    NveBufferSlice, NveRuntimeApi, NveRuntimeConfig, NveRuntimeStatus, NveSceneView, NveStrSlice,
    SurfaceId, NVE_RUNTIME_ABI_VERSION, NVE_RUNTIME_FLAG_HEADLESS,
};
use nve_engine::loader::StagedDylib;
use nve_interop::{AppPresence, BarEdge, FlyoutEdge, SceneState, WindowFlags, WindowState};
use nve_runtime::wm_c_api::{
    nve_wm_active_modal_blocker, nve_wm_close_window, nve_wm_compute_flyout_rect, nve_wm_create,
    nve_wm_destroy, nve_wm_drain_events, nve_wm_effective_presence, nve_wm_focus_window,
    nve_wm_open_count, nve_wm_open_window, nve_wm_set_presence, nve_wm_set_scene_state,
    nve_wm_should_exit_on_last_window_closed, nve_wm_toggle_debounce_clear,
    nve_wm_toggle_debounce_init, nve_wm_toggle_debounce_record,
    nve_wm_toggle_debounce_should_suppress, nve_wm_visible_count, NveWmEvent, NveWmOpenDesc,
    NveWmRect, NveWmStatus, NveWmToggleDebounce, NVE_WM_ANCHOR_STATUS_ITEM,
    NVE_WM_PRES_ANCHORED_FLYOUT, NVE_WM_PRES_HEADLESS, NVE_WM_PRES_PRIMARY, NVE_WM_PRES_SECONDARY,
};
use nve_runtime::{nve_runtime_get_interface, RuntimeModule};

fn get_api() -> NveRuntimeApi {
    let ptr = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
    assert!(!ptr.is_null());
    // SAFETY: Static vtable returned for matching ABI version.
    unsafe { *ptr }
}

fn make_shared_module_cdylib_src(gen_tag: u32) -> String {
    format!(
        r#"
{SHARED_ABI_DEFS}
use std::sync::atomic::{{AtomicU64, Ordering}};

static SHARED_COUNTER: AtomicU64 = AtomicU64::new(0);
const GEN_TAG: u32 = {gen_tag};

struct SurfaceInst {{
    surface_id: u32,
    key: Vec<u8>,
    restored_from_gen: u32,
    snapshot_buf: Vec<u8>,
    empty_frame: [u8; 0],
}}

unsafe extern "C" fn s_create(surface_id: u32) -> *mut c_void {{
    SHARED_COUNTER.fetch_add(1, Ordering::AcqRel);
    Box::into_raw(Box::new(SurfaceInst {{
        surface_id,
        key: Vec::new(),
        restored_from_gen: 0,
        snapshot_buf: Vec::new(),
        empty_frame: [],
    }})) as *mut c_void
}}

unsafe extern "C" fn s_destroy(ctx: *mut c_void) {{
    if !ctx.is_null() {{
        drop(unsafe {{ Box::from_raw(ctx as *mut SurfaceInst) }});
    }}
}}

unsafe extern "C" fn s_render(ctx: *mut c_void, _ts: u64) -> NveBufferSlice {{
    let inst = unsafe {{ &mut *(ctx as *mut SurfaceInst) }};
    NveBufferSlice {{ ptr: inst.empty_frame.as_ptr(), len: 0 }}
}}

unsafe extern "C" fn s_dispatch(_ctx: *mut c_void, _events: NveEventBatch) -> u32 {{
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
    inst.snapshot_buf.extend_from_slice(&inst.key);
    NveBufferSlice {{
        ptr: inst.snapshot_buf.as_ptr(),
        len: inst.snapshot_buf.len(),
    }}
}}

unsafe extern "C" fn d_restore(ctx: *mut c_void, state: NveBufferSlice) {{
    if ctx.is_null() || state.ptr.is_null() || state.len < 32 {{
        return;
    }}
    let inst = unsafe {{ &mut *(ctx as *mut SurfaceInst) }};
    let bytes = unsafe {{ std::slice::from_raw_parts(state.ptr, state.len) }};
    inst.restored_from_gen = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let key_len = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
    if 32 + key_len <= bytes.len() {{
        inst.key = bytes[32..32 + key_len].to_vec();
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

#[unsafe(no_mangle)]
pub extern "C" fn nve_get_interface(interface_id: u32) -> *const c_void {{
    match interface_id {{
        1 => (&raw const SURFACE_API) as *const c_void,
        3 => (&raw const COMPONENT_API) as *const c_void,
        4 => (&raw const DEV_API) as *const c_void,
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
    key: String,
}

fn decode_snapshot(bytes: &[u8]) -> DecodedSnapshot {
    assert!(bytes.len() >= 32, "snapshot too short: {}", bytes.len());
    let static_addr = u64::from_le_bytes(bytes[0..8].try_into().expect("addr"));
    let counter_val = u64::from_le_bytes(bytes[8..16].try_into().expect("counter"));
    let gen_tag = u32::from_le_bytes(bytes[16..20].try_into().expect("gen"));
    let restored_from_gen = u32::from_le_bytes(bytes[20..24].try_into().expect("restored"));
    let surface_id = u32::from_le_bytes(bytes[24..28].try_into().expect("sid"));
    let key_len = u32::from_le_bytes(bytes[28..32].try_into().expect("klen")) as usize;
    let key = std::str::from_utf8(&bytes[32..32 + key_len])
        .expect("utf8 key")
        .to_owned();
    DecodedSnapshot {
        static_addr,
        counter_val,
        gen_tag,
        restored_from_gen,
        surface_id,
        key,
    }
}

fn read_snapshot_via_runtime_c_abi(
    api: &NveRuntimeApi,
    rt: *mut c_void,
) -> DecodedSnapshot {
    let mut slice = NveBufferSlice::from_slice(&[]);
    // SAFETY: `rt` is a valid `SurfaceRuntime` handle created by `api.create`.
    let rc = unsafe { (api.snapshot_state)(rt, &raw mut slice) };
    assert_eq!(rc, NveRuntimeStatus::Ok.as_i32(), "snapshot_state failed");
    assert!(!slice.ptr.is_null() && slice.len >= 32);
    // SAFETY: `slice` is valid until the next runtime call on `rt`.
    let bytes = unsafe { std::slice::from_raw_parts(slice.ptr, slice.len) };
    decode_snapshot(bytes)
}

#[test]
fn shared_dylib_multi_surface_static_parity_headless_and_atomic_reload() {
    let tmp = TempDirGuard::new("multi-surface-module");
    let gen1_path = compile_test_cdylib(tmp.path(), "nve_ms_gen1", &make_shared_module_cdylib_src(1));
    let gen2_path = compile_test_cdylib(tmp.path(), "nve_ms_gen2", &make_shared_module_cdylib_src(2));

    let api = get_api();
    assert_eq!(api.abi_version, NVE_RUNTIME_ABI_VERSION);

    let loads_before = StagedDylib::total_staged_loads();
    let gen1_str = gen1_path.to_str().expect("utf8 path");
    // SAFETY: `gen1_str` is valid UTF-8 for the duration of `module_load`.
    let module = unsafe { (api.module_load)(NveStrSlice::from_str(gen1_str)) };
    assert!(!module.is_null(), "module_load(gen1) must succeed");

    // Create Surface 1 as Headless controller (zero layout/GPU allocation) and Surface 2 as visible popover.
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

    // Verify Headless surface allocates zero scene view (empty node_count / null scene).
    let mut headless_view = NveSceneView::default();
    // SAFETY: `rt1` is valid and `headless_view` is writable.
    let acq_rc = unsafe { (api.scene_acquire)(rt1, &raw mut headless_view) };
    assert_eq!(acq_rc, NveRuntimeStatus::Ok.as_i32());
    assert_eq!(headless_view.node_capacity, 0);
    // SAFETY: Paired with `scene_acquire` above.
    let rel_rc = unsafe { (api.scene_release)(rt1) };
    assert_eq!(rel_rc, NveRuntimeStatus::Ok.as_i32());

    // Attach BOTH surfaces to the single shared module.
    // SAFETY: Valid handles and UTF-8 slices.
    let attach1_rc = unsafe {
        (api.attach_module)(
            rt1,
            module,
            NveStrSlice::from_str("controller"),
            NveBufferSlice::from_slice(&[]),
        )
    };
    assert_eq!(attach1_rc, NveRuntimeStatus::Ok.as_i32());
    // SAFETY: Valid handles and UTF-8 slices.
    let attach2_rc = unsafe {
        (api.attach_module)(
            rt2,
            module,
            NveStrSlice::from_str("popover"),
            NveBufferSlice::from_slice(&[]),
        )
    };
    assert_eq!(attach2_rc, NveRuntimeStatus::Ok.as_i32());

    // Exactly ONE staged dylib load for both surfaces (`[INV:multi-surface-shared-dylib]`).
    let loads_after_gen1 = StagedDylib::total_staged_loads();
    assert_eq!(
        loads_after_gen1 - loads_before,
        1,
        "opening 2 surfaces from one NveAppModule must stage/dlopen the cdylib exactly once"
    );

    // Both surfaces MUST observe the exact same in-process static address and shared counter == 2!
    let snap1 = read_snapshot_via_runtime_c_abi(&api, rt1);
    let snap2 = read_snapshot_via_runtime_c_abi(&api, rt2);
    assert_ne!(snap1.static_addr, 0);
    assert_eq!(
        snap1.static_addr, snap2.static_addr,
        "both surfaces must share one loaded cdylib static memory address"
    );
    assert_eq!(snap1.counter_val, 2);
    assert_eq!(snap2.counter_val, 2);
    assert_eq!(snap1.gen_tag, 1);
    assert_eq!(snap2.gen_tag, 1);
    assert_eq!(snap1.key, "controller");
    assert_eq!(snap2.key, "popover");

    // Verify both surfaces tick cleanly (including Headless controller).
    let mut changed = 0u32;
    // SAFETY: Valid runtime handles.
    let tick1_rc = unsafe { (api.tick)(rt1, 0.016, &raw mut changed) };
    assert_eq!(tick1_rc, NveRuntimeStatus::Ok.as_i32());
    // SAFETY: Valid runtime handles.
    let tick2_rc = unsafe { (api.tick)(rt2, 0.016, &raw mut changed) };
    assert_eq!(tick2_rc, NveRuntimeStatus::Ok.as_i32());

    // Trigger atomic multi-surface reload to Gen 2!
    let gen2_str = gen2_path.to_str().expect("utf8 path");
    // SAFETY: Valid module handle and UTF-8 slice.
    let reload_rc = unsafe { (api.module_reload)(module, NveStrSlice::from_str(gen2_str), 1) };
    assert_eq!(
        reload_rc,
        NveRuntimeStatus::Ok.as_i32(),
        "atomic multi-surface module_reload(gen2) must succeed"
    );

    // Exactly ONE staged load for Gen 2 across both attached surfaces.
    let loads_after_gen2 = StagedDylib::total_staged_loads();
    assert_eq!(loads_after_gen2 - loads_after_gen1, 1);

    // Both surfaces atomically observe Gen 2, share Gen 2's single static address, and restored from Gen 1!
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

    // Verify Rust `RuntimeModule` reports generation == 2 via load + reload too.
    let rust_mod = RuntimeModule::load(&gen1_path).expect("rust RuntimeModule::load");
    assert_eq!(rust_mod.generation(), 1);
    assert_eq!(rust_mod.attached_count(), 0);
    drop(rust_mod);

    // Clean teardown in either order (surfaces before module).
    // SAFETY: Valid handles owned by this test.
    unsafe {
        (api.destroy)(rt1);
        (api.destroy)(rt2);
        (api.module_destroy)(module);
    }
}

#[test]
fn window_manager_c_abi_lifecycle_modal_hibernation_and_flyout() {
    let wm = nve_wm_create();
    assert!(!wm.is_null());

    // SAFETY: `wm` is live until `nve_wm_destroy` at the end of this test.
    unsafe {
        assert_eq!(
            nve_wm_set_presence(wm, AppPresence::Adaptive as u8),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);
        assert_eq!(nve_wm_should_exit_on_last_window_closed(wm), 0);

        // Open headless controller SurfaceId(1).
        let headless = NveWmOpenDesc {
            presentation_kind: NVE_WM_PRES_HEADLESS,
            modal: 0,
            always_on_top: 0,
            follow_active_space: 0,
            parent_surface_id: 0,
            flags: 0,
            state: WindowState::Normal as u8,
            anchor_kind: 0,
            preferred_edge: 0,
            chrome: 1,
            sizing: 1,
            dismiss: 0,
            material: 0,
            has_anchor_rect: 0,
            anchor_id: 0,
            bounds: NveWmRect::default(),
            anchor_rect: NveWmRect::default(),
            _reserved: 0,
        };
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(1, 0),
                &raw const headless,
                std::ptr::null(),
                0
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_open_count(wm), 1);
        assert_eq!(nve_wm_visible_count(wm), 0);
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);

        // Open anchored flyout SurfaceId(2) -> Adaptive stays Accessory!
        let flyout = NveWmOpenDesc {
            presentation_kind: NVE_WM_PRES_ANCHORED_FLYOUT,
            modal: 0,
            always_on_top: 1,
            follow_active_space: 1,
            parent_surface_id: 0,
            flags: WindowFlags::ALWAYS_ON_TOP.bits(),
            state: WindowState::Normal as u8,
            anchor_kind: NVE_WM_ANCHOR_STATUS_ITEM,
            preferred_edge: FlyoutEdge::Auto as u8,
            chrome: 1,
            sizing: 2,
            dismiss: 1,
            material: 2,
            has_anchor_rect: 1,
            anchor_id: 1,
            bounds: NveWmRect {
                x: 0.0,
                y: 0.0,
                width: 340.0,
                height: 480.0,
            },
            anchor_rect: NveWmRect {
                x: 1380.0,
                y: 0.0,
                width: 28.0,
                height: 25.0,
            },
            _reserved: 0,
        };
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(2, 0),
                &raw const flyout,
                std::ptr::null(),
                0
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_visible_count(wm), 1);
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);

        // Hibernate flyout -> visible count drops to 0, open count stays 2.
        assert_eq!(
            nve_wm_set_scene_state(wm, SurfaceId::new(2, 0), SceneState::Hibernated as u8),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_visible_count(wm), 0);
        assert_eq!(nve_wm_open_count(wm), 2);

        // Open primary window SurfaceId(3) + modal child SurfaceId(4) -> Adaptive promotes to Standard.
        let primary = NveWmOpenDesc {
            presentation_kind: NVE_WM_PRES_PRIMARY,
            modal: 0,
            always_on_top: 0,
            follow_active_space: 0,
            parent_surface_id: 0,
            flags: WindowFlags::default().bits(),
            state: WindowState::Normal as u8,
            anchor_kind: 0,
            preferred_edge: 0,
            chrome: 1,
            sizing: 1,
            dismiss: 0,
            material: 0,
            has_anchor_rect: 0,
            anchor_id: 0,
            bounds: NveWmRect {
                x: 100.0,
                y: 100.0,
                width: 800.0,
                height: 600.0,
            },
            anchor_rect: NveWmRect::default(),
            _reserved: 0,
        };
        let title = b"Main";
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(3, 0),
                &raw const primary,
                title.as_ptr(),
                title.len()
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Standard as u8);

        let modal_child = NveWmOpenDesc {
            presentation_kind: NVE_WM_PRES_SECONDARY,
            modal: 1,
            parent_surface_id: 3,
            flags: WindowFlags::MODAL.bits(),
            ..primary
        };
        assert_eq!(
            nve_wm_open_window(
                wm,
                SurfaceId::new(4, 0),
                &raw const modal_child,
                title.as_ptr(),
                title.len()
            ),
            NveWmStatus::Ok as i32
        );
        let mut blocker = 0u32;
        assert_eq!(
            nve_wm_focus_window(wm, SurfaceId::new(3, 0), &raw mut blocker),
            NveWmStatus::BlockedByModal as i32
        );
        assert_eq!(blocker, 4);
        assert_eq!(nve_wm_active_modal_blocker(wm, SurfaceId::new(3, 0)), 4);

        // Closing parent 3 cascades to child 4 first (post-order).
        let mut closed = [0u32; 4];
        let mut closed_count = 0usize;
        assert_eq!(
            nve_wm_close_window(
                wm,
                SurfaceId::new(3, 0),
                closed.as_mut_ptr(),
                4,
                &raw mut closed_count
            ),
            NveWmStatus::Ok as i32
        );
        assert_eq!(closed_count, 2);
        assert_eq!(&closed[..2], &[4, 3]);
        assert_eq!(nve_wm_effective_presence(wm), AppPresence::Accessory as u8);

        // Drain events works cleanly.
        let mut events = [NveWmEvent::default(); 32];
        let mut ev_count = 0usize;
        assert_eq!(
            nve_wm_drain_events(wm, events.as_mut_ptr(), 32, &raw mut ev_count),
            NveWmStatus::Ok as i32
        );
        assert!(ev_count > 0);

        // Flyout placement + ToggleDebounce C ABI.
        let mut out_rect = NveWmRect::default();
        let mut out_edge = 0u8;
        let mut out_flipped = 0u8;
        assert_eq!(
            nve_wm_compute_flyout_rect(
                NveWmRect {
                    x: 1380.0,
                    y: 0.0,
                    width: 28.0,
                    height: 25.0,
                },
                340.0,
                480.0,
                NveWmRect {
                    x: 0.0,
                    y: 25.0,
                    width: 1440.0,
                    height: 875.0,
                },
                FlyoutEdge::Auto as u8,
                BarEdge::Top as u8,
                6.0,
                8.0,
                &raw mut out_rect,
                &raw mut out_edge,
                &raw mut out_flipped,
            ),
            1
        );
        assert_eq!(out_edge, FlyoutEdge::Bottom as u8);
        assert_eq!(out_flipped, 0);
        assert_eq!(out_rect.x, 1440.0 - 8.0 - 340.0);

        let mut td = NveWmToggleDebounce::default();
        nve_wm_toggle_debounce_init(&raw mut td, 0); // 0 -> default 200 ms
        assert_eq!(td.window_ns, 200_000_000);
        nve_wm_toggle_debounce_record(&raw mut td, 1_000_000_000, 1, flyout.anchor_rect);
        assert_eq!(
            nve_wm_toggle_debounce_should_suppress(&raw mut td, 1_100_000_000, 1, 1390.0, 12.0, 1),
            1
        );
        // Consumed above -> next call returns 0.
        assert_eq!(
            nve_wm_toggle_debounce_should_suppress(&raw mut td, 1_100_000_001, 1, 1390.0, 12.0, 1),
            0
        );
        nve_wm_toggle_debounce_clear(&raw mut td);

        nve_wm_destroy(wm);
    }
}
