//! App-supplied tick hooks (`NvApp::install_tick_hooks` / `NV_IFACE_TICK_HOOKS`): the runtime
//! installs them when it attaches an app (builder, `attach_app`, hot reload), drives them every
//! frame, hands them a slot waker that schedules a frame without any commit, and removes and
//! destroys them before the app that registered them is dropped — for a real `cdylib` before its
//! image is unloaded on a Gen1 -> Gen2 hot reload.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};
use nativeview_engine::{AppTickHook, NvApp, TickHookRegistrar, TickHookWaker, Viewport};
use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};
use nv_runtime::app::NvAppAdapter;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime, TickDemand, TickPriority};

type Log = Arc<Mutex<Vec<String>>>;

fn push(log: &Log, entry: String) {
    log.lock().unwrap_or_else(PoisonError::into_inner).push(entry);
}

fn entries(log: &Log) -> Vec<String> {
    log.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// What an app's hook shares with the test: its log, its demand, and the waker it received.
#[derive(Clone, Default)]
struct Probe {
    log: Log,
    demand: Arc<Mutex<Option<TickDemand>>>,
    waker: Arc<Mutex<Option<TickHookWaker>>>,
}

struct ProbeHook {
    tag: &'static str,
    probe: Probe,
}

impl Drop for ProbeHook {
    fn drop(&mut self) {
        push(&self.probe.log, format!("{}:hook-destroyed", self.tag));
    }
}

impl AppTickHook for ProbeHook {
    const PRIORITY: TickPriority = TickPriority::NORMAL;

    fn demand(&self) -> TickDemand {
        self.probe.demand.lock().unwrap_or_else(PoisonError::into_inner).unwrap_or(TickDemand::Idle)
    }

    fn tick(&mut self, _dt_s: f32, _now_ms: u64) -> TickDemand {
        push(&self.probe.log, format!("{}:tick", self.tag));
        self.demand()
    }

    fn bind_waker(&mut self, waker: TickHookWaker) {
        *self.probe.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }
}

/// An in-process app registering one [`ProbeHook`] tagged `tag`.
struct ProbeApp {
    tag: &'static str,
    probe: Probe,
    /// Panics right after registering its hook (a buggy app's `install_tick_hooks`).
    panic_after_install: bool,
}

impl Drop for ProbeApp {
    fn drop(&mut self) {
        push(&self.probe.log, format!("{}:app-dropped", self.tag));
    }
}

impl NvApp for ProbeApp {
    fn create(_surface_id: SurfaceId) -> Self {
        unreachable!("constructed with a probe")
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &[]
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        push(&self.probe.log, format!("{}:install", self.tag));
        hooks.add(Box::new(ProbeHook { tag: self.tag, probe: self.probe.clone() })).expect("add hook");
        assert!(!self.panic_after_install, "{}: install_tick_hooks panicked", self.tag);
    }
}

impl Probe {
    fn waker(&self) -> TickHookWaker {
        self.waker.lock().unwrap_or_else(PoisonError::into_inner).expect("the runtime bound a waker")
    }

    fn set_demand(&self, demand: TickDemand) {
        *self.demand.lock().unwrap_or_else(PoisonError::into_inner) = Some(demand);
    }
}

fn app(tag: &'static str, probe: &Probe) -> Box<NvAppAdapter<ProbeApp>> {
    Box::new(NvAppAdapter::new(ProbeApp { tag, probe: probe.clone(), panic_after_install: false }))
}

fn panicking_app(tag: &'static str, probe: &Probe) -> Box<NvAppAdapter<ProbeApp>> {
    Box::new(NvAppAdapter::new(ProbeApp { tag, probe: probe.clone(), panic_after_install: true }))
}

const VIEWPORT: Viewport = Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 };

fn runtime_with(app: Box<NvAppAdapter<ProbeApp>>) -> SurfaceRuntime {
    RuntimeBuilder::new().surface_id(SurfaceId::ROOT).viewport(VIEWPORT).app(app).build()
}

fn ticks(log: &Log, tag: &str) -> usize {
    let needle = format!("{tag}:tick");
    entries(log).iter().filter(|e| **e == needle).count()
}

fn position(log: &Log, entry: &str) -> usize {
    let all = entries(log);
    let at = all.iter().position(|e| e == entry);
    assert!(at.is_some(), "{entry} missing from {all:?}");
    at.unwrap_or_default()
}

#[test]
fn builder_installs_app_hooks_and_drives_them_only_on_demand() {
    let probe = Probe::default();
    let mut rt = runtime_with(app("a", &probe));
    assert_eq!(entries(&probe.log), ["a:install"], "installed once at build");
    let _ = rt.tick_ex(0.016, 16).expect("tick");
    assert_eq!(ticks(&probe.log, "a"), 0, "idle hook never ticks");
    probe.set_demand(TickDemand::NextFrame);
    // A demand change is seen once something schedules the hook's slot: its waker.
    probe.waker().wake();
    for f in 2..5u64 {
        let out = rt.tick_ex(0.016, f * 16).expect("tick");
        assert_eq!(out.demand, TickDemand::NextFrame);
    }
    assert_eq!(ticks(&probe.log, "a"), 3, "ticked every frame while it asks for one");
    drop(rt);
    assert!(position(&probe.log, "a:hook-destroyed") < position(&probe.log, "a:app-dropped"), "{:?}", entries(&probe.log));
}

#[test]
fn hook_waker_schedules_a_frame_from_another_thread_without_any_commit() {
    let probe = Probe::default();
    let mut rt = runtime_with(app("w", &probe));
    let wakes = Arc::new(AtomicU32::new(0));
    let w = Arc::clone(&wakes);
    rt.wake_bridge().set_sink(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    let out = rt.tick_ex(0.016, 16).expect("tick");
    assert_eq!(out.demand, TickDemand::Idle, "nothing pending");
    let waker = probe.waker();
    let before = wakes.load(Ordering::SeqCst);
    std::thread::spawn(move || waker.wake()).join().expect("waker thread");
    assert!(wakes.load(Ordering::SeqCst) > before, "the host's wake callback fired");
    let _ = rt.tick_ex(0.016, 32).expect("tick");
    assert_eq!(ticks(&probe.log, "w"), 1, "the woken hook ticked once with no commit");
    let _ = rt.tick_ex(0.016, 48).expect("tick");
    assert_eq!(ticks(&probe.log, "w"), 1, "and went idle again");
}

#[test]
fn attach_and_detach_remove_the_previous_apps_hooks_before_dropping_it() {
    let probe = Probe::default();
    let mut rt = runtime_with(app("gen1", &probe));
    rt.attach_app(app("gen2", &probe)).expect("attach gen2");
    let order = |a: &str, b: &str| assert!(position(&probe.log, a) < position(&probe.log, b), "{a} before {b}: {:?}", entries(&probe.log));
    order("gen1:hook-destroyed", "gen1:app-dropped");
    order("gen1:hook-destroyed", "gen2:install");
    probe.set_demand(TickDemand::NextFrame);
    probe.waker().wake();
    let _ = rt.tick_ex(0.016, 16).expect("tick");
    assert_eq!((ticks(&probe.log, "gen1"), ticks(&probe.log, "gen2")), (0, 1), "only gen2's hook runs");
    rt.detach_app().expect("detach");
    order("gen2:hook-destroyed", "gen2:app-dropped");
    let _ = rt.tick_ex(0.016, 32).expect("tick");
    assert_eq!(ticks(&probe.log, "gen2"), 1, "no hook left after detach");
    let installs = entries(&probe.log).iter().filter(|e| e.ends_with(":install")).count();
    let destroys = entries(&probe.log).iter().filter(|e| e.ends_with(":hook-destroyed")).count();
    assert_eq!((installs, destroys), (2, 2), "every installed hook destroyed exactly once");
}

fn assert_destroyed_once_before_app_drop(log: &Log, tag: &str) {
    let destroyed = format!("{tag}:hook-destroyed");
    let all = entries(log);
    assert_eq!(all.iter().filter(|e| **e == destroyed).count(), 1, "{all:?}");
    assert!(position(log, &destroyed) < position(log, &format!("{tag}:app-dropped")), "{all:?}");
}

#[test]
fn panicking_install_on_attach_destroys_its_hook_before_the_app_drops() {
    let probe = Probe::default();
    let mut rt = runtime_with(app("gen1", &probe));
    let attach = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = rt.attach_app(panicking_app("gen2", &probe));
    }));
    assert!(attach.is_err(), "the install panic propagates to the caller");
    // The outgoing generation was torn down in order while the panic unwound.
    assert_destroyed_once_before_app_drop(&probe.log, "gen1");
    let all = entries(&probe.log);
    assert!(!all.contains(&"gen2:hook-destroyed".to_owned()), "gen2's hook outlives the unwind with its app: {all:?}");
    assert!(!all.contains(&"gen2:app-dropped".to_owned()), "gen2 stays attached until teardown: {all:?}");
    assert!(rt.tick_ex(0.016, 16).is_err(), "the half-attached runtime is poisoned");
    drop(rt);
    assert_destroyed_once_before_app_drop(&probe.log, "gen2");
}

#[test]
fn panicking_install_at_build_destroys_its_hook_before_the_app_drops() {
    let probe = Probe::default();
    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime_with(panicking_app("b", &probe))));
    assert!(built.is_err(), "the install panic propagates out of build");
    assert_destroyed_once_before_app_drop(&probe.log, "b");
}

/// Event log of the `cdylib` generations (`gen << 8 | event`), written through [`record`].
static CDYLIB_EVENTS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

const EV_INSTALL: u32 = 1;
const EV_TICK: u32 = 2;
const EV_HOOK_DESTROY: u32 = 3;
const EV_APP_DESTROY: u32 = 4;
const EV_BIND_WAKER: u32 = 5;

extern "C" fn record(generation: u32, event: u32) {
    CDYLIB_EVENTS.lock().unwrap_or_else(PoisonError::into_inner).push(generation << 8 | event);
}

/// A `cdylib` app exporting `NV_IFACE_SURFACE` plus `NV_IFACE_TICK_HOOKS`, whose hook always asks
/// for the next frame. `RECORD` is this test binary's [`record`] (same process).
const CDYLIB_BODY: &str = r#"
const NV_IFACE_TICK_HOOKS: u32 = 10;
type Slot = Option<unsafe extern "C" fn()>;

#[repr(C)]
struct NvTickHookVtable {
    struct_size: u32,
    priority: i32,
    demand: Option<unsafe extern "C" fn(*mut c_void, *mut u32) -> u32>,
    on_commit: Slot,
    tick: Option<unsafe extern "C" fn(*mut c_void, f32, u64, *mut u32) -> u32>,
    set_reduced_motion: Slot,
    has_publish_overrides: Slot,
    take_publish_dirty: Slot,
    collect_publish_overrides: Slot,
    on_scene_reset: Slot,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    on_layout: Slot,
    on_scroll: Slot,
    bind_waker: Option<unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void), *mut c_void)>,
    set_compositor_anim_caps: Slot,
    collect_compositor_animations: Slot,
    on_clock: Slot,
}

#[repr(C)]
struct NvTickHookRegistrar {
    ctx: *mut c_void,
    add: unsafe extern "C" fn(*mut c_void, *const NvTickHookVtable, *mut c_void) -> i32,
}

#[repr(C)]
struct NvTickHooksApi {
    install: unsafe extern "C" fn(*mut c_void, *const NvTickHookRegistrar),
}

fn log(event: u32) {
    let f: extern "C" fn(u32, u32) = unsafe { std::mem::transmute::<usize, extern "C" fn(u32, u32)>(RECORD) };
    f(GEN, event);
}

struct Hook(Box<u64>);

unsafe extern "C" fn h_demand(_: *mut c_void, out: *mut u32) -> u32 { unsafe { *out = 0 }; 1 }
unsafe extern "C" fn h_tick(ctx: *mut c_void, _: f32, _: u64, out: *mut u32) -> u32 {
    let hook = unsafe { &mut *ctx.cast::<Hook>() };
    *hook.0 += 1;
    log(2);
    unsafe { *out = 0 };
    1
}
unsafe extern "C" fn h_destroy(ctx: *mut c_void) {
    drop(unsafe { Box::from_raw(ctx.cast::<Hook>()) });
    log(3);
}
unsafe extern "C" fn h_bind_waker(_: *mut c_void, _: unsafe extern "C" fn(*mut c_void), _: *mut c_void) { log(5); }

unsafe extern "C" fn install(_: *mut c_void, registrar: *const NvTickHookRegistrar) {
    let r = unsafe { &*registrar };
    let vtable = NvTickHookVtable {
        struct_size: std::mem::size_of::<NvTickHookVtable>() as u32,
        priority: 0,
        demand: Some(h_demand),
        on_commit: None,
        tick: Some(h_tick),
        set_reduced_motion: None,
        has_publish_overrides: None,
        take_publish_dirty: None,
        collect_publish_overrides: None,
        on_scene_reset: None,
        destroy: Some(h_destroy),
        on_layout: None,
        on_scroll: None,
        bind_waker: Some(h_bind_waker),
        set_compositor_anim_caps: None,
        collect_compositor_animations: None,
        on_clock: None,
    };
    let ctx = Box::into_raw(Box::new(Hook(Box::new(0)))).cast();
    log(1);
    if unsafe { (r.add)(r.ctx, &vtable, ctx) } != 0 {
        drop(unsafe { Box::from_raw(ctx.cast::<Hook>()) });
    }
}

struct App;
unsafe extern "C" fn create(_: u32) -> *mut c_void { Box::into_raw(Box::new(App)).cast() }
unsafe extern "C" fn destroy(h: *mut c_void) { drop(unsafe { Box::from_raw(h.cast::<App>()) }); log(4); }
unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice { NvBufferSlice { ptr: std::ptr::null(), len: 0 } }
unsafe extern "C" fn dispatch_events(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }

static SURFACE: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };
static TICK_HOOKS: NvTickHooksApi = NvTickHooksApi { install };

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
    match id {
        NV_IFACE_SURFACE => (&raw const SURFACE).cast(),
        NV_IFACE_TICK_HOOKS => (&raw const TICK_HOOKS).cast(),
        _ => std::ptr::null(),
    }
}
"#;

#[test]
fn cdylib_hot_reload_destroys_gen1_hooks_before_unloading_gen1_and_installs_gen2s() {
    let _serial = crate::common::serialize_staged_loads();
    let dir = TempDirGuard::new("nv_app_tick_hooks");
    let record_addr = record as extern "C" fn(u32, u32) as usize;
    let build = |name: &str, generation: u32| {
        let src = format!("{SHARED_ABI_DEFS}\nconst GEN: u32 = {generation};\nconst RECORD: usize = {record_addr};\n{CDYLIB_BODY}");
        compile_test_cdylib(dir.path(), name, &src)
    };
    let (gen1, gen2) = (build("tick_hooks_gen1", 1), build("tick_hooks_gen2", 2));
    let events = || CDYLIB_EVENTS.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let at = |generation: u32, event: u32| {
        let all = events();
        let at = all.iter().position(|e| *e == generation << 8 | event);
        assert!(at.is_some(), "gen{generation} event {event} missing: {all:?}");
        at.unwrap_or_default()
    };
    let count = |generation: u32, event: u32| events().iter().filter(|e| **e == generation << 8 | event).count();

    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::new(21, 1)).viewport(VIEWPORT).build();
    rt.load_app_module(&gen1, false).expect("load gen1");
    assert_eq!((count(1, EV_INSTALL), count(1, EV_BIND_WAKER)), (1, 1), "gen1 hook installed with a waker");
    for f in 1..=3u64 {
        let out = rt.tick_ex(0.016, f * 16).expect("tick");
        assert_eq!(out.demand, TickDemand::NextFrame, "the hook's demand reaches the host");
    }
    assert_eq!(count(1, EV_TICK), 3);

    // Gen1's hook runs its `destroy` (code in Gen1's image) before Gen1's app is destroyed and
    // its image unloaded; calling it after `dlclose` would crash this test.
    rt.load_app_module(&gen2, false).expect("reload gen2");
    assert!(at(1, EV_HOOK_DESTROY) < at(1, EV_APP_DESTROY), "{:?}", events());
    assert!(at(1, EV_HOOK_DESTROY) < at(2, EV_INSTALL), "{:?}", events());
    assert_eq!(count(1, EV_HOOK_DESTROY), 1);
    let _ = rt.tick_ex(0.016, 64).expect("tick");
    assert_eq!((count(1, EV_TICK), count(2, EV_TICK)), (3, 1), "only gen2's hook runs after the reload");

    drop(rt);
    assert_eq!(count(2, EV_HOOK_DESTROY), 1, "{:?}", events());
    assert!(at(2, EV_HOOK_DESTROY) < at(2, EV_APP_DESTROY), "{:?}", events());
}
