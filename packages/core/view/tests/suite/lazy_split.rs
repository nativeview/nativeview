use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_store::NodeId;
use nativeview_test_support::text::{subtree_texts, TextScope};
use nativeview_view::prelude::*;
use nativeview_view::{
    clear_split_chunk_prefetcher, clear_wasm_chunk_loader, is_valid_chunk_id,
    is_wasm_chunk_loaded, load_wasm_chunk, mark_split_chunk_loaded, prefetch_split_chunk,
    reset_wasm_chunk_cache, set_split_chunk_prefetcher, set_wasm_chunk_loader,
    split_export_symbol, validate_chunk_id, SplitChunkError, MAX_CHUNK_ID_LEN,
    SPLIT_CHUNK_FILE_PREFIX, SPLIT_HOST_FN, SPLIT_HOST_OBJECT, SPLIT_HOST_PREFETCH_FN,
    SPLIT_SYMBOL_PREFIX,
};

fn noop_waker() -> Waker {
    Waker::noop().clone()
}

/// Manually-resolvable `!Send` oneshot future for deterministic async UI tests.
struct ManualFuture<T> {
    state: Rc<RefCell<ManualState<T>>>,
}

struct ManualState<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

struct ManualResolver<T> {
    state: Rc<RefCell<ManualState<T>>>,
}

impl<T> ManualResolver<T> {
    fn resolve(self, val: T) {
        let waker = {
            let mut st = self.state.borrow_mut();
            st.value = Some(val);
            st.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

fn manual_future<T>() -> (ManualFuture<T>, ManualResolver<T>) {
    let state = Rc::new(RefCell::new(ManualState {
        value: None,
        waker: None,
    }));
    (
        ManualFuture {
            state: Rc::clone(&state),
        },
        ManualResolver { state },
    )
}

impl<T> Future for ManualFuture<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut st = self.state.borrow_mut();
        if let Some(val) = st.value.take() {
            return Poll::Ready(val);
        }
        st.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

#[test]
fn lazy_view_fallback_to_loaded_transition() {
    let (fut, resolver) = manual_future::<String>();
    let calls = Rc::new(Cell::new(0u32));
    let calls_loader = Rc::clone(&calls);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new().child(LazyView::with_fallback(
            move || {
                calls_loader.set(calls_loader.get() + 1);
                async move {
                    let msg = fut.await;
                    Text(msg)
                }
            },
            || Text("loading..."),
        ))
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(subtree_texts(surface.store(), container, TextScope::All), vec!["loading..."]);
    assert_eq!(calls.get(), 1);

    // Poll while pending: still shows fallback.
    let waker = noop_waker();
    surface.poll_work(&waker);
    surface.reconcile(FrameId(2));
    assert_eq!(subtree_texts(surface.store(), container, TextScope::All), vec!["loading..."]);

    // Resolve the future: transitions cleanly to loaded view.
    resolver.resolve("loaded-panel".to_string());
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(3));
    assert_eq!(subtree_texts(surface.store(), container, TextScope::All), vec!["loaded-panel"]);
    assert_eq!(calls.get(), 1);
}

#[test]
fn lazy_view_error_fallback_and_error_boundary_integration() {
    let (fut1, res1) = manual_future::<Result<&'static str, String>>();
    let (fut2, res2) = manual_future::<Result<&'static str, String>>();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(
                LazyView::try_with_fallback(
                    move || async move { fut1.await.map(Text) },
                    || Text("loading-1"),
                )
                .error_fallback(|err| Text(format!("local-err:{err}"))),
            )
            .child({
                let fut2 = RefCell::new(Some(fut2));
                ErrorBoundary::new(
                    move || {
                        let f = fut2.borrow_mut().take().expect("once");
                        LazyView::try_with_fallback(
                            move || async move { f.await.map(Text) },
                            || Text("loading-2"),
                        )
                    },
                    |report, _reset| Text(format!("boundary-err:{}", report.message)),
                )
            })
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        subtree_texts(surface.store(), container, TextScope::All),
        vec!["loading-1", "loading-2"]
    );

    res1.resolve(Err("chunk-404".to_string()));
    res2.resolve(Err("chunk-500".to_string()));
    let waker = noop_waker();
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(2));

    assert_eq!(
        subtree_texts(surface.store(), container, TextScope::All),
        vec!["local-err:chunk-404", "boundary-err:chunk-500"]
    );
}

#[test]
fn lazy_view_integrates_with_enclosing_suspense_boundary() {
    let (fut, resolver) = manual_future::<&'static str>();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new().child(SuspenseBoundary::new(
            LazyView::new(move || async move { Text(fut.await) }),
            || Text("suspense-fallback"),
        ))
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        subtree_texts(surface.store(), container, TextScope::All),
        vec!["suspense-fallback"]
    );

    resolver.resolve("suspense-resolved");
    let waker = noop_waker();
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(2));
    assert_eq!(
        subtree_texts(surface.store(), container, TextScope::All),
        vec!["suspense-resolved"]
    );
}

#[test]
fn lazy_cache_loads_once_and_renders_synchronously_on_remount() {
    let (fut, resolver) = manual_future::<String>();
    let loader_calls = Rc::new(Cell::new(0u32));
    let loader_calls_c = Rc::clone(&loader_calls);
    let show_sig_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let sh = Rc::clone(&show_sig_h);

    let cache = LazyCache::new(move || {
        loader_calls_c.set(loader_calls_c.get() + 1);
        async move {
            let label = fut.await;
            move || Text(label.clone())
        }
    });

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sh.borrow_mut() = Some(show);
        let cache = cache.clone();
        Node::new().child(
            Show::new(show, move || {
                LazyView::from_cached(cache.clone()).fallback(|| Text("cache-loading"))
            })
            .fallback(|| Text("hidden")),
        )
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(subtree_texts(surface.store(), container, TextScope::All), vec!["cache-loading"]);
    assert_eq!(loader_calls.get(), 1);

    resolver.resolve("cached-ready".to_string());
    let waker = noop_waker();
    assert!(surface.poll_work(&waker));
    surface.reconcile(FrameId(2));
    assert_eq!(subtree_texts(surface.store(), container, TextScope::All), vec!["cached-ready"]);
    assert_eq!(loader_calls.get(), 1);

    // Unmount and remount: must resolve synchronously on the same frame without calling loader again!
    surface.run_in_runtime(|| show_sig_h.borrow().expect("show").set(false));
    surface.reconcile(FrameId(3));
    assert_eq!(subtree_texts(surface.store(), container, TextScope::All), vec!["hidden"]);

    surface.run_in_runtime(|| show_sig_h.borrow().expect("show").set(true));
    surface.reconcile(FrameId(4));
    assert_eq!(subtree_texts(surface.store(), container, TextScope::All), vec!["cached-ready"]);
    assert_eq!(loader_calls.get(), 1);
}

define_split_view!(test_settings_split, "settings_panel", || Text("Settings Ready"));
define_split_view!(
    test_profile_split,
    "user-profile-1",
    |user: String| Text(format!("Profile:{user}"))
);
define_split_fn!(
    test_split_fn_add,
    "compute_sum",
    |a: usize, b: usize| -> usize { a + b }
);

#[test]
fn define_split_fn_resolves_directly_on_native() {
    let mut fut = std::pin::pin!(test_split_fn_add(19, 23));
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let std::task::Poll::Ready(res) = fut.as_mut().poll(&mut cx) else {
        panic!("define_split_fn! must resolve immediately on native");
    };
    assert_eq!(res, Ok(42));
}

#[test]
fn split_chunk_and_define_split_view_resolve_synchronously_on_native() {
    let settings = test_settings_split();
    assert_eq!(settings.chunk_id(), "settings_panel");
    assert_eq!(
        settings.export_symbol().expect("valid symbol"),
        "__nv_split_settings_panel"
    );

    let profile = test_profile_split("Ada".to_string());
    assert_eq!(profile.chunk_id(), "user-profile-1");
    assert_eq!(
        profile.export_symbol().expect("valid symbol"),
        "__nv_split_user-profile-1"
    );

    // On native, both resolve synchronously on Frame 0 without mounting fallback.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(lazy_split_view!(settings, || Text("never-shown")))
            .child(profile)
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        subtree_texts(surface.store(), container, TextScope::All),
        vec!["Settings Ready", "Profile:Ada"]
    );
}

#[test]
fn split_chunk_naming_constants_and_validation() {
    assert_eq!(SPLIT_SYMBOL_PREFIX, "__nv_split_");
    assert_eq!(SPLIT_HOST_OBJECT, "__nvHost");
    assert_eq!(SPLIT_HOST_FN, "loadChunk");
    assert_eq!(SPLIT_HOST_PREFETCH_FN, "prefetchChunk");
    assert_eq!(SPLIT_CHUNK_FILE_PREFIX, "chunk_");

    assert!(is_valid_chunk_id("settings"));
    assert!(is_valid_chunk_id("charts_2d-v1"));
    assert_eq!(
        split_export_symbol("charts_2d-v1").as_deref(),
        Ok("__nv_split_charts_2d-v1")
    );

    assert!(!is_valid_chunk_id(""));
    assert_eq!(validate_chunk_id(""), Err(SplitChunkError::Empty));

    assert!(!is_valid_chunk_id("Settings"));
    assert_eq!(
        validate_chunk_id("Settings"),
        Err(SplitChunkError::InvalidChar {
            index: 0,
            byte: b'S',
        })
    );
    assert!(!is_valid_chunk_id("a/b"));
    assert!(!is_valid_chunk_id("a.b"));
    assert!(!is_valid_chunk_id("a b"));

    let too_long = "a".repeat(MAX_CHUNK_ID_LEN + 1);
    assert!(!is_valid_chunk_id(&too_long));
    assert_eq!(
        validate_chunk_id(&too_long),
        Err(SplitChunkError::TooLong {
            len: MAX_CHUNK_ID_LEN + 1,
            max: MAX_CHUNK_ID_LEN,
        })
    );
}

#[test]
fn load_wasm_chunk_deduplicates_concurrent_loads_caches_success_and_allows_retry_on_error() {
    reset_wasm_chunk_cache();
    clear_wasm_chunk_loader();

    let calls = Rc::new(Cell::new(0u32));
    type PendingResolvers = Rc<RefCell<Vec<ManualResolver<Result<(), String>>>>>;
    let pending: PendingResolvers = Rc::new(RefCell::new(Vec::new()));

    let calls_c = Rc::clone(&calls);
    let pending_c = Rc::clone(&pending);
    set_wasm_chunk_loader(move |_chunk_id| {
        calls_c.set(calls_c.get() + 1);
        let (fut, resolver) = manual_future::<Result<(), String>>();
        pending_c.borrow_mut().push(resolver);
        Box::pin(fut)
    });

    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);

    // Invalid chunk_id fails immediately without invoking loader.
    let mut bad = std::pin::pin!(load_wasm_chunk("Bad/Id"));
    assert!(matches!(bad.as_mut().poll(&mut cx), Poll::Ready(Err(_))));
    assert_eq!(calls.get(), 0);

    // Two concurrent loads for the same chunk_id trigger ONLY ONE loader invocation.
    let mut f1 = std::pin::pin!(load_wasm_chunk("charts"));
    let mut f2 = std::pin::pin!(load_wasm_chunk("charts"));
    assert!(matches!(f1.as_mut().poll(&mut cx), Poll::Pending));
    assert!(matches!(f2.as_mut().poll(&mut cx), Poll::Pending));
    assert_eq!(calls.get(), 1);
    assert!(!is_wasm_chunk_loaded("charts"));

    // Fail the first attempt: both waiters get Err, and chunk is NOT cached so retry works.
    pending
        .borrow_mut()
        .pop()
        .expect("resolver")
        .resolve(Err("network-offline".to_string()));
    assert_eq!(
        f1.as_mut().poll(&mut cx),
        Poll::Ready(Err("network-offline".to_string()))
    );
    assert_eq!(
        f2.as_mut().poll(&mut cx),
        Poll::Ready(Err("network-offline".to_string()))
    );
    assert!(!is_wasm_chunk_loaded("charts"));

    // Retry succeeds and caches loaded state.
    let mut f3 = std::pin::pin!(load_wasm_chunk("charts"));
    assert!(matches!(f3.as_mut().poll(&mut cx), Poll::Pending));
    assert_eq!(calls.get(), 2);
    pending.borrow_mut().pop().expect("resolver").resolve(Ok(()));
    assert_eq!(f3.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    assert!(is_wasm_chunk_loaded("charts"));

    // Subsequent load resolves immediately from cache with zero loader calls.
    let mut f4 = std::pin::pin!(load_wasm_chunk("charts"));
    assert_eq!(f4.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    assert_eq!(calls.get(), 2);

    clear_wasm_chunk_loader();
    reset_wasm_chunk_cache();
}

define_split_view!(
    test_setup_split,
    "setup_ext_chunk",
    || Text("With Setup"),
    setup: |cx| {
        cx.register_backend_extension_once("ext_alpha", |any| {
            if let Some(b) = any.downcast_mut::<ExtensionRecordingBackend>() {
                b.applied_before_commit.push(("ext_alpha", b.commits));
            }
        });
    }
);

struct ExtensionRecordingBackend {
    commits: usize,
    applied_before_commit: Vec<(&'static str, usize)>,
}

impl nativeview_engine::StoreBackend for ExtensionRecordingBackend {
    fn name(&self) -> &'static str {
        "ext-recording"
    }
    fn set_viewport(&mut self, _: SurfaceId, _: nativeview_engine::Viewport) {}
    fn commit(
        &mut self,
        _: &nativeview_store::NodeStore,
        _: &nativeview_store::ChangeSet,
    ) -> Result<nativeview_engine::BackendApplyStats, nativeview_engine::BackendError> {
        self.commits += 1;
        Ok(nativeview_engine::BackendApplyStats::default())
    }
    fn apply_extension(&mut self, ext: &mut dyn FnMut(&mut dyn core::any::Any)) {
        ext(self);
    }
    fn reset(&mut self) {}
}

#[test]
fn split_view_setup_records_chunk_applies_extension_before_commit_and_deduplicates() {
    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let ss = Rc::clone(&show_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *ss.borrow_mut() = Some(show);
        Show::new(show, || test_setup_split())
    });
    let mut backend = ExtensionRecordingBackend {
        commits: 0,
        applied_before_commit: Vec::new(),
    };

    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    assert!(surface.mounted_split_chunks().contains("setup_ext_chunk"));
    assert_eq!(backend.commits, 1);
    assert_eq!(
        backend.applied_before_commit,
        vec![("ext_alpha", 0)],
        "extension must run AFTER reconcile and BEFORE backend.commit on the same frame"
    );

    // Unmount and remount: extension key is already applied, so it must not fire again and
    // calling `register_backend_extension_once` again allocates nothing.
    surface.run_in_runtime(|| show_slot.borrow().unwrap().set(false));
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    surface.run_in_runtime(|| show_slot.borrow().unwrap().set(true));
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert_eq!(backend.applied_before_commit.len(), 1);

    // Direct zero-alloc proof: re-registering an already-registered extension key in `MountCx`
    // performs 0 heap allocations (closure is never boxed).
    let ((), pos_allocs) = nativeview_test_support::count_allocs(|| {
        let _b = Box::new(42u64);
    });
    assert!(pos_allocs > 0, "positive control: Box::new must be observed by CountingAlloc");

    let mut steady = ReactiveSurface::new(SurfaceId::ROOT, || {
        let tick = Signal::new(0u32);
        struct SteadyExtView(Signal<u32>);
        impl View for SteadyExtView {
            fn mount(self, cx: &mut MountCx<'_>, _target: &mut ChildTarget<'_>) {
                cx.register_backend_extension_once("steady_key", |_| {});
                let sig = self.0;
                nativeview_reactive::create_effect_with_payload_in_scope(
                    cx.current_scope(),
                    move |payload| {
                        let _ = sig.get();
                        let _ = nativeview_view::with_mount_cx(payload, |cx| {
                            let again = cx.register_backend_extension_once("steady_key", |_| {});
                            assert!(!again);
                        });
                    },
                );
            }
        }
        nativeview_reactive::provide_context_in_scope(nativeview_reactive::ScopeId::ROOT, tick);
        SteadyExtView(tick)
    });
    steady.commit_to(FrameId(1), &mut backend).expect("steady frame 1");
    let tick = steady
        .in_root_scope(nativeview_reactive::try_use_context::<Signal<u32>>)
        .expect("tick context");
    // Warm reactive dirty-queue buffers once before measuring steady-state zero allocs.
    steady.run_in_runtime(|| tick.set(1));
    steady.commit_to(FrameId(2), &mut backend).expect("steady frame 2");
    let ((), steady_allocs) = nativeview_test_support::count_allocs(|| {
        steady.run_in_runtime(|| tick.set(2));
        steady.commit_to(FrameId(3), &mut backend).expect("steady frame 3");
    });
    assert_eq!(
        steady_allocs, 0,
        "re-registering an applied extension key must perform 0 heap allocations"
    );
}

#[test]
fn mark_split_chunk_loaded_and_prefetch_split_chunk_contract() {
    reset_wasm_chunk_cache();
    clear_split_chunk_prefetcher();

    let prefetched: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let pf = Rc::clone(&prefetched);
    set_split_chunk_prefetcher(move |id| pf.borrow_mut().push(id.to_string()));

    assert!(!mark_split_chunk_loaded("Bad/Id"));
    prefetch_split_chunk("Bad/Id");
    assert!(prefetched.borrow().is_empty());

    prefetch_split_chunk("charts_chunk");
    assert_eq!(*prefetched.borrow(), vec!["charts_chunk".to_string()]);

    assert!(mark_split_chunk_loaded("charts_chunk"));
    assert!(is_wasm_chunk_loaded("charts_chunk"));
    // Already-loaded chunks must not be prefetched again.
    prefetch_split_chunk("charts_chunk");
    assert_eq!(prefetched.borrow().len(), 1);

    clear_split_chunk_prefetcher();
    reset_wasm_chunk_cache();
}

type KeptSignal = Rc<RefCell<Option<Signal<i32>>>>;

struct StatefulLazyLeaf(KeptSignal);

impl View for StatefulLazyLeaf {
    fn mount(self, cx: &mut nativeview_view::MountCx<'_>, target: &mut nativeview_view::ChildTarget<'_>) {
        let sig = Signal::new(0i32);
        self.0.borrow_mut().replace(sig);
        Text(move || sig.get().to_string()).mount(cx, target);
    }
}

#[test]
fn direct_split_chunk_siblings_preserve_distinct_callsite_state() {
    use nativeview_view::{define_split_view, SplitChunk};

    define_split_view!(macro_chunk_panel, "macro_panel", |out: KeptSignal| {
        StatefulLazyLeaf(out)
    });

    fn make_direct(out: KeptSignal) -> AnyView {
        AnyView::new(StatefulLazyLeaf(out))
    }

    fn mount_chunks(show_lead: bool, slots: &[KeptSignal; 5]) -> AnyView {
        let mut root = Node::new();
        if show_lead {
            let ld = Rc::clone(&slots[0]);
            root = root.child(SplitChunk::new("lead_chunk", move || make_direct(Rc::clone(&ld))));
        }
        let d = Rc::clone(&slots[1]);
        root = root.child(SplitChunk::new("direct_chunk", move || make_direct(Rc::clone(&d))));
        if show_lead {
            root = root.child(macro_chunk_panel(Rc::clone(&slots[2])));
        }
        root = root
            .child(macro_chunk_panel(Rc::clone(&slots[3])))
            .child(macro_chunk_panel(Rc::clone(&slots[4])));
        AnyView::new(root)
    }

    let s1_slots: [KeptSignal; 5] = Default::default();
    let s1_mount = s1_slots.clone();
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || mount_chunks(false, &s1_mount));
    let _ = s1.reconcile(FrameId(1));
    let snap = s1.runtime().run(|| {
        s1_slots[1].borrow().unwrap().set(41);
        s1_slots[3].borrow().unwrap().set(82);
        s1_slots[4].borrow().unwrap().set(93);
        s1.runtime().dump_all_state()
    });

    // Rebuild with stateful lead SplitChunk::new and stateful lead define_split_view! inserted
    // BEFORE surviving direct and dual macro_chunk_panel siblings.
    let s2_slots: [KeptSignal; 5] = Default::default();
    let s2_mount = s2_slots.clone();
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        mount_chunks(true, &s2_mount)
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));
    s2.runtime().run(|| {
        assert_eq!(s2_slots[0].borrow().unwrap().get(), 0, "inserted SplitChunk::new must start fresh");
        assert_eq!(s2_slots[1].borrow().unwrap().get(), 41, "surviving direct SplitChunk::new must keep state");
        assert_eq!(s2_slots[2].borrow().unwrap().get(), 0, "inserted define_split_view! must start fresh");
        assert_eq!(s2_slots[3].borrow().unwrap().get(), 82, "first define_split_view! sibling must keep state");
        assert_eq!(s2_slots[4].borrow().unwrap().get(), 93, "second define_split_view! sibling must keep state");
    });
}

#[test]
fn lazy_cache_cold_async_snapshot_restores_on_warm_sync_remount() {
    let (fut, resolver) = manual_future::<()>();
    let out_slot: Rc<RefCell<KeptSignal>> = Rc::new(RefCell::new(Rc::default()));
    let out_for_cache = Rc::clone(&out_slot);
    let cache = LazyCache::new(move || async move {
        fut.await;
        let out_fn = Rc::clone(&out_for_cache);
        move || StatefulLazyLeaf(Rc::clone(&out_fn.borrow()))
    });
    fn mount_cached(cache: LazyCache) -> AnyView {
        AnyView::new(Node::new().child(LazyView::from_cached(cache).fallback(|| Text("loading"))))
    }

    let cold_out: KeptSignal = Rc::default();
    *out_slot.borrow_mut() = Rc::clone(&cold_out);
    let cache_cold = cache.clone();
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || mount_cached(cache_cold));
    let _ = s1.reconcile(FrameId(1));
    resolver.resolve(());
    assert!(s1.poll_work(&noop_waker()));
    let _ = s1.reconcile(FrameId(2));
    let snap = s1.runtime().run(|| {
        cold_out.borrow().unwrap().set(777);
        s1.runtime().dump_all_state()
    });

    // Warm/loaded cache takes the synchronous fast path and must match cold-async path_hash.
    let warm_out: KeptSignal = Rc::default();
    *out_slot.borrow_mut() = Rc::clone(&warm_out);
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        mount_cached(cache)
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));
    s2.runtime().run(|| {
        assert_eq!(
            warm_out.borrow().unwrap().get(),
            777,
            "warm synchronous LazyCache remount must match cold async content-scope path_hash"
        );
    });
}
