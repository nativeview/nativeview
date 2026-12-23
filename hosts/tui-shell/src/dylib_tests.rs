//! Real `cdylib` lifecycle, clean-frame, Direct-FFI, wake/poll/tick, and hot-reload tests for
//! [`AppHost::HotDylib`].

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use nativeview_abi::{ColorRgba, ColorScheme, EventBatchBuf, FrameId};
use nativeview_backend_tui::terminal::input::{ProbeReply, TerminalInput};
use nativeview_backend_tui::terminal::tty::TerminalSize;
use nativeview_clipboard::{Osc52Clipboard, Osc52Passthrough, Osc52Target, Osc52Transport};
use nativeview_engine::{HotPatchMsg, StoreBackend, TickDemand};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba};
use nativeview_tables::tables::{
    core_realization_order, Interaction, Layout, TextContent, Visual,
};
use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};
use nv_runtime::RetainedSession;

use crate::cli::LaunchTarget;
use crate::clipboard::Osc52TextExchange;
use crate::dispatch::handle_terminal_input;
use crate::host::{register_global_system_env, AppHost, TuiSystemEnv};
use crate::tests::GLOBAL_DIRECT_TEST_LOCK;

struct NullOsc52Transport;

impl Osc52Transport for NullOsc52Transport {
    fn write_sequence(&self, _seq: &[u8]) -> Result<(), nativeview_abi::NvModStatus> {
        Ok(())
    }

    fn query_sequence(
        &self,
        _query: &[u8],
        _timeout: Duration,
    ) -> Result<Option<String>, nativeview_abi::NvModStatus> {
        Ok(None)
    }
}

fn encode_test_scene_nv02(label: &str) -> Vec<u8> {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42))
            .border_width(1.0)
            .border_color(Rgba::rgb(100, 116, 139));
        let mut btn = tx.spawn();
        btn.edit::<Layout>()
            .width(Length::points(200.0))
            .height(Length::points(32.0));
        btn.edit::<Interaction>().focusable(true);
        btn.edit::<TextContent>().text(label);
        let btn_id = btn.id();
        tx.set_children(NodeId::ROOT, &[btn_id]);
        tx.commit_into(&mut changes);
    }
    let mut wire = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut wire);
    wire
}

fn build_probe_cdylib(
    dir: &Path,
    name: &str,
    frame1_path: &Path,
    log_path: &Path,
    gen_tag: &str,
) -> std::path::PathBuf {
    let (idle_code, _) = TickDemand::Idle.to_abi();
    let (next_code, _) = TickDemand::NextFrame.to_abi();
    let (after_code, _) = TickDemand::AfterMs(1).to_abi();
    let src = format!(
        r#"
{SHARED_ABI_DEFS}

use std::io::Write;

const FRAME1_PATH: &str = {frame1_path:?};
const LOG_PATH: &str = {log_path:?};
const GEN_TAG: &str = {gen_tag:?};
const TICK_IDLE: u32 = {idle_code};
const TICK_NEXT: u32 = {next_code};
const TICK_AFTER: u32 = {after_code};

#[repr(C)]
pub struct NvSurfaceToken {{ pub surface_id: u32, pub reload_gen: u32 }}

#[repr(C)]
pub struct NvDirectHostEnv {{
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface: NvSurfaceToken,
    pub env_ctx: *mut c_void,
    pub get_host_ops: Option<unsafe extern "C" fn(*mut c_void, u32, u64, usize) -> *const c_void>,
    pub alloc_async_slot: *const c_void,
    pub cancel_async_slot: *const c_void,
    pub async_done: *const c_void,
    pub wake: Option<unsafe extern "C" fn(*mut c_void)>,
}}

#[repr(C)]
pub struct NvDirectHostApi {{
    pub bind_direct_host: unsafe extern "C" fn(*mut c_void, *const NvDirectHostEnv),
    pub dispatch_direct_completion: unsafe extern "C" fn(*mut c_void, u64, i32, *const u8, usize) -> u32,
    pub dispatch_direct_event: unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const u8, usize) -> u32,
}}

fn append_log(line: &str) {{
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG_PATH) {{
        let _ = writeln!(f, "{{GEN_TAG}}:{{line}}");
    }}
}}

struct State {{
    frame1: Vec<u8>,
    corrupt: Vec<u8>,
    renders: u64,
    wake_cb: Option<unsafe extern "C" fn(*mut c_void)>,
    wake_ctx: *mut c_void,
    polled: bool,
    ticked: bool,
    saved: Vec<u8>,
}}

unsafe extern "C" fn create(_sid: u32) -> *mut c_void {{
    let frame1 = std::fs::read(FRAME1_PATH).unwrap_or_default();
    let corrupt = b"NV02BAD!".to_vec();
    append_log("create");
    Box::into_raw(Box::new(State {{
        frame1,
        corrupt,
        renders: 0,
        wake_cb: None,
        wake_ctx: std::ptr::null_mut(),
        polled: false,
        ticked: false,
        saved: b"state-v1".to_vec(),
    }})) as *mut c_void
}}

unsafe extern "C" fn destroy(h: *mut c_void) {{
    append_log("destroy");
    if !h.is_null() {{
        let _ = unsafe {{ Box::from_raw(h as *mut State) }};
    }}
}}

unsafe extern "C" fn render(h: *mut c_void, frame_id: u64) -> NvBufferSlice {{
    let st = unsafe {{ &mut *(h as *mut State) }};
    st.renders += 1;
    if frame_id == 999 {{
        return NvBufferSlice {{ ptr: st.corrupt.as_ptr(), len: st.corrupt.len() }};
    }}
    if st.renders == 1 {{
        NvBufferSlice {{ ptr: st.frame1.as_ptr(), len: st.frame1.len() }}
    }} else {{
        NvBufferSlice {{ ptr: std::ptr::null(), len: 0 }}
    }}
}}

unsafe extern "C" fn dispatch_events(_h: *mut c_void, _b: NvEventBatch) -> u32 {{
    0
}}

unsafe extern "C" fn poll_work(h: *mut c_void) -> u32 {{
    let st = unsafe {{ &mut *(h as *mut State) }};
    if !st.polled {{
        st.polled = true;
        append_log("poll_work");
        1
    }} else {{
        0
    }}
}}

unsafe extern "C" fn set_wake_callback(
    h: *mut c_void,
    cb: Option<unsafe extern "C" fn(*mut c_void)>,
    ctx: *mut c_void,
) {{
    let st = unsafe {{ &mut *(h as *mut State) }};
    st.wake_cb = cb;
    st.wake_ctx = ctx;
    if let Some(f) = cb {{
        append_log("wake_set");
        unsafe {{ f(ctx) }};
    }} else {{
        append_log("wake_clear");
    }}
}}

unsafe extern "C" fn bind_host(_h: *mut c_void, cb: *const NvHostCallbacks) {{
    append_log(if cb.is_null() {{ "host_unbind" }} else {{ "host_bind" }});
}}

unsafe extern "C" fn dispatch_host_events(_h: *mut c_void, _b: NvBufferSlice) -> u32 {{ 0 }}

unsafe extern "C" fn bind_direct_host(_h: *mut c_void, env: *const NvDirectHostEnv) {{
    if env.is_null() {{
        append_log("direct_unbind");
        return;
    }}
    let e = unsafe {{ &*env }};
    let has_sys_env = e.get_host_ops.is_some_and(|f| {{
        !unsafe {{ f(e.env_ctx, {sys_env_id}u32, {sys_env_schema}u64, {sys_env_ops_size}usize) }}.is_null()
    }});
    append_log(&format!("direct_bind:sys_env={{has_sys_env}}:gen={{}}", e.surface.reload_gen));
}}

unsafe extern "C" fn dispatch_direct_completion(
    _h: *mut c_void, _req: u64, _st: i32, _p: *const u8, _len: usize,
) -> u32 {{ 0 }}

unsafe extern "C" fn dispatch_direct_event(
    _h: *mut c_void, svc: u32, ev: u32, _flags: u32, _p: *const u8, len: usize,
) -> u32 {{
    append_log(&format!("direct_event:{{svc}}:{{ev}}:{{len}}"));
    1
}}

unsafe extern "C" fn tick(h: *mut c_void, now_ms: u64) -> u32 {{
    let st = unsafe {{ &mut *(h as *mut State) }};
    if !st.ticked && now_ms >= 50 {{
        st.ticked = true;
        append_log(&format!("tick:{{now_ms}}"));
        1
    }} else {{
        0
    }}
}}

unsafe extern "C" fn demand(h: *mut c_void, now_ms: u64, out_ms: *mut u32) -> u32 {{
    let st = unsafe {{ &*(h as *mut State) }};
    if st.ticked {{
        TICK_IDLE
    }} else if now_ms <= 50 {{
        if !out_ms.is_null() {{
            unsafe {{ out_ms.write((50 - now_ms) as u32) }};
        }}
        TICK_AFTER
    }} else {{
        TICK_NEXT
    }}
}}

unsafe extern "C" fn apply_hot_patch(_h: *mut c_void, _p: NvBufferSlice) -> u32 {{ 0 }}
unsafe extern "C" fn snapshot_state(h: *mut c_void) -> NvBufferSlice {{
    let st = unsafe {{ &*(h as *mut State) }};
    NvBufferSlice {{ ptr: st.saved.as_ptr(), len: st.saved.len() }}
}}
unsafe extern "C" fn restore_state(_h: *mut c_void, b: NvBufferSlice) {{
    append_log(&format!("restore:{{}}", b.len));
}}

#[repr(C)]
struct NvTickHookVtable {{
    struct_size: u32, priority: i32,
    demand: *const c_void, on_commit: *const c_void,
    tick: Option<unsafe extern "C" fn(*mut c_void, f32, u64, *mut u32) -> u32>,
    set_reduced_motion: *const c_void, has_publish_overrides: *const c_void,
    take_publish_dirty: *const c_void, collect_publish_overrides: *const c_void,
    on_scene_reset: *const c_void, destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    on_layout: *const c_void, on_scroll: *const c_void, bind_waker: *const c_void,
    set_compositor_anim_caps: *const c_void, collect_compositor_animations: *const c_void,
    on_clock: *const c_void,
}}
#[repr(C)]
struct NvTickHookRegistrar {{
    ctx: *mut c_void,
    add: unsafe extern "C" fn(*mut c_void, *const NvTickHookVtable, *mut c_void) -> i32,
}}
#[repr(C)]
struct NvTickHooksApi {{
    install: unsafe extern "C" fn(*mut c_void, *const NvTickHookRegistrar),
}}
unsafe impl Sync for NvTickHooksApi {{}}
unsafe extern "C" fn th_tick(_: *mut c_void, _: f32, _: u64, _: *mut u32) -> u32 {{ 0 }}
unsafe extern "C" fn th_destroy(ctx: *mut c_void) {{
    append_log("tick_hook_destroy");
    drop(unsafe {{ Box::from_raw(ctx.cast::<u8>()) }});
}}
unsafe extern "C" fn th_install(_: *mut c_void, reg: *const NvTickHookRegistrar) {{
    append_log("tick_hook_install");
    let vt = NvTickHookVtable {{
        struct_size: std::mem::size_of::<NvTickHookVtable>() as u32, priority: -90,
        demand: std::ptr::null(), on_commit: std::ptr::null(), tick: Some(th_tick),
        set_reduced_motion: std::ptr::null(), has_publish_overrides: std::ptr::null(),
        take_publish_dirty: std::ptr::null(), collect_publish_overrides: std::ptr::null(),
        on_scene_reset: std::ptr::null(), destroy: Some(th_destroy),
        on_layout: std::ptr::null(), on_scroll: std::ptr::null(), bind_waker: std::ptr::null(),
        set_compositor_anim_caps: std::ptr::null(), collect_compositor_animations: std::ptr::null(),
        on_clock: std::ptr::null(),
    }};
    let r = unsafe {{ &*reg }};
    let ctx = Box::into_raw(Box::new(1u8)).cast();
    assert_eq!(unsafe {{ (r.add)(r.ctx, &raw const vt, ctx) }}, 0);
}}

static SURFACE_API: NvSurfaceApi = NvSurfaceApi {{
    create, destroy, render, dispatch_events,
    poll_work: Some(poll_work),
    set_wake_callback: Some(set_wake_callback),
}};
static DEV_API: NvDevApi = NvDevApi {{ apply_hot_patch, snapshot_state, restore_state }};
static HOST_API: NvHostApi = NvHostApi {{ bind_host, dispatch_host_events }};
static DIRECT_API: NvDirectHostApi = NvDirectHostApi {{
    bind_direct_host, dispatch_direct_completion, dispatch_direct_event,
}};
static FRAME_API: NvFrameApi = NvFrameApi {{ tick, demand }};
static TICK_HOOKS_API: NvTickHooksApi = NvTickHooksApi {{ install: th_install }};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {{
    match id {{
        NV_IFACE_SURFACE => &SURFACE_API as *const NvSurfaceApi as *const c_void,
        NV_IFACE_DEV => &DEV_API as *const NvDevApi as *const c_void,
        NV_IFACE_HOST => &HOST_API as *const NvHostApi as *const c_void,
        NV_IFACE_DIRECT_HOST => &DIRECT_API as *const NvDirectHostApi as *const c_void,
        NV_IFACE_FRAME => &FRAME_API as *const NvFrameApi as *const c_void,
        10 => &TICK_HOOKS_API as *const NvTickHooksApi as *const c_void,
        _ => std::ptr::null(),
    }}
}}
"#,
        sys_env_id = nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID.raw(),
        sys_env_schema = nativeview_system_env::NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
        sys_env_ops_size = std::mem::size_of::<nativeview_system_env::NvModSystemEnvHostOps>(),
    );
    compile_test_cdylib(dir, name, &src)
}

#[test]
fn hot_dylib_clean_frames_direct_ffi_wake_tick_and_reload_lifecycle() {
    let _global_lock = GLOBAL_DIRECT_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = TempDirGuard::new("tui-hot-dylib");
    let frame1_v1 = dir.path().join("frame1_v1.nv02");
    let frame1_v2 = dir.path().join("frame1_v2.nv02");
    let log_path = dir.path().join("lifecycle.log");
    std::fs::write(&frame1_v1, encode_test_scene_nv02("Hot Dylib V1")).expect("write v1 nv02");
    std::fs::write(&frame1_v2, encode_test_scene_nv02("Hot Dylib V2")).expect("write v2 nv02");

    let dylib_v1 = build_probe_cdylib(dir.path(), "tui_probe_v1", &frame1_v1, &log_path, "v1");
    let dylib_v2 = build_probe_cdylib(dir.path(), "tui_probe_v2", &frame1_v2, &log_path, "v2");

    let sys_env = Arc::new(TuiSystemEnv::new(ColorScheme::Dark));
    let _sys_env_guard = register_global_system_env(&sys_env);
    let session = RetainedSession::new(30_000);

    let mut host = AppHost::open(
        &LaunchTarget::Dylib(dylib_v1),
        80,
        24,
        ColorScheme::Dark,
        Some(session.services()),
        &[],
    )
    .expect("open HotDylib v1");

    // 1. Wake callback installed during open fired `request_frame_wake()`, and retained theme
    //    event drains via DirectSurfaceBinding (without manual duplication).
    assert!(
        session.services().take_pending_app_wake(),
        "set_wake_callback must wire CoreHostServices::request_frame_wake"
    );
    assert!(
        host.drain_direct_host_events(),
        "seeded retained EVENT_THEME_CHANGED must drain through DirectSurfaceBinding"
    );

    // 2. Frame 1 applies NV02 keyframe and populates replica store with core_realization_order().
    host.commit_frame(FrameId(1)).expect("frame 1 keyframe");
    host.ensure_painted();
    assert!(
        host.backend().snapshot_text().contains("Hot Dylib V1"),
        "expected V1 label in TUI grid:\n{}",
        host.backend().snapshot_text()
    );
    {
        let (store, _) = host.store_and_backend();
        let text_node = store
            .live_nodes()
            .find(|&id| store.has::<TextContent>(id))
            .expect("replica must contain TextContent node");
        assert_eq!(
            store.primary_slot(text_node),
            TextContent::slot(),
            "HotDylib replica must use core_realization_order() so TextContent nodes realize"
        );
    }

    // 3. Clean Frame 2 (`&[]`) must succeed instead of failing with `Wire(Truncated)`.
    host.commit_frame(FrameId(2))
        .expect("clean empty frame must succeed");

    // 4. Backend-only interactive updates followed by clean `&[]` frames (Tab, CSI 16t, OSC 11,
    //    resize, Mode 2031 theme change) all succeed and commit backend-side viewport/media changes.
    let osc52 = Arc::new(Osc52Clipboard::with_config(
        NullOsc52Transport,
        Osc52Target::Clipboard,
        Osc52Passthrough::None,
        1024,
        Duration::from_millis(10),
    ));
    let mut clipboard = Osc52TextExchange::new(osc52);
    let mut batch = EventBatchBuf::new();
    let mut close_buf = EventBatchBuf::new();
    let mut raw_batch = EventBatchBuf::new();
    let mut saved_focus = None;
    let mut mode_2031 = false;

    let root_before_csi16 = host
        .backend()
        .layout_of(NodeId::ROOT)
        .expect("root layout before CSI 16t");
    let out_csi16 = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::CellPixels {
            height: 20,
            width: 14,
        }),
        100,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031,
        &mut saved_focus,
    );
    assert!(out_csi16.dirty);
    host.commit_frame(FrameId(3))
        .expect("clean frame after CSI 16t cell pixel update must succeed");
    assert_eq!(host.backend().presenter().cell_pixels(), (14, 20));
    let root_after_csi16 = host
        .backend()
        .layout_of(NodeId::ROOT)
        .expect("root layout after CSI 16t");
    assert!(
        (root_after_csi16.height - root_before_csi16.height).abs() > 1.0,
        "clean-frame commit_changes must re-run layout for CSI 16t viewport change (before={root_before_csi16:?}, after={root_after_csi16:?})"
    );

    let out_osc11 = handle_terminal_input(
        &mut host,
        TerminalInput::Probe(ProbeReply::OscColor {
            index: 11,
            r: 0x11,
            g: 0x22,
            b: 0x33,
        }),
        200,
        &mut batch,
        &mut close_buf,
        &mut raw_batch,
        &mut clipboard,
        &sys_env,
        None,
        &mut mode_2031,
        &mut saved_focus,
    );
    assert!(out_osc11.dirty);
    assert_eq!(host.backend().grid().default_bg(), ColorRgba::rgb(0x11, 0x22, 0x33));
    host.commit_frame(FrameId(4))
        .expect("clean frame after OSC 11 must succeed");

    host.resize_and_recommit(TerminalSize {
        cols: 96,
        rows: 28,
        pixel_width: 0,
        pixel_height: 0,
    })
    .expect("resize_and_recommit");
    host.commit_frame(FrameId(5))
        .expect("clean frame after resize must succeed");

    assert!(host.apply_color_scheme(ColorScheme::Light, &sys_env));
    host.commit_frame(FrameId(6))
        .expect("clean frame after theme transition must succeed");

    // 5. Async poll vs paced frame-clock tick separation + AfterMs(0) normalization.
    assert_eq!(host.tick_demand(10), TickDemand::AfterMs(40));
    assert!(host.drain_async_and_direct(), "first poll_work returns dirty");
    assert!(!host.drain_async_and_direct(), "second poll_work is idle");
    assert!(!host.run_due_tick(20), "tick must not run before deadline");
    // At now_ms == 50, probe returns `AfterMs(0)`; tick_demand must normalize it to `NextFrame`
    // and `drain_async_and_direct` must NOT invoke `tick` prematurely.
    assert_eq!(host.tick_demand(50), TickDemand::NextFrame);
    assert!(!host.drain_async_and_direct(), "drain_async_and_direct must not tick frame clock");
    assert!(host.run_due_tick(50), "due tick must run once at normalized AfterMs(0) deadline");
    assert!(!host.run_due_tick(50), "second run_due_tick in same frame must be idle");
    assert_eq!(host.tick_demand(70), TickDemand::Idle);

    // 6. Malformed non-empty wire payload MUST still fail loudly (never silently ignored).
    let err = host
        .commit_frame(FrameId(999))
        .expect_err("corrupt non-empty NV02 frame must still fail");
    assert!(
        err.contains("wire frame submit failed"),
        "expected wire frame submit error, got: {err}"
    );

    // 6b. Failing DylibReload must leave v1 live, replica intact, and clean frames working.
    let bad_reload = host.apply_hot_patch(
        &HotPatchMsg::DylibReload {
            generation: 2,
            dylib_path: dir.path().join("nonexistent.dylib").to_string_lossy().into_owned(),
            build_ms: 0,
        },
        &sys_env,
    );
    assert!(bad_reload.is_err(), "missing dylib reload must return Err");
    host.commit_frame(FrameId(9))
        .expect("v1 clean frame must still succeed after failed reload");
    host.ensure_painted();
    assert!(
        host.backend().snapshot_text().contains("Hot Dylib V1"),
        "failed reload must leave v1 scene intact"
    );

    // 7. Hot-swap to v2: unbinds v1 cleanly before destroy, binds fresh direct/host/wake on v2,
    //    restores state snapshot, resets replica, and renders v2 + clean frame.
    let reloaded = host
        .apply_hot_patch(
            &HotPatchMsg::DylibReload {
                generation: 2,
                dylib_path: dylib_v2.to_string_lossy().into_owned(),
                build_ms: 0,
            },
            &sys_env,
        )
        .expect("DylibReload v2");
    assert!(reloaded);
    host.commit_frame(FrameId(10)).expect("v2 frame 1");
    host.ensure_painted();
    assert!(
        host.backend().snapshot_text().contains("Hot Dylib V2"),
        "expected V2 label after hot reload:\n{}",
        host.backend().snapshot_text()
    );
    host.commit_frame(FrameId(11))
        .expect("v2 clean frame must succeed");

    drop(host);

    let log = std::fs::read_to_string(&log_path).expect("read lifecycle log");
    let lines: Vec<&str> = log.lines().collect();
    assert!(
        lines.iter().any(|l| l.starts_with("v1:direct_bind:sys_env=true:")),
        "v1 must bind DirectHostEnv with registered SystemEnv ops:\n{log}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("v2:direct_bind:sys_env=true:")),
        "v2 must bind DirectHostEnv after reload:\n{log}"
    );
    assert!(
        lines.contains(&"v2:restore:8"),
        "v2 must receive preserved state snapshot across reload:\n{log}"
    );
    assert!(
        lines.contains(&"v1:poll_work") && lines.contains(&"v1:tick:50"),
        "expected poll_work and single tick:50 execution:\n{log}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("v1:tick:")).count(),
        1,
        "tick must execute at most once:\n{log}"
    );
    let sys_env_id = nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID.raw();
    let v1_theme_events = lines
        .iter()
        .filter(|l| l.starts_with(&format!("v1:direct_event:{sys_env_id}:1:")))
        .count();
    assert_eq!(
        v1_theme_events, 2,
        "v1 must receive exactly 2 theme events (initial retained Dark + live Light):\n{log}"
    );
    let v2_theme_events = lines
        .iter()
        .filter(|l| l.starts_with(&format!("v2:direct_event:{sys_env_id}:1:")))
        .count();
    assert_eq!(
        v2_theme_events, 1,
        "v2 must receive retained theme replay once after reload:\n{log}"
    );

    // Verify strict unbind-before-destroy ordering for both v1 (on reload) and v2 (on Drop).
    for tag in ["v1", "v2"] {
        let wake_clear = lines
            .iter()
            .position(|&l| l == format!("{tag}:wake_clear"))
            .unwrap_or_else(|| panic!("missing {tag}:wake_clear in:\n{log}"));
        let direct_unbind = lines
            .iter()
            .position(|&l| l == format!("{tag}:direct_unbind"))
            .unwrap_or_else(|| panic!("missing {tag}:direct_unbind in:\n{log}"));
        let host_unbind = lines
            .iter()
            .position(|&l| l == format!("{tag}:host_unbind"))
            .unwrap_or_else(|| panic!("missing {tag}:host_unbind in:\n{log}"));
        let tick_hook_destroy = lines
            .iter()
            .position(|&l| l == format!("{tag}:tick_hook_destroy"))
            .unwrap_or_else(|| panic!("missing {tag}:tick_hook_destroy in:\n{log}"));
        let destroy = lines
            .iter()
            .position(|&l| l == format!("{tag}:destroy"))
            .unwrap_or_else(|| panic!("missing {tag}:destroy in:\n{log}"));
        assert!(
            tick_hook_destroy < destroy
                && wake_clear < destroy
                && direct_unbind < destroy
                && host_unbind < destroy,
            "{tag} must destroy tick hooks and clear wake, direct host, and host callbacks before destroy:\n{log}"
        );
    }
}
