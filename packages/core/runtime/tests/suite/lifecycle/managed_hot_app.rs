//! Real-`cdylib` lifecycle tests for [`nv_runtime::ManagedHotApp`]:
//! - `load_with_props` & `from_module_with_props` mount-prop forwarding and preservation across reloads
//! - `bind_host_services` capability-scoped binding, wake callback wiring, rebind, and detach
//! - `reload_with_generation` floor, single `snapshot_state`, failed-reload recovery, and `reload_from_module`
//! - strict unbind-before-destroy ordering (`tick_hook_destroy`, `wake_clear`, `direct_unbind`,
//!   `host_unbind` all strictly before `destroy`) on reload and `Drop`.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_engine::{NvAppModule, SharedTickHooks};
use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};
use nv_runtime::{CoreHostServices, ManagedHotApp};

fn build_lifecycle_cdylib(dir: &Path, name: &str, log_path: &Path, tag: &str) -> std::path::PathBuf {
    let src = format!(
        r#"
{SHARED_ABI_DEFS}

use std::io::Write;

const LOG_PATH: &str = {log_path:?};
const TAG: &str = {tag:?};

fn log(line: &str) {{
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG_PATH) {{
        let _ = writeln!(f, "{{TAG}}:{{line}}");
    }}
}}

#[repr(C)]
pub struct NvSurfaceToken {{ pub surface_id: u32, pub reload_gen: u32 }}

#[repr(C)]
pub struct NvDirectHostEnv {{
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface: NvSurfaceToken,
    pub env_ctx: *mut c_void,
    pub get_host_ops: *const c_void,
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

struct State {{
    saved: Vec<u8>,
}}

unsafe extern "C" fn create(_sid: u32) -> *mut c_void {{
    log("create");
    Box::into_raw(Box::new(State {{ saved: b"snap-v1".to_vec() }})).cast()
}}

unsafe extern "C" fn destroy(h: *mut c_void) {{
    log("destroy");
    if !h.is_null() {{
        drop(unsafe {{ Box::from_raw(h.cast::<State>()) }});
    }}
}}

unsafe extern "C" fn render(_h: *mut c_void, _f: u64) -> NvBufferSlice {{
    NvBufferSlice {{ ptr: std::ptr::null(), len: 0 }}
}}

unsafe extern "C" fn dispatch_events(_h: *mut c_void, _b: NvEventBatch) -> u32 {{ 0 }}

unsafe extern "C" fn set_wake_callback(
    _h: *mut c_void,
    cb: Option<unsafe extern "C" fn(*mut c_void)>,
    ctx: *mut c_void,
) {{
    if let Some(f) = cb {{
        log("wake_set");
        unsafe {{ f(ctx) }};
    }} else {{
        log("wake_clear");
    }}
}}

unsafe extern "C" fn set_props(_h: *mut c_void, entries: *const NvMapEntry, count: u32) -> u32 {{
    let slice = if entries.is_null() {{ &[] }} else {{ unsafe {{ std::slice::from_raw_parts(entries, count as usize) }} }};
    let mut keys = Vec::new();
    for e in slice {{
        if !e.key.ptr.is_null() {{
            let bytes = unsafe {{ std::slice::from_raw_parts(e.key.ptr, e.key.len) }};
            keys.push(String::from_utf8_lossy(bytes).into_owned());
        }}
    }}
    log(&format!("set_props:{{}}", keys.join(",")));
    1
}}

unsafe extern "C" fn drain_emitted_events(_h: *mut c_void) -> NvEventBatch {{
    NvEventBatch {{ events: std::ptr::null(), bytes: std::ptr::null(), event_count: 0, bytes_len: 0 }}
}}

unsafe extern "C" fn apply_hot_patch(_h: *mut c_void, _p: NvBufferSlice) -> u32 {{ 0 }}

unsafe extern "C" fn snapshot_state(h: *mut c_void) -> NvBufferSlice {{
    log("snapshot_state");
    let st = unsafe {{ &*h.cast::<State>() }};
    NvBufferSlice {{ ptr: st.saved.as_ptr(), len: st.saved.len() }}
}}

unsafe extern "C" fn restore_state(_h: *mut c_void, b: NvBufferSlice) {{
    log(&format!("restore:{{}}", b.len));
}}

unsafe extern "C" fn bind_host(_h: *mut c_void, cb: *const NvHostCallbacks) {{
    log(if cb.is_null() {{ "host_unbind" }} else {{ "host_bind" }});
}}

unsafe extern "C" fn dispatch_host_events(_h: *mut c_void, _b: NvBufferSlice) -> u32 {{ 0 }}

unsafe extern "C" fn bind_direct_host(_h: *mut c_void, env: *const NvDirectHostEnv) {{
    log(if env.is_null() {{ "direct_unbind" }} else {{ "direct_bind" }});
}}

unsafe extern "C" fn dispatch_direct_completion(_h: *mut c_void, _r: u64, _s: i32, _p: *const u8, _l: usize) -> u32 {{ 0 }}
unsafe extern "C" fn dispatch_direct_event(_h: *mut c_void, _s: u32, _e: u32, _f: u32, _p: *const u8, _l: usize) -> u32 {{ 0 }}

unsafe extern "C" fn th_tick(_: *mut c_void, _: f32, _: u64, _: *mut u32) -> u32 {{ 0 }}
unsafe extern "C" fn th_destroy(ctx: *mut c_void) {{
    log("tick_hook_destroy");
    drop(unsafe {{ Box::from_raw(ctx.cast::<u8>()) }});
}}
unsafe extern "C" fn th_install(_: *mut c_void, reg: *const NvTickHookRegistrar) {{
    log("tick_hook_install");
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

static SURFACE: NvSurfaceApi = NvSurfaceApi {{
    create, destroy, render, dispatch_events,
    poll_work: None,
    set_wake_callback: Some(set_wake_callback),
}};
static COMPONENT: NvComponentApi = NvComponentApi {{ set_props, drain_emitted_events }};
static DEV: NvDevApi = NvDevApi {{ apply_hot_patch, snapshot_state, restore_state }};
static HOST: NvHostApi = NvHostApi {{ bind_host, dispatch_host_events }};
static DIRECT: NvDirectHostApi = NvDirectHostApi {{
    bind_direct_host, dispatch_direct_completion, dispatch_direct_event,
}};
static TICK_HOOKS: NvTickHooksApi = NvTickHooksApi {{ install: th_install }};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {{
    match id {{
        NV_IFACE_SURFACE => (&raw const SURFACE).cast(),
        NV_IFACE_COMPONENT => (&raw const COMPONENT).cast(),
        NV_IFACE_DEV => (&raw const DEV).cast(),
        NV_IFACE_HOST => (&raw const HOST).cast(),
        NV_IFACE_DIRECT_HOST => (&raw const DIRECT).cast(),
        10 => (&raw const TICK_HOOKS).cast(),
        _ => std::ptr::null(),
    }}
}}
"#
    );
    compile_test_cdylib(dir, name, &src)
}

#[test]
fn managed_hot_app_enforces_lifecycle_reload_and_unbind_order() {
    let dir = TempDirGuard::new("managed-hot-app");
    let log_path = dir.path().join("lifecycle.log");
    let dylib_v1 = build_lifecycle_cdylib(dir.path(), "managed_v1", &log_path, "v1");
    let dylib_v2 = build_lifecycle_cdylib(dir.path(), "managed_v2", &log_path, "v2");
    let dylib_v3 = build_lifecycle_cdylib(dir.path(), "managed_v3", &log_path, "v3");

    let svc = CoreHostServices::new();
    let hooks = SharedTickHooks::new();
    let props = vec![("demo".to_owned(), "gallery".to_owned())];

    let mut app = ManagedHotApp::load_with_props(&dylib_v1, SurfaceId::ROOT, None, &props)
        .expect("load v1");
    assert_eq!(app.generation(), 1);
    assert!(app.bind_host_services(Some(Arc::clone(&svc))));
    assert!(app.has_direct_binding());
    assert!(svc.take_pending_app_wake(), "wake callback must trigger request_frame_wake");
    assert!(app.bind_tick_hooks(Some(hooks.clone())));

    // Rebinding services clears the previous wake callback cleanly without tripping debug_assert.
    assert!(app.bind_host_services(Some(Arc::clone(&svc))));
    assert!(svc.take_pending_app_wake());

    // Failed reload leaves v1 untouched and preserves snapshot.
    assert!(app
        .reload_with_generation(&dir.path().join("missing.dylib"), SurfaceId::ROOT, 5)
        .is_err());
    assert_eq!(app.generation(), 1);

    // Successful reload honors min_generation floor (7) and restores snapshot + launch props.
    let gen2 = app
        .reload_with_generation(&dylib_v2, SurfaceId::ROOT, 7)
        .expect("reload v2");
    assert_eq!(gen2, 7);
    assert_eq!(app.generation(), 7);

    // Reload from shared NvAppModule preserves state, bindings, props, and tick hooks.
    let mod_v3 = NvAppModule::load_generation(&dylib_v3, "nv-managed-test", 8)
        .expect("load v3 module");
    let gen3 = app.reload_from_module(&mod_v3).expect("reload_from_module v3");
    assert_eq!(gen3, 8);
    assert_eq!(app.generation(), 8);

    // Drop cleanly unbinds v3 and releases all CoreHostServices references.
    drop(app);
    assert_eq!(Arc::strong_count(&svc), 1);

    let log = std::fs::read_to_string(&log_path).expect("read lifecycle log");
    let lines: Vec<&str> = log.lines().collect();
    assert!(lines.contains(&"v1:set_props:demo"), "v1 missing mount props:\n{log}");
    assert!(lines.contains(&"v2:set_props:demo"), "v2 missing mount props:\n{log}");
    assert!(lines.contains(&"v3:set_props:demo"), "v3 missing mount props:\n{log}");
    assert!(lines.contains(&"v2:restore:7"), "v2 missing restored state:\n{log}");
    assert!(lines.contains(&"v3:restore:7"), "v3 missing restored state:\n{log}");

    for tag in ["v1", "v2", "v3"] {
        let tick_destroy = lines
            .iter()
            .rposition(|&l| l == format!("{tag}:tick_hook_destroy"))
            .unwrap_or_else(|| panic!("missing {tag}:tick_hook_destroy:\n{log}"));
        let wake_clear = lines
            .iter()
            .rposition(|&l| l == format!("{tag}:wake_clear"))
            .unwrap_or_else(|| panic!("missing {tag}:wake_clear:\n{log}"));
        let direct_unbind = lines
            .iter()
            .rposition(|&l| l == format!("{tag}:direct_unbind"))
            .unwrap_or_else(|| panic!("missing {tag}:direct_unbind:\n{log}"));
        let host_unbind = lines
            .iter()
            .rposition(|&l| l == format!("{tag}:host_unbind"))
            .unwrap_or_else(|| panic!("missing {tag}:host_unbind:\n{log}"));
        let destroy = lines
            .iter()
            .position(|&l| l == format!("{tag}:destroy"))
            .unwrap_or_else(|| panic!("missing {tag}:destroy:\n{log}"));
        assert!(
            tick_destroy < destroy
                && wake_clear < destroy
                && direct_unbind < destroy
                && host_unbind < destroy,
            "{tag} must unbind tick hooks, wake, direct, and host before destroy:\n{log}"
        );
    }
}
