//! End-to-end integration tests for `NV_IFACE_DIRECT_HOST = 6` push events, async
//! completions, and `use_direct_event` hooks across `DioxusRuntimeApp` and `CAbiAppAdapter`.

#![cfg(not(target_arch = "wasm32"))]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use dioxus_core::Element;
use nativeview_abi::{
    FrameId, HostServiceId, NvModStatus, SurfaceId, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{DioxusAppSpec, DioxusRuntimeApp, DioxusSurface, DioxusSurfaceApp};
use nativeview_engine::Viewport;
use nv_runtime::{CAbiAppAdapter, DirectEventHub, RuntimeBuilder, SceneReadGuard};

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

fn new_runtime() -> nv_runtime::SurfaceRuntime {
    RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 2.0,
        })
        .build()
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
            nv_style: TypedStyle::col().width_px(320.0).height_px(120.0),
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
            nv_style: TypedStyle::col().width_px(320.0).height_px(120.0),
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
nativeview_engine::export_nv_app!(CabiDirectApp, symbol = nv_dioxus_test_direct_cabi_get_interface);

unsafe extern "C" {
    fn nv_dioxus_test_direct_cabi_get_interface(
        interface_id: nativeview_abi::InterfaceId,
    ) -> *const c_void;
    fn nv_dioxus_test_async_cabi_get_interface(
        interface_id: nativeview_abi::InterfaceId,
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
            NV_DIRECT_EVENT_FLAG_RETAINED,
            b"dark-hc",
        ),
        NvModStatus::Ok
    );
    assert_eq!(
        DirectEventHub::global().emit(
            token,
            SVC_LINKING_DIRECT,
            EVENT_URL_RECEIVED,
            0,
            b"myapp://pre-mount-dropped",
        ),
        NvModStatus::Ok
    );

    assert!(rt.tick(1.0 / 60.0).expect("tick 0 mount"));
    {
        let g = rt.acquire_scene().expect("acquire 0");
        let text = read_text_slab(&g);
        assert!(
            text.contains("theme=dark-hc"),
            "retained snapshot must hydrate tick 0: `{text}`"
        );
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
        NV_DIRECT_EVENT_FLAG_RETAINED,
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
    assert_eq!(
        *ids.url_log.lock().expect("url_log"),
        vec!["myapp://a", "myapp://b"]
    );
    assert_eq!(
        *ids.theme_log.lock().expect("theme_log"),
        vec!["dark-hc", "light"]
    );

    // 2) CAbiAppAdapter (`export_nv_app!` cdylib path)
    CABI_TEST_URLS.lock().expect("cabi urls").clear();
    CABI_TEST_THEMES.lock().expect("cabi themes").clear();
    let mut rt_cabi = new_runtime();
    // SAFETY: `nv_dioxus_test_direct_cabi_get_interface` is generated by `export_nv_app!`.
    let cabi_app = unsafe {
        CAbiAppAdapter::from_get_interface(
            nv_dioxus_test_direct_cabi_get_interface,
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
        NV_DIRECT_EVENT_FLAG_RETAINED,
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
        assert!(
            text.contains("cabi_theme=sepia"),
            "cabi tick 0 retained: `{text}`"
        );
        assert!(
            !text.contains("cabi-pre-mount"),
            "cabi non-retained must not replay: `{text}`"
        );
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
    async_done: Arc<Mutex<Option<nativeview_abi::NvAsyncBytesDone>>>,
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
            alloc_fn(
                env.env_ctx,
                env.surface,
                local_id,
                None,
                core::ptr::null_mut(),
            )
        };
        assert_ne!(slab_id, 0);
        host.local_async().bind_slab_id(local_id, slab_id);
        *ctx.slab_req_id.lock().expect("slab_req_id") = Some(slab_id);
        *ctx.async_done.lock().expect("async_done") = Some(done_fn);
    });

    let current = result_sig.read().clone();
    rsx! {
        view {
            nv_style: TypedStyle::col().width_px(320.0).height_px(80.0),
            text { "async={current}" }
        }
    }
}

static CABI_ASYNC_REQ: Mutex<Option<(u64, nativeview_abi::NvAsyncBytesDone)>> = Mutex::new(None);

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
            sig.set(format!(
                "cabi-ok({status}):{}",
                String::from_utf8_lossy(payload)
            ));
        }));
        // SAFETY: `env` is bound and live.
        let slab_id = unsafe {
            alloc_fn(
                env.env_ctx,
                env.surface,
                local_id,
                None,
                core::ptr::null_mut(),
            )
        };
        assert_ne!(slab_id, 0);
        *CABI_ASYNC_REQ.lock().expect("cabi async req") = Some((slab_id, done_fn));
    });
    let current = result_sig.read().clone();
    rsx! {
        view {
            nv_style: TypedStyle::col().width_px(320.0).height_px(80.0),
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
nativeview_engine::export_nv_app!(CabiAsyncApp, symbol = nv_dioxus_test_async_cabi_get_interface);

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
        // SAFETY: `done_fn` is `nv_runtime_direct_async_done`, safe to call from any thread.
        unsafe {
            done_fn(
                core::ptr::null_mut(),
                slab_id,
                0,
                payload.as_ptr(),
                payload.len(),
            )
        };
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

    // 2) CAbiAppAdapter (`export_nv_app!` cdylib path)
    *CABI_ASYNC_REQ.lock().expect("cabi async req") = None;
    let mut rt_cabi = new_runtime();
    // SAFETY: Exported by `export_nv_app!`.
    let cabi_app = unsafe {
        CAbiAppAdapter::from_get_interface(
            nv_dioxus_test_async_cabi_get_interface,
            SurfaceId::ROOT,
        )
    }
    .expect("cabi async adapter");
    rt_cabi
        .attach_app(Box::new(cabi_app))
        .expect("attach cabi async");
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
    let svc = if use_second_svc {
        SVC_HOOK_B
    } else {
        SVC_HOOK_A
    };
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
        NV_DIRECT_EVENT_FLAG_RETAINED,
        b"init-a",
    );
    let _ = surface.dispatch_direct_event(
        SVC_HOOK_B,
        1,
        NV_DIRECT_EVENT_FLAG_RETAINED,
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
