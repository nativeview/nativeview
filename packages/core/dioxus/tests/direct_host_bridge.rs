//! End-to-end integration, lifecycle, re-entrancy, `CAbiAppAdapter`, and pre-mount
//! `SignalRegistryHandle` tests for `NVE_IFACE_DIRECT_HOST = 6` on [`DioxusSurface`].

#![cfg(not(target_arch = "wasm32"))]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dioxus_core::Element;
use nve_abi::{
    FrameId, HostServiceId, NveDirectHostEnv, NveModStatus, SurfaceId, SurfaceToken,
    NVE_DIRECT_ABI_VERSION, NVE_DIRECT_EVENT_FLAG_RETAINED,
};
use nve_dioxus::prelude::*;
use nve_dioxus::{
    DioxusAppSpec, DioxusRuntimeApp, DioxusSurface, DioxusSurfaceApp, DirectEventBus,
    DirectEventSubscription,
};
use nve_engine::{RuntimeApp, Viewport};
use nve_runtime::{CAbiAppAdapter, DirectEventHub, RuntimeBuilder, SceneReadGuard};

/// Distinct service IDs isolated per test so process-global `DirectEventHub` retained snapshots
/// never cross-contaminate concurrent tests.
const SVC_LINKING_DIRECT: HostServiceId = HostServiceId(0x7100_0001);
const EVENT_URL_RECEIVED: u32 = 1;
const SVC_SYSENV_DIRECT: HostServiceId = HostServiceId(0x7100_0002);
const EVENT_THEME_SNAPSHOT: u32 = 1;
const SVC_CABI_LINKING: HostServiceId = HostServiceId(0x7100_0003);
const SVC_CABI_SYSENV: HostServiceId = HostServiceId(0x7100_0004);
const SVC_HOOK_A: HostServiceId = HostServiceId(0x7100_0005);
const SVC_HOOK_B: HostServiceId = HostServiceId(0x7100_0006);

fn read_text_slab(guard: &SceneReadGuard<'_>) -> String {
    let view = guard.view();
    assert!(!view.text_slab.is_null());
    // SAFETY: `guard` holds the scene reader lock for `text_slab_len` bytes.
    let bytes =
        unsafe { std::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    std::str::from_utf8(bytes).expect("UTF-8 text slab").to_owned()
}

fn new_runtime() -> nve_runtime::SurfaceRuntime {
    RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 2.0,
        })
        .build()
}

fn make_stub_env(reload_gen: u32, ctx_tag: usize) -> NveDirectHostEnv {
    NveDirectHostEnv {
        abi_version: NVE_DIRECT_ABI_VERSION,
        struct_size: core::mem::size_of::<NveDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, reload_gen),
        env_ctx: ctx_tag as *mut c_void,
        get_host_ops: None,
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    }
}

#[derive(Clone)]
struct PushTestIds {
    linking_svc: HostServiceId,
    sysenv_svc: HostServiceId,
    url_log: Arc<Mutex<Vec<String>>>,
    theme_log: Arc<Mutex<Vec<String>>>,
}

#[component]
fn DirectEventConsumerApp() -> Element {
    let ids = consume_context::<PushTestIds>();
    let mut urls = use_signal(Vec::<String>::new);
    let mut theme = use_signal(|| "unset".to_owned());

    let url_log = Arc::clone(&ids.url_log);
    use_direct_event(ids.linking_svc, EVENT_URL_RECEIVED, move |payload| {
        let s = String::from_utf8_lossy(payload).into_owned();
        url_log.lock().expect("url_log").push(s.clone());
        urls.write().push(s);
    });

    let theme_log = Arc::clone(&ids.theme_log);
    use_direct_event(ids.sysenv_svc, EVENT_THEME_SNAPSHOT, move |payload| {
        let s = String::from_utf8_lossy(payload).into_owned();
        theme_log.lock().expect("theme_log").push(s.clone());
        theme.set(s);
    });

    let joined = urls.read().join("|");
    let current_theme = theme.read().clone();
    rsx! {
        view {
            nve_style: TypedStyle::col().width_px(320.0).height_px(120.0),
            text { "theme={current_theme} urls={joined}" }
        }
    }
}

static CABI_TEST_URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CABI_TEST_THEMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn cabi_direct_root() -> Element {
    let mut urls = use_signal(Vec::<String>::new);
    let mut theme = use_signal(|| "unset".to_owned());

    use_direct_event(SVC_CABI_LINKING, EVENT_URL_RECEIVED, move |payload| {
        let s = String::from_utf8_lossy(payload).into_owned();
        CABI_TEST_URLS.lock().expect("cabi urls").push(s.clone());
        urls.write().push(s);
    });
    use_direct_event(SVC_CABI_SYSENV, EVENT_THEME_SNAPSHOT, move |payload| {
        let s = String::from_utf8_lossy(payload).into_owned();
        CABI_TEST_THEMES.lock().expect("cabi themes").push(s.clone());
        theme.set(s);
    });

    let joined = urls.read().join("|");
    let current_theme = theme.read().clone();
    rsx! {
        view {
            nve_style: TypedStyle::col().width_px(320.0).height_px(120.0),
            text { "cabi_theme={current_theme} cabi_urls={joined}" }
        }
    }
}

struct CabiDirectSpec;
impl DioxusAppSpec for CabiDirectSpec {
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface {
        DioxusSurface::new(surface_id, cabi_direct_root)
    }
}

type CabiDirectApp = DioxusSurfaceApp<CabiDirectSpec>;
nve_engine::export_nve_app!(CabiDirectApp, symbol = nve_dioxus_test_direct_cabi_get_interface);

unsafe extern "C" {
    fn nve_dioxus_test_direct_cabi_get_interface(
        interface_id: nve_abi::InterfaceId,
    ) -> *const c_void;
    fn nve_dioxus_test_async_cabi_get_interface(
        interface_id: nve_abi::InterfaceId,
    ) -> *const c_void;
    fn nve_dioxus_test_persisted_cabi_get_interface(
        interface_id: nve_abi::InterfaceId,
    ) -> *const c_void;
}

#[test]
fn direct_events_deliver_through_dioxus_runtime_app_and_cabi_adapter_with_retained_only_cache() {
    // 1) DioxusRuntimeApp path
    let ids = PushTestIds {
        linking_svc: SVC_LINKING_DIRECT,
        sysenv_svc: SVC_SYSENV_DIRECT,
        url_log: Arc::new(Mutex::new(Vec::new())),
        theme_log: Arc::new(Mutex::new(Vec::new())),
    };
    let mut rt = new_runtime();
    let surface =
        DioxusSurface::new_with_context(SurfaceId::ROOT, DirectEventConsumerApp, ids.clone());
    rt.attach_app(Box::new(DioxusRuntimeApp::new(surface)))
        .expect("attach DioxusRuntimeApp");
    let token = rt.direct_surface_token().expect("token");

    // Emit BOTH a retained snapshot AND a non-retained URL BEFORE tick-0 mount:
    // - Retained snapshot MUST be cached by DirectEventBus and delivered once on mount.
    // - Non-retained URL MUST NOT be buffered in a redundant pre-subscription ring.
    assert_eq!(
        DirectEventHub::global().emit(
            token,
            SVC_SYSENV_DIRECT,
            EVENT_THEME_SNAPSHOT,
            NVE_DIRECT_EVENT_FLAG_RETAINED,
            b"dark-hc",
        ),
        NveModStatus::Ok
    );
    assert_eq!(
        DirectEventHub::global().emit(
            token,
            SVC_LINKING_DIRECT,
            EVENT_URL_RECEIVED,
            0,
            b"myapp://pre-mount-dropped",
        ),
        NveModStatus::Ok
    );

    assert!(rt.tick(1.0 / 60.0).expect("tick 0 mount"));
    {
        let g = rt.acquire_scene().expect("acquire 0");
        let text = read_text_slab(&g);
        assert!(text.contains("theme=dark-hc"), "retained snapshot must hydrate tick 0: `{text}`");
        assert!(
            !text.contains("pre-mount-dropped"),
            "non-retained event before mount must NOT be buffered in DirectEventBus: `{text}`"
        );
    }
    assert_eq!(*ids.theme_log.lock().expect("theme_log"), vec!["dark-hc"]);
    assert!(ids.url_log.lock().expect("url_log").is_empty());

    // Emit two live non-retained deep links + one retained theme update after mount:
    // 0 drops, 0 duplicates.
    DirectEventHub::global().emit(token, SVC_LINKING_DIRECT, EVENT_URL_RECEIVED, 0, b"myapp://a");
    DirectEventHub::global().emit(token, SVC_LINKING_DIRECT, EVENT_URL_RECEIVED, 0, b"myapp://b");
    DirectEventHub::global().emit(
        token,
        SVC_SYSENV_DIRECT,
        EVENT_THEME_SNAPSHOT,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        b"light",
    );
    assert!(rt.tick(1.0 / 60.0).expect("tick 1 live"));
    {
        let g = rt.acquire_scene().expect("acquire 1");
        let text = read_text_slab(&g);
        assert!(
            text.contains("theme=light urls=myapp://a|myapp://b"),
            "live direct events must render cleanly: `{text}`"
        );
    }
    assert_eq!(*ids.url_log.lock().expect("url_log"), vec!["myapp://a", "myapp://b"]);
    assert_eq!(*ids.theme_log.lock().expect("theme_log"), vec!["dark-hc", "light"]);

    // 2) CAbiAppAdapter (`export_nve_app!` cdylib path)
    CABI_TEST_URLS.lock().expect("cabi urls").clear();
    CABI_TEST_THEMES.lock().expect("cabi themes").clear();
    let mut rt_cabi = new_runtime();
    // SAFETY: `nve_dioxus_test_direct_cabi_get_interface` is generated by `export_nve_app!`.
    let cabi_app = unsafe {
        CAbiAppAdapter::from_get_interface(
            nve_dioxus_test_direct_cabi_get_interface,
            SurfaceId::ROOT,
        )
    }
    .expect("CAbiAppAdapter");
    rt_cabi
        .attach_app(Box::new(cabi_app))
        .expect("attach CAbiAppAdapter");
    let cabi_token = rt_cabi.direct_surface_token().expect("cabi token");

    DirectEventHub::global().emit(
        cabi_token,
        SVC_CABI_SYSENV,
        EVENT_THEME_SNAPSHOT,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        b"sepia",
    );
    DirectEventHub::global().emit(
        cabi_token,
        SVC_CABI_LINKING,
        EVENT_URL_RECEIVED,
        0,
        b"myapp://cabi-pre-mount",
    );

    assert!(rt_cabi.tick(1.0 / 60.0).expect("cabi tick 0"));
    {
        let g = rt_cabi.acquire_scene().expect("cabi acquire 0");
        let text = read_text_slab(&g);
        assert!(text.contains("cabi_theme=sepia"), "cabi tick 0 retained: `{text}`");
        assert!(!text.contains("cabi-pre-mount"), "cabi non-retained must not replay: `{text}`");
    }

    DirectEventHub::global().emit(
        cabi_token,
        SVC_CABI_LINKING,
        EVENT_URL_RECEIVED,
        0,
        b"myapp://orders/42",
    );
    assert!(rt_cabi.tick(1.0 / 60.0).expect("cabi tick 1"));
    {
        let g = rt_cabi.acquire_scene().expect("cabi acquire 1");
        let text = read_text_slab(&g);
        assert!(
            text.contains("cabi_urls=myapp://orders/42"),
            "cabi live direct push must trigger re-render and deliver once: `{text}`"
        );
    }
    assert_eq!(
        *CABI_TEST_URLS.lock().expect("cabi urls"),
        vec!["myapp://orders/42"]
    );
    assert_eq!(*CABI_TEST_THEMES.lock().expect("cabi themes"), vec!["sepia"]);
}

/// Owner-thread wrapper for moving a `Copy` `Signal<T>` into a `LocalAsyncTable` continuation
/// (which is strictly invoked on the owner thread inside `ScopeId::ROOT`).
struct OwnerSignal<T: 'static>(Signal<T>);
impl<T: 'static> OwnerSignal<T> {
    #[inline]
    fn get(&self) -> Signal<T> {
        self.0
    }
}
// SAFETY: `LocalAsyncTable::complete` and `clear` are invoked exclusively on the owner thread
// inside `DioxusSurface`'s `vdom.in_scope(ScopeId::ROOT, ...)`.
unsafe impl<T: 'static> Send for OwnerSignal<T> {}

#[derive(Clone)]
struct AsyncTestCtx {
    slab_req_id: Arc<Mutex<Option<u64>>>,
    async_done: Arc<Mutex<Option<nve_abi::NveAsyncBytesDone>>>,
}

fn direct_async_runtime_app() -> Element {
    let ctx = consume_context::<AsyncTestCtx>();
    let host = use_direct_host();
    let result_sig = use_signal(|| "pending".to_owned());

    use_hook(move || {
        let Some(env) = host.peek_env() else {
            return;
        };
        let alloc_fn = env.alloc_async_slot.expect("alloc_async_slot");
        let done_fn = env.async_done.expect("async_done");
        let owner_sig = OwnerSignal(result_sig);
        let local_id = host.local_async().insert(Box::new(move |status, payload| {
            assert!(
                dioxus_core::Runtime::try_current().is_some(),
                "dispatch_direct_completion must run inside ScopeId::ROOT"
            );
            let mut sig = owner_sig.get();
            let text = format!("status={status}:{}", String::from_utf8_lossy(payload));
            sig.set(text);
        }));
        // SAFETY: `env` is bound and live; `alloc_async_slot` returns a generation-tagged slab id.
        let slab_id = unsafe {
            alloc_fn(env.env_ctx, env.surface, local_id, None, core::ptr::null_mut())
        };
        assert_ne!(slab_id, 0);
        host.local_async().bind_slab_id(local_id, slab_id);
        *ctx.slab_req_id.lock().expect("slab_req_id") = Some(slab_id);
        *ctx.async_done.lock().expect("async_done") = Some(done_fn);
    });

    let current = result_sig.read().clone();
    rsx! {
        view {
            nve_style: TypedStyle::col().width_px(320.0).height_px(80.0),
            text { "async={current}" }
        }
    }
}

static CABI_ASYNC_REQ: Mutex<Option<(u64, nve_abi::NveAsyncBytesDone)>> = Mutex::new(None);

fn cabi_async_root() -> Element {
    let host = use_direct_host();
    let result_sig = use_signal(|| "cabi-pending".to_owned());
    use_hook(move || {
        let Some(env) = host.peek_env() else {
            return;
        };
        let alloc_fn = env.alloc_async_slot.expect("alloc_async_slot");
        let done_fn = env.async_done.expect("async_done");
        let owner_sig = OwnerSignal(result_sig);
        let local_id = host.local_async().insert(Box::new(move |status, payload| {
            let mut sig = owner_sig.get();
            sig.set(format!("cabi-ok({status}):{}", String::from_utf8_lossy(payload)));
        }));
        // SAFETY: `env` is bound and live.
        let slab_id = unsafe {
            alloc_fn(env.env_ctx, env.surface, local_id, None, core::ptr::null_mut())
        };
        assert_ne!(slab_id, 0);
        *CABI_ASYNC_REQ.lock().expect("cabi async req") = Some((slab_id, done_fn));
    });
    let current = result_sig.read().clone();
    rsx! {
        view {
            nve_style: TypedStyle::col().width_px(320.0).height_px(80.0),
            text { "{current}" }
        }
    }
}

struct CabiAsyncSpec;
impl DioxusAppSpec for CabiAsyncSpec {
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface {
        DioxusSurface::new(surface_id, cabi_async_root)
    }
}

type CabiAsyncApp = DioxusSurfaceApp<CabiAsyncSpec>;
nve_engine::export_nve_app!(CabiAsyncApp, symbol = nve_dioxus_test_async_cabi_get_interface);

#[test]
fn direct_completion_mutates_dioxus_signals_inside_in_root_scope_without_panic() {
    // 1) DioxusRuntimeApp
    let ctx = AsyncTestCtx {
        slab_req_id: Arc::new(Mutex::new(None)),
        async_done: Arc::new(Mutex::new(None)),
    };
    let mut rt = new_runtime();
    let surface =
        DioxusSurface::new_with_context(SurfaceId::ROOT, direct_async_runtime_app, ctx.clone());
    rt.attach_app(Box::new(DioxusRuntimeApp::new(surface)))
        .expect("attach async app");

    assert!(rt.tick(1.0 / 60.0).expect("tick 0"));
    {
        let g = rt.acquire_scene().expect("acquire 0");
        assert!(read_text_slab(&g).contains("async=pending"));
    }

    let slab_id = ctx.slab_req_id.lock().expect("slab_req_id").expect("slab_id");
    let done_fn = ctx.async_done.lock().expect("async_done").expect("done_fn");
    // Complete from a background OS thread through the non-reloaded C trampoline.
    std::thread::spawn(move || {
        let payload = b"direct-reply-77";
        // SAFETY: `done_fn` is `nve_runtime_direct_async_done`, safe to call from any thread.
        unsafe { done_fn(core::ptr::null_mut(), slab_id, 0, payload.as_ptr(), payload.len()) };
    })
    .join()
    .expect("worker thread");

    assert!(rt.tick(1.0 / 60.0).expect("tick 1 completion"));
    {
        let g = rt.acquire_scene().expect("acquire 1");
        let text = read_text_slab(&g);
        assert!(
            text.contains("async=status=0:direct-reply-77"),
            "Signal mutation inside dispatch_direct_completion must render: `{text}`"
        );
    }

    // 2) CAbiAppAdapter (`export_nve_app!` cdylib path)
    *CABI_ASYNC_REQ.lock().expect("cabi async req") = None;
    let mut rt_cabi = new_runtime();
    // SAFETY: Exported by `export_nve_app!`.
    let cabi_app = unsafe {
        CAbiAppAdapter::from_get_interface(
            nve_dioxus_test_async_cabi_get_interface,
            SurfaceId::ROOT,
        )
    }
    .expect("cabi async adapter");
    rt_cabi.attach_app(Box::new(cabi_app)).expect("attach cabi async");
    assert!(rt_cabi.tick(1.0 / 60.0).expect("cabi async tick 0"));

    let (cabi_slab_id, cabi_done) = CABI_ASYNC_REQ
        .lock()
        .expect("cabi async req")
        .take()
        .expect("cabi slab id");
    std::thread::spawn(move || {
        let payload = b"cabi-done";
        // SAFETY: Non-reloaded C trampoline.
        unsafe {
            cabi_done(
                core::ptr::null_mut(),
                cabi_slab_id,
                0,
                payload.as_ptr(),
                payload.len(),
            );
        }
    })
    .join()
    .expect("cabi worker");

    assert!(rt_cabi.tick(1.0 / 60.0).expect("cabi async tick 1"));
    {
        let g = rt_cabi.acquire_scene().expect("cabi async acquire 1");
        let text = read_text_slab(&g);
        assert!(
            text.contains("cabi-ok(0):cabi-done"),
            "CAbiAppAdapter completion must mutate Signal and re-render: `{text}`"
        );
    }
}

#[test]
fn direct_event_bus_reentrant_subscribe_unsubscribe_and_nested_dispatch_never_panics() {
    let bus = DirectEventBus::new();
    let svc_a = HostServiceId(0x7200_0001);
    let svc_b = HostServiceId(0x7200_0002);

    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let sub_b_slot: Rc<RefCell<Option<DirectEventSubscription>>> = Rc::new(RefCell::new(None));
    let sub_c_slot: Rc<RefCell<Option<DirectEventSubscription>>> = Rc::new(RefCell::new(None));
    let sub_self_slot: Rc<RefCell<Option<DirectEventSubscription>>> = Rc::new(RefCell::new(None));

    // Subscriber on svc_b to observe nested re-entrant dispatch.
    let log_other = Rc::clone(&log);
    let _sub_other = bus.subscribe(svc_b, 9, move |bytes| {
        log_other
            .borrow_mut()
            .push(format!("other:{}", String::from_utf8_lossy(bytes)));
    });

    // Subscriber A mutates subscriptions AND dispatches re-entrantly (both svc_b and svc_a!).
    let bus_a = bus.clone();
    let log_a = Rc::clone(&log);
    let sub_b_killer = Rc::clone(&sub_b_slot);
    let sub_c_holder = Rc::clone(&sub_c_slot);
    let sub_self_killer = Rc::clone(&sub_self_slot);
    let sub_a = bus.subscribe(svc_a, 1, move |bytes| {
        let s = String::from_utf8_lossy(bytes).into_owned();
        log_a.borrow_mut().push(format!("A:{s}"));
        // 1. Unsubscribe B mid-dispatch: B must NOT run during this dispatch!
        let _ = sub_b_killer.borrow_mut().take();
        // 2. Subscribe C mid-dispatch: C must NOT run during this dispatch, only on next!
        let log_c = Rc::clone(&log_a);
        *sub_c_holder.borrow_mut() = Some(bus_a.subscribe(svc_a, 1, move |b| {
            log_c
                .borrow_mut()
                .push(format!("C:{}", String::from_utf8_lossy(b)));
        }));
        // 3. Re-entrantly dispatch svc_b (different event) AND svc_a (same event -> no self BorrowMutError!).
        assert!(bus_a.dispatch(svc_b, 9, 0, b"nested-b"));
        let _ = bus_a.dispatch(svc_a, 1, 0, b"nested-a");
        // 4. Unsubscribe self mid-dispatch cleanly.
        let _ = sub_self_killer.borrow_mut().take();
    });
    *sub_self_slot.borrow_mut() = Some(sub_a);

    // Subscriber B registered right after A; A unsubscribes B before B's turn!
    let log_b = Rc::clone(&log);
    *sub_b_slot.borrow_mut() = Some(bus.subscribe(svc_a, 1, move |bytes| {
        log_b
            .borrow_mut()
            .push(format!("B:{}", String::from_utf8_lossy(bytes)));
    }));

    assert!(bus.dispatch(svc_a, 1, 0, b"first"));
    // Notice: A ran, B was skipped (unsubscribed by A), nested-b ran, C received nested-a, A self-unsubscribed!
    assert_eq!(
        *log.borrow(),
        vec!["A:first", "other:nested-b", "C:nested-a"]
    );

    // Second dispatch hits only C (A and B are both unsubscribed).
    log.borrow_mut().clear();
    assert!(bus.dispatch(svc_a, 1, 0, b"second"));
    assert_eq!(*log.borrow(), vec!["C:second"]);

    // Verify a subscriber whose `Drop` touches the bus does NOT trigger BorrowMutError on unsubscribe.
    struct ReentrantDropGuard {
        bus: DirectEventBus,
        fired: Rc<Cell<bool>>,
    }
    impl Drop for ReentrantDropGuard {
        fn drop(&mut self) {
            self.fired.set(true);
            let _ = self.bus.subscriber_count();
            let _ = self.bus.dispatch(HostServiceId(0x7200_0099), 1, 0, b"drop");
        }
    }
    let drop_fired = Rc::new(Cell::new(false));
    let guard = ReentrantDropGuard {
        bus: bus.clone(),
        fired: Rc::clone(&drop_fired),
    };
    let sub_d = bus.subscribe(svc_a, 2, move |_| {
        let _ = &guard;
    });
    drop(sub_d);
    assert!(drop_fired.get());
}

#[derive(Clone)]
struct LifecycleProbe {
    observed_gens: Arc<Mutex<Vec<Option<u32>>>>,
    drop_hits: Arc<AtomicUsize>,
    drop_had_runtime: Arc<AtomicBool>,
    drop_saw_unbound: Arc<AtomicBool>,
    drop_sig_writes: Arc<AtomicUsize>,
}

fn lifecycle_app() -> Element {
    let probe = consume_context::<LifecycleProbe>();
    let host = use_direct_host();
    let drop_counter = use_signal(|| 0usize);

    // Reading `host.env()` subscribes this component reactively to bind/unbind/rebind transitions.
    let current_gen = host.env().map(|e| e.surface.reload_gen);
    probe
        .observed_gens
        .lock()
        .expect("observed_gens")
        .push(current_gen);

    // Expose `drop_counter` via a closure in `LocalAsyncTable` only when triggered by tests via
    // `surface.direct_host()` — keep the Signal alive in this root component.
    let _ = *drop_counter.read();
    rsx! {
        view {
            nve_style: TypedStyle::col().width_px(240.0).height_px(60.0),
            text { "gen={current_gen:?} drops={drop_counter}" }
        }
    }
}

#[test]
fn direct_host_bind_unbind_rebind_and_drop_lifecycle_never_freezes_env_or_leaks_continuations() {
    let probe = LifecycleProbe {
        observed_gens: Arc::new(Mutex::new(Vec::new())),
        drop_hits: Arc::new(AtomicUsize::new(0)),
        drop_had_runtime: Arc::new(AtomicBool::new(false)),
        drop_saw_unbound: Arc::new(AtomicBool::new(false)),
        drop_sig_writes: Arc::new(AtomicUsize::new(0)),
    };

    struct ContDropProbe {
        host_env_ptr: usize,
        has_runtime: Arc<AtomicBool>,
        saw_unbound: Arc<AtomicBool>,
        hits: Arc<AtomicUsize>,
        sig_writes: Arc<AtomicUsize>,
        sig: OwnerSignal<usize>,
    }
    impl Drop for ContDropProbe {
        fn drop(&mut self) {
            self.hits.fetch_add(1, Ordering::AcqRel);
            let has_rt = dioxus_core::Runtime::try_current().is_some();
            self.has_runtime.store(has_rt, Ordering::Release);
            if has_rt {
                // Verify reading live `DirectHostHandle` from root context inside Drop sees `None`!
                let env_is_none = dioxus_core::try_consume_context::<DirectHostHandle>()
                    .is_some_and(|h| h.peek_env().is_none());
                self.saw_unbound.store(env_is_none, Ordering::Release);
                // Mutating a live Signal inside continuation Drop must NOT panic!
                let mut sig = self.sig.0;
                sig += 1;
                self.sig_writes.fetch_add(1, Ordering::AcqRel);
            }
            let _ = self.host_env_ptr;
        }
    }

    let mut surface =
        DioxusSurface::new_with_context(SurfaceId::ROOT, lifecycle_app, probe.clone());
    let root_drop_sig =
        surface.in_root_scope(|| Signal::new_in_scope(0usize, dioxus_core::ScopeId::ROOT));

    // Initial render while unbound -> observes None.
    surface.reconcile(FrameId(1));
    assert_eq!(*probe.observed_gens.lock().expect("obs"), vec![None]);

    // 1. Bind env1 (gen=10) -> reactive component re-renders and sees Some(10) (never frozen!).
    let env1 = make_stub_env(10, 0x1001);
    surface.bind_direct_host(Some(env1));
    assert!(!surface.dispatch_direct_event(
        SVC_SYSENV_DIRECT,
        EVENT_THEME_SNAPSHOT,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        b"gen10-theme",
    ));
    assert_eq!(surface.direct_events().retained_count(), 1);
    surface.reconcile(FrameId(2));
    assert_eq!(*probe.observed_gens.lock().expect("obs"), vec![None, Some(10)]);

    // Insert pending continuation with Signal-touching Drop probe.
    let drop_probe1 = ContDropProbe {
        host_env_ptr: 0x1001,
        has_runtime: Arc::clone(&probe.drop_had_runtime),
        saw_unbound: Arc::clone(&probe.drop_saw_unbound),
        hits: Arc::clone(&probe.drop_hits),
        sig_writes: Arc::clone(&probe.drop_sig_writes),
        sig: OwnerSignal(root_drop_sig),
    };
    let _req1 = surface.direct_host().local_async().insert(Box::new(move |_, _| {
        let _ = &drop_probe1;
    }));
    assert_eq!(surface.direct_host().local_async().len(), 1);

    // 2. Unbind (`None`) -> clears `env` FIRST, drops pending continuation inside `in_root_scope`,
    //    clears stale retained snapshots, and notifies reactive readers.
    surface.bind_direct_host(None);
    assert!(surface.direct_host().local_async().is_empty());
    assert_eq!(surface.direct_events().retained_count(), 0);
    assert_eq!(probe.drop_hits.load(Ordering::Acquire), 1);
    assert!(probe.drop_had_runtime.load(Ordering::Acquire));
    assert!(probe.drop_saw_unbound.load(Ordering::Acquire));
    assert_eq!(probe.drop_sig_writes.load(Ordering::Acquire), 1);
    surface.reconcile(FrameId(3));
    assert_eq!(
        *probe.observed_gens.lock().expect("obs"),
        vec![None, Some(10), None]
    );

    // 3. Re-bind env2 (gen=20) -> component sees Some(20) (not stale env1!).
    let env2 = make_stub_env(20, 0x2002);
    surface.bind_direct_host(Some(env2));
    surface.reconcile(FrameId(4));
    assert_eq!(
        *probe.observed_gens.lock().expect("obs"),
        vec![None, Some(10), None, Some(20)]
    );

    // 4. Insert another pending continuation and DROP `surface` directly (without `bind(None)`):
    //    `impl Drop for DioxusSurface` MUST clear `local_async` inside `in_root_scope` before VDom drops!
    probe.drop_had_runtime.store(false, Ordering::Release);
    probe.drop_saw_unbound.store(false, Ordering::Release);
    let drop_probe2 = ContDropProbe {
        host_env_ptr: 0x2002,
        has_runtime: Arc::clone(&probe.drop_had_runtime),
        saw_unbound: Arc::clone(&probe.drop_saw_unbound),
        hits: Arc::clone(&probe.drop_hits),
        sig_writes: Arc::clone(&probe.drop_sig_writes),
        sig: OwnerSignal(root_drop_sig),
    };
    let local_async_ref = Arc::clone(surface.direct_host().local_async());
    let _req2 = local_async_ref.insert(Box::new(move |_, _| {
        let _ = &drop_probe2;
    }));
    assert_eq!(local_async_ref.len(), 1);
    drop(surface);

    assert!(local_async_ref.is_empty());
    assert_eq!(probe.drop_hits.load(Ordering::Acquire), 2);
    assert!(probe.drop_had_runtime.load(Ordering::Acquire));
    assert!(probe.drop_saw_unbound.load(Ordering::Acquire));
    assert_eq!(probe.drop_sig_writes.load(Ordering::Acquire), 2);
}

#[test]
fn inherit_host_state_from_preserves_insets_text_scale_direct_env_and_retained_events() {
    let mut prev = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    prev.traits()
        .set::<SafeAreaInsets>(SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0));
    prev.traits()
        .set::<KeyboardInsets>(KeyboardInsets::new(280.0, 250, KeyboardInsetFlags::VISIBLE));
    assert!(prev.set_text_scale(1.75));
    let env = make_stub_env(99, 0x9999);
    prev.bind_direct_host(Some(env));
    let _ = prev.dispatch_direct_event(
        SVC_SYSENV_DIRECT,
        EVENT_THEME_SNAPSHOT,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        b"retained-theme",
    );
    let _ = prev.dispatch_direct_event(SVC_LINKING_DIRECT, EVENT_URL_RECEIVED, 0, b"non-retained");
    let _ = prev.direct_host().local_async().insert(Box::new(|_, _| {}));

    let next = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    next.inherit_host_state_from(&prev);
    // Dropping `prev` must NOT clear `next`'s inherited env or retained snapshots!
    drop(prev);

    assert_eq!(
        next.traits().peek::<SafeAreaInsets>(),
        SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0)
    );
    assert_eq!(next.traits().peek::<KeyboardInsets>().height, 280.0);
    assert!((next.traits().peek::<TextScale>() - 1.75).abs() < 1e-4);
    assert_eq!(
        next.direct_host().peek_env().map(|e| e.surface.reload_gen),
        Some(99)
    );
    assert!(
        next.direct_host().local_async().is_empty(),
        "rebuilt surface must own a fresh isolated LocalAsyncTable"
    );
    assert_eq!(next.direct_events().retained_count(), 1);
    let retained = next
        .direct_events()
        .with_retained(SVC_SYSENV_DIRECT, EVENT_THEME_SNAPSHOT, |b| b.to_vec());
    assert_eq!(retained.as_deref(), Some(b"retained-theme".as_slice()));
}

#[derive(Clone)]
struct SignalHydrationCtrl {
    show_child: Signal<bool>,
    show_late: Signal<bool>,
}

#[component]
fn PersistedChild() -> Element {
    let route = use_signal(|| "/home".to_owned());
    let reg_slot = use_hook(move || {
        use_signal_registry().map(|reg| {
            let id = reg.register_signal("Router", "route", route);
            (reg, id)
        })
    });
    use_drop(move || {
        if let Some((reg, id)) = reg_slot {
            let _ = reg.unregister_id(id);
        }
    });
    let r = route.read().clone();
    rsx! { text { "route={r}" } }
}

#[component]
fn LateChild() -> Element {
    let stale_check = use_signal(|| "default-late".to_owned());
    let reg_slot = use_hook(move || {
        use_signal_registry().map(|reg| {
            let id = reg.register_signal("Legacy", "stale", stale_check);
            (reg, id)
        })
    });
    use_drop(move || {
        if let Some((reg, id)) = reg_slot {
            let _ = reg.unregister_id(id);
        }
    });
    let val = stale_check.read().clone();
    rsx! { text { "late={val}" } }
}

struct CabiPersistedSpec;
impl DioxusAppSpec for CabiPersistedSpec {
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface {
        DioxusSurface::new(surface_id, || {
            rsx! {
                view {
                    nve_style: TypedStyle::col().width_px(320.0).height_px(80.0),
                    PersistedChild {}
                }
            }
        })
    }
}

type CabiPersistedApp = DioxusSurfaceApp<CabiPersistedSpec>;
nve_engine::export_nve_app!(CabiPersistedApp, symbol = nve_dioxus_test_persisted_cabi_get_interface);

fn persisted_router_app() -> Element {
    let ctrl = consume_context::<SignalHydrationCtrl>();
    let show = *ctrl.show_child.read();
    let show_late = *ctrl.show_late.read();
    rsx! {
        view {
            nve_style: TypedStyle::col().width_px(320.0).height_px(100.0),
            if show {
                PersistedChild {}
            }
            if show_late {
                LateChild {}
            }
        }
    }
}

#[test]
fn root_signal_registry_hydrates_pre_mount_slots_clears_after_mount_and_unregisters_on_drop() {
    // Build a snapshot containing both `"Router"/"route"` AND an unmounted `"Legacy"/"stale"` slot.
    let mut snap_table = nve_dioxus::SignalTableSnapshot::new(1);
    snap_table.set_named(
        "Router",
        "route",
        nve_dioxus::SignalValue::Str("/orders/42".to_owned()),
    );
    snap_table.set_named(
        "Legacy",
        "stale",
        nve_dioxus::SignalValue::Str("should-not-hydrate-later".to_owned()),
    );
    let snap_bytes = snap_table.encode().expect("encode snapshot");

    let mut surface = DioxusSurface::new(SurfaceId::ROOT, persisted_router_app);
    let ctrl = surface.in_root_scope(|| {
        let c = SignalHydrationCtrl {
            show_child: Signal::new_in_scope(true, dioxus_core::ScopeId::ROOT),
            show_late: Signal::new_in_scope(false, dioxus_core::ScopeId::ROOT),
        };
        dioxus_core::provide_context(c.clone());
        c
    });

    // Hydrate BEFORE tick-0 mount (`restore_state` timing on native shells):
    let mut app = DioxusRuntimeApp::new(surface);
    app.restore_state(&snap_bytes).expect("pre-mount restore_state");
    assert!(
        app.surface().signal_registry().has_pending_hydration(),
        "unmounted slots must stay cached in pending_hydration until mount"
    );

    let mut rt = new_runtime();
    rt.attach_app(Box::new(app)).expect("attach persisted app");
    assert!(rt.tick(1.0 / 60.0).expect("tick 0 mount"));
    {
        let g = rt.acquire_scene().expect("acquire hydrated tick 0");
        let text = read_text_slab(&g);
        assert!(
            text.contains("route=/orders/42"),
            "component mounted on tick 0 must hydrate immediately from pre-mount snapshot: `{text}`"
        );
    }

    // Snapshot back via `snapshot_state` -> captures live hydrated slot!
    let roundtrip = rt.snapshot_state().expect("snapshot_state");
    let decoded = nve_dioxus::SignalTableSnapshot::decode(roundtrip).expect("decode roundtrip");
    assert_eq!(
        decoded.get_named("Router", "route"),
        Some(&nve_dioxus::SignalValue::Str("/orders/42".to_owned()))
    );

    // Mounting `LateChild` AFTER initial mount must NOT hydrate from stale cleared pending_hydration,
    // and unmounting `PersistedChild` must unregister cleanly so `snapshot_state` never touches a dead Signal.
    let mut surface2 = DioxusSurface::new(SurfaceId::ROOT, persisted_router_app);
    let mut ctrl2 = surface2.in_root_scope(|| {
        let c = SignalHydrationCtrl {
            show_child: Signal::new_in_scope(true, dioxus_core::ScopeId::ROOT),
            show_late: Signal::new_in_scope(false, dioxus_core::ScopeId::ROOT),
        };
        dioxus_core::provide_context(c.clone());
        c
    });
    surface2.hydrate_signals(&snap_bytes).expect("pre-mount hydrate");
    surface2.reconcile(FrameId(1));
    assert!(
        !surface2.signal_registry().has_pending_hydration(),
        "pending_hydration must clear after initial reconcile completes"
    );
    assert_eq!(surface2.signal_registry().len(), 1);

    // Mount LateChild + unmount PersistedChild:
    surface2.in_root_scope(|| {
        ctrl2.show_child.set(false);
        ctrl2.show_late.set(true);
    });
    surface2.reconcile(FrameId(2));
    assert_eq!(surface2.signal_registry().len(), 1);
    let snap2 = surface2.snapshot_signals().expect("snapshot after unmount/mount");
    let dec2 = nve_dioxus::SignalTableSnapshot::decode(&snap2).expect("decode snap2");
    assert!(
        dec2.get_named("Router", "route").is_none(),
        "unmounted PersistedChild must have unregistered on use_drop"
    );
    assert_eq!(
        dec2.get_named("Legacy", "stale"),
        Some(&nve_dioxus::SignalValue::Str("default-late".to_owned())),
        "LateChild mounted after tick 0 must keep its fresh default"
    );

    // Also verify `CAbiAppAdapter` (`DioxusSurfaceApp`) pre-mount `restore_state` + `snapshot_state`!
    let mut rt_cabi = new_runtime();
    // SAFETY: Exported by `export_nve_app!`.
    let cabi = unsafe {
        CAbiAppAdapter::from_get_interface(
            nve_dioxus_test_persisted_cabi_get_interface,
            SurfaceId::ROOT,
        )
    }
    .expect("cabi persisted adapter");
    rt_cabi.attach_app(Box::new(cabi)).expect("attach cabi persisted");
    rt_cabi
        .restore_state(&snap_bytes)
        .expect("cabi pre-mount restore_state");
    assert!(rt_cabi.tick(1.0 / 60.0).expect("cabi persisted tick 0"));
    {
        let g = rt_cabi.acquire_scene().expect("cabi persisted acquire");
        let text = read_text_slab(&g);
        assert!(
            text.contains("route=/orders/42"),
            "CAbiAppAdapter must hydrate pre-mount signal slot on tick 0: `{text}`"
        );
    }
    let cabi_snap = rt_cabi.snapshot_state().expect("cabi snapshot_state");
    let cabi_dec = nve_dioxus::SignalTableSnapshot::decode(cabi_snap).expect("decode cabi snap");
    assert_eq!(
        cabi_dec.get_named("Router", "route"),
        Some(&nve_dioxus::SignalValue::Str("/orders/42".to_owned()))
    );
    let _ = ctrl;
}

#[derive(Clone)]
struct HookSwitchCtrl {
    prefix: Signal<String>,
    use_second_svc: Signal<bool>,
    mounted: Signal<bool>,
    hits: Arc<Mutex<Vec<String>>>,
}

#[component]
fn HookChild(prefix: String, use_second_svc: bool) -> Element {
    let ctrl = consume_context::<HookSwitchCtrl>();
    let hits = Arc::clone(&ctrl.hits);
    let svc = if use_second_svc { SVC_HOOK_B } else { SVC_HOOK_A };
    let cb_prefix = prefix.clone();
    use_direct_event(svc, 1, move |payload| {
        let s = String::from_utf8_lossy(payload);
        hits.lock().expect("hits").push(format!("{cb_prefix}:{s}"));
    });
    rsx! { text { "hook:{prefix}" } }
}

fn hook_switch_app() -> Element {
    let ctrl = consume_context::<HookSwitchCtrl>();
    let prefix = ctrl.prefix.read().clone();
    let use_second = *ctrl.use_second_svc.read();
    let mounted = *ctrl.mounted.read();
    rsx! {
        view {
            if mounted {
                HookChild {
                    prefix,
                    use_second_svc: use_second,
                }
            }
        }
    }
}

#[test]
fn use_direct_event_refreshes_closure_without_refiring_retained_and_unsubscribes_on_unmount() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, hook_switch_app);
    let hits = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut ctrl = surface.in_root_scope(|| {
        let c = HookSwitchCtrl {
            prefix: Signal::new_in_scope("v1".to_owned(), dioxus_core::ScopeId::ROOT),
            use_second_svc: Signal::new_in_scope(false, dioxus_core::ScopeId::ROOT),
            mounted: Signal::new_in_scope(true, dioxus_core::ScopeId::ROOT),
            hits: Arc::clone(&hits),
        };
        dioxus_core::provide_context(c.clone());
        c
    });

    // Seed retained snapshots for both SVC_HOOK_A and SVC_HOOK_B before mount.
    let _ = surface.dispatch_direct_event(
        SVC_HOOK_A,
        1,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        b"init-a",
    );
    let _ = surface.dispatch_direct_event(
        SVC_HOOK_B,
        1,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        b"init-b",
    );

    // Mount delivers retained SVC_HOOK_A once.
    surface.reconcile(FrameId(1));
    assert_eq!(*hits.lock().expect("hits"), vec!["v1:init-a"]);
    assert_eq!(surface.direct_events().subscriber_count(), 1);

    // Re-render with updated `prefix = "v2"` (same service/event key):
    // MUST NOT re-fire retained snapshot, MUST use fresh `"v2"` on next live event!
    surface.in_root_scope(|| ctrl.prefix.set("v2".to_owned()));
    surface.reconcile(FrameId(2));
    assert_eq!(*hits.lock().expect("hits"), vec!["v1:init-a"]);
    assert!(surface.dispatch_direct_event(SVC_HOOK_A, 1, 0, b"live-a"));
    assert_eq!(*hits.lock().expect("hits"), vec!["v1:init-a", "v2:live-a"]);

    // Switch to SVC_HOOK_B -> unsubscribes A, subscribes B, delivers B's retained snapshot once!
    surface.in_root_scope(|| ctrl.use_second_svc.set(true));
    surface.reconcile(FrameId(3));
    assert_eq!(
        *hits.lock().expect("hits"),
        vec!["v1:init-a", "v2:live-a", "v2:init-b"]
    );
    assert!(!surface.dispatch_direct_event(SVC_HOOK_A, 1, 0, b"ignored-a"));
    assert!(surface.dispatch_direct_event(SVC_HOOK_B, 1, 0, b"live-b"));
    assert_eq!(
        *hits.lock().expect("hits"),
        vec!["v1:init-a", "v2:live-a", "v2:init-b", "v2:live-b"]
    );

    // Unmount HookChild -> subscription drops to 0.
    surface.in_root_scope(|| ctrl.mounted.set(false));
    surface.reconcile(FrameId(4));
    assert_eq!(surface.direct_events().subscriber_count(), 0);
    assert!(!surface.dispatch_direct_event(SVC_HOOK_B, 1, 0, b"after-unmount"));
}
