//! Lifecycle, re-entrancy, drop-time slab cancellation, closure-drop ordering, and unwind
//! safety tests for [`DirectHostHandle`] and [`DirectEventBus`].

#![cfg(not(target_arch = "wasm32"))]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dioxus_core::Element;
use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION,
    NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{DioxusSurface, DirectEventBus, DirectEventSubscription, DirectHostHandle};

const SVC_LINKING_DIRECT: HostServiceId = HostServiceId(0x7200_0001);
const EVENT_URL_RECEIVED: u32 = 1;
const SVC_SYSENV_DIRECT: HostServiceId = HostServiceId(0x7200_0002);
const EVENT_THEME_SNAPSHOT: u32 = 1;

fn make_stub_env(reload_gen: u32, ctx_tag: usize) -> NvDirectHostEnv {
    NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, reload_gen),
        env_ctx: ctx_tag as *mut c_void,
        get_host_ops: None,
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    }
}

struct OwnerSignal<T: 'static>(Signal<T>);
impl<T: 'static> OwnerSignal<T> {
    #[inline]
    fn get(&self) -> Signal<T> {
        self.0
    }
}
// SAFETY: Used strictly on the owner thread inside `DioxusSurface::in_root_scope`.
unsafe impl<T: 'static> Send for OwnerSignal<T> {}

#[test]
fn direct_event_bus_reentrant_subscribe_unsubscribe_and_nested_dispatch_never_panics() {
    let bus = DirectEventBus::new();
    let svc_a = HostServiceId(0x7210_0001);
    let svc_b = HostServiceId(0x7210_0002);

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
    let self_drop_count = Rc::new(Cell::new(0usize));
    struct CountDrop(Rc<Cell<usize>>);
    impl Drop for CountDrop {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let self_drop_guard = CountDrop(Rc::clone(&self_drop_count));
    let sub_a = bus.subscribe(svc_a, 1, move |bytes| {
        let _ = &self_drop_guard;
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
    // Notice: A ran, B was skipped (unsubscribed by A), nested-b ran, C received nested-a,
    // and A self-unsubscribed and dropped its closure eagerly upon returning!
    assert_eq!(
        *log.borrow(),
        vec!["A:first", "other:nested-b", "C:nested-a"]
    );
    assert_eq!(self_drop_count.get(), 1);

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
            let _ = self.bus.dispatch(HostServiceId(0x7210_0099), 1, 0, b"drop");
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

    let _ = *drop_counter.read();
    rsx! {
        view {
            nv_style: TypedStyle::col().width_px(240.0).height_px(60.0),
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
                let env_is_none = dioxus_core::try_consume_context::<DirectHostHandle>()
                    .is_some_and(|h| h.peek_env().is_none());
                self.saw_unbound.store(env_is_none, Ordering::Release);
                let mut sig = self.sig.get();
                sig += 1;
                self.sig_writes.fetch_add(1, Ordering::AcqRel);
            }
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
        NV_DIRECT_EVENT_FLAG_RETAINED,
        b"gen10-theme",
    ));
    assert_eq!(surface.direct_events().retained_count(), 1);
    surface.reconcile(FrameId(2));
    assert_eq!(
        *probe.observed_gens.lock().expect("obs"),
        vec![None, Some(10)]
    );

    let drop_probe1 = ContDropProbe {
        has_runtime: Arc::clone(&probe.drop_had_runtime),
        saw_unbound: Arc::clone(&probe.drop_saw_unbound),
        hits: Arc::clone(&probe.drop_hits),
        sig_writes: Arc::clone(&probe.drop_sig_writes),
        sig: OwnerSignal(root_drop_sig),
    };
    let _req1 = surface
        .direct_host()
        .local_async()
        .insert(Box::new(move |_, _| {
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
    prev.traits().set::<KeyboardInsets>(KeyboardInsets::new(
        280.0,
        250,
        KeyboardInsetFlags::VISIBLE,
    ));
    assert!(prev.set_text_scale(1.75));
    let env = make_stub_env(99, 0x9999);
    prev.bind_direct_host(Some(env));
    let _ = prev.dispatch_direct_event(
        SVC_SYSENV_DIRECT,
        EVENT_THEME_SNAPSHOT,
        NV_DIRECT_EVENT_FLAG_RETAINED,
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

/// P1-1 regression: dropping a rebuilt `DioxusSurface` while `NvDirectHostEnv` is still bound
/// cancels all bound `slab_req_id`s via `env.cancel_async_slot` AND distinct `LocalAsyncTable`
/// instances never allocate colliding `local_req_id`s.
#[test]
fn rebuilt_surface_drop_cancels_bound_slab_slots_and_avoids_local_req_id_collision() {
    struct CancelSpy {
        cancelled: Mutex<Vec<u64>>,
    }
    unsafe extern "C" fn spy_cancel(env_ctx: *mut c_void, slab_req_id: u64) -> i32 {
        // SAFETY: `env_ctx` points to `spy` pinned on the stack for the duration of this test.
        let spy = unsafe { &*(env_ctx as *const CancelSpy) };
        spy.cancelled.lock().expect("cancelled").push(slab_req_id);
        0
    }

    let spy = Box::new(CancelSpy {
        cancelled: Mutex::new(Vec::new()),
    });
    let mut env = make_stub_env(7, 0);
    env.env_ctx = (&*spy as *const CancelSpy).cast_mut().cast();
    env.cancel_async_slot = Some(spy_cancel);

    let mut prev = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    prev.bind_direct_host(Some(env));

    let local_a = prev.direct_host().local_async().insert(Box::new(|_, _| {}));
    prev.direct_host().local_async().bind_slab_id(local_a, 7001);
    let local_b = prev.direct_host().local_async().insert(Box::new(|_, _| {}));
    prev.direct_host().local_async().bind_slab_id(local_b, 7002);

    let next = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    next.inherit_host_state_from(&prev);
    let local_next = next.direct_host().local_async().insert(Box::new(|_, _| {}));
    next.direct_host()
        .local_async()
        .bind_slab_id(local_next, 8001);

    // Distinct surfaces' LocalAsyncTables MUST produce globally disjoint `local_req_id`s.
    assert_ne!(local_a, local_next);
    assert_ne!(local_b, local_next);

    // Drop `prev` WITHOUT calling `bind_direct_host(None)` (simulating `NvApp` surface rebuild).
    drop(prev);

    let mut cancelled = spy.cancelled.lock().expect("cancelled").clone();
    cancelled.sort_unstable();
    assert_eq!(
        cancelled,
        vec![7001, 7002],
        "dropping a still-bound surface must cancel every bound host slab slot"
    );

    // Explicit `bind_direct_host(None)` cancels `next`'s own slab slot exactly once (env_ctx is
    // still live until bind(None) returns); the later drop has nothing left to cancel.
    let mut next = next;
    next.bind_direct_host(None);
    assert!(next.direct_host().local_async().is_empty());
    drop(next);
    let mut cancelled_after = spy.cancelled.lock().expect("cancelled").clone();
    cancelled_after.sort_unstable();
    assert_eq!(cancelled_after, vec![7001, 7002, 8001]);
}

/// Rebinding host A → host B (without an intermediate `bind_direct_host(None)`) MUST cancel A's
/// in-flight slab slots on A's `env_ctx` and never forward A's request ids to B.
#[test]
fn rebind_a_to_b_cancels_pending_slab_slots_on_previous_env_only() {
    struct CancelSpy {
        cancelled: Mutex<Vec<u64>>,
    }
    unsafe extern "C" fn spy_cancel(env_ctx: *mut c_void, slab_req_id: u64) -> i32 {
        // SAFETY: `env_ctx` points to a boxed `CancelSpy` alive for the whole test.
        let spy = unsafe { &*(env_ctx as *const CancelSpy) };
        spy.cancelled.lock().expect("cancelled").push(slab_req_id);
        0
    }
    let spy_env = |spy: &CancelSpy, reload_gen: u32| {
        let mut env = make_stub_env(reload_gen, 0);
        env.env_ctx = (spy as *const CancelSpy).cast_mut().cast();
        env.cancel_async_slot = Some(spy_cancel);
        env
    };
    let spy_a = Box::new(CancelSpy { cancelled: Mutex::new(Vec::new()) });
    let spy_b = Box::new(CancelSpy { cancelled: Mutex::new(Vec::new()) });

    let mut surface = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    assert!(surface.bind_direct_host(Some(spy_env(&spy_a, 1))));
    let fired = Arc::new(AtomicBool::new(false));
    let fired_cb = Arc::clone(&fired);
    let local_async = Arc::clone(surface.direct_host().local_async());
    let pending = local_async.insert(Box::new(move |_, _| fired_cb.store(true, Ordering::SeqCst)));
    local_async.bind_slab_id(pending, 4242);
    // A pending continuation without a slab slot is dropped but never cancelled over FFI.
    let _unbound = local_async.insert(Box::new(|_, _| {}));

    assert!(surface.bind_direct_host(Some(spy_env(&spy_b, 2))));

    assert_eq!(*spy_a.cancelled.lock().expect("a"), vec![4242], "A's slot cancelled on A");
    assert!(spy_b.cancelled.lock().expect("b").is_empty(), "B never sees A's request ids");
    assert!(local_async.is_empty(), "A's continuations dropped on rebind");
    assert!(!surface.dispatch_direct_completion(pending, 0, &[]), "stale completion ignored");
    assert!(!fired.load(Ordering::SeqCst));

    // Idempotent re-bind of B cancels nothing; unbinding B cancels nothing further either.
    assert!(!surface.bind_direct_host(Some(spy_env(&spy_b, 2))));
    assert!(surface.bind_direct_host(None));
    assert_eq!(spy_a.cancelled.lock().expect("a").len(), 1);
    assert!(spy_b.cancelled.lock().expect("b").is_empty());
}

/// P1-4 regression: an externally held `DirectEventSubscription` outliving `DioxusSurface::drop`
/// MUST NOT keep the callback closure alive past `DioxusSurface::drop` / `VirtualDom` teardown,
/// and calling `replace_callback` on a dead subscription must not store a new closure.
#[test]
fn external_direct_event_subscription_drops_closure_inside_surface_drop_before_vdom_teardown() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    let root_sig =
        surface.in_root_scope(|| Signal::new_in_scope(0usize, dioxus_core::ScopeId::ROOT));

    let drop_hits = Arc::new(AtomicUsize::new(0));
    let had_runtime = Arc::new(AtomicBool::new(false));
    let sig_writes = Arc::new(AtomicUsize::new(0));

    struct SubDropProbe {
        hits: Arc<AtomicUsize>,
        had_runtime: Arc<AtomicBool>,
        sig_writes: Arc<AtomicUsize>,
        sig: Signal<usize>,
    }
    impl Drop for SubDropProbe {
        fn drop(&mut self) {
            self.hits.fetch_add(1, Ordering::AcqRel);
            let live = dioxus_core::Runtime::try_current().is_some();
            self.had_runtime.store(live, Ordering::Release);
            if live {
                let mut sig = self.sig;
                sig += 1;
                self.sig_writes.fetch_add(1, Ordering::AcqRel);
            }
        }
    }

    let probe = SubDropProbe {
        hits: Arc::clone(&drop_hits),
        had_runtime: Arc::clone(&had_runtime),
        sig_writes: Arc::clone(&sig_writes),
        sig: root_sig,
    };

    // Hold `external_sub` OUTSIDE the Dioxus component tree so it outlives `surface`!
    let external_sub = surface
        .direct_events()
        .subscribe(SVC_SYSENV_DIRECT, EVENT_THEME_SNAPSHOT, move |_| {
            let _ = &probe;
        });
    assert_eq!(drop_hits.load(Ordering::Acquire), 0);

    // Drop `surface` while `external_sub` is STILL alive!
    drop(surface);

    // Closure MUST have dropped inside `DioxusSurface::drop` while `ScopeId::ROOT` was live!
    assert_eq!(
        drop_hits.load(Ordering::Acquire),
        1,
        "clear_all() must eagerly drop subscriber closures even when external handles exist"
    );
    assert!(
        had_runtime.load(Ordering::Acquire),
        "closure Drop must execute inside ScopeId::ROOT before VirtualDom drops"
    );
    assert_eq!(sig_writes.load(Ordering::Acquire), 1);

    // Calling `replace_callback` on the deactivated subscription must drop the new closure
    // immediately instead of retaining it in a dead slot.
    let late_dropped = Arc::new(AtomicBool::new(false));
    struct LateDrop(Arc<AtomicBool>);
    impl Drop for LateDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let late_guard = LateDrop(Arc::clone(&late_dropped));
    external_sub.replace_callback(move |_| {
        let _ = &late_guard;
    });
    assert!(
        late_dropped.load(Ordering::Acquire),
        "replace_callback on a deactivated subscription must drop the closure immediately"
    );

    // Dropping `external_sub` later outside any Dioxus runtime must be a safe no-op.
    drop(external_sub);
    assert_eq!(drop_hits.load(Ordering::Acquire), 1);
}

/// P2-2 regression: panicking inside a retained-snapshot `DirectEventBus::subscribe` callback
/// must automatically unsubscribe the slot and drop its closure instead of leaking a zombie entry.
#[test]
fn direct_event_bus_subscribe_panic_in_retained_callback_unsubscribes_cleanly() {
    let bus = DirectEventBus::new();
    let svc = HostServiceId(0x7220_0001);
    assert!(!bus.dispatch(svc, 1, NV_DIRECT_EVENT_FLAG_RETAINED, b"seed"));

    let dropped = Rc::new(Cell::new(false));
    struct DropFlag(Rc<Cell<bool>>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    let guard = DropFlag(Rc::clone(&dropped));

    let res = catch_unwind(AssertUnwindSafe(|| {
        let _sub = bus.subscribe(svc, 1, move |_| {
            let _ = &guard;
            panic!("intentional retained subscribe panic");
        });
    }));
    assert!(res.is_err(), "retained callback panic must propagate");
    assert_eq!(
        bus.subscriber_count(),
        0,
        "unwinding subscribe must clean up the subscriber slot"
    );
    assert!(dropped.get(), "unwinding subscribe must drop the callback closure");
    assert!(
        !bus.dispatch(svc, 1, 0, b"after-panic"),
        "no zombie subscriber may remain after retained-callback unwind"
    );
}

/// P2-3 regression: reading a cloned `DirectHostHandle` whose originating `VirtualDom` was dropped
/// inside a different live `VirtualDom`'s render scope must NOT panic.
#[test]
fn cloned_direct_host_handle_read_in_another_vdom_after_origin_drop_never_panics() {
    let mut origin = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    origin.bind_direct_host(Some(make_stub_env(3, 0x3333)));
    let stale_handle = origin.direct_host().clone();
    drop(origin);

    let observed = Arc::new(AtomicBool::new(false));
    #[derive(Clone)]
    struct CrossVdomCtx {
        stale: DirectHostHandle,
        observed: Arc<AtomicBool>,
    }
    fn reader_app() -> Element {
        let ctx = consume_context::<CrossVdomCtx>();
        // Both `env()` and `binding_revision()` run with `ReactiveContext::current().is_some()`.
        assert!(ctx.stale.env().is_none());
        let _ = ctx.stale.binding_revision();
        ctx.observed.store(true, Ordering::Release);
        rsx! { view {} }
    }

    let mut other = DioxusSurface::new_with_context(
        SurfaceId::ROOT,
        reader_app,
        CrossVdomCtx {
            stale: stale_handle,
            observed: Arc::clone(&observed),
        },
    );
    other.reconcile(FrameId(1));
    assert!(observed.load(Ordering::Acquire));
}

#[test]
fn bind_direct_host_returns_changed_and_matches_env_detects_idempotent_rebind() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    let env_a = make_stub_env(1, 0xAAAA);
    let env_b = make_stub_env(2, 0xBBBB);

    assert!(surface.direct_host().matches_env(None));
    assert!(!surface.direct_host().matches_env(Some(env_a)));
    assert!(!surface.bind_direct_host(None));
    assert_eq!(surface.direct_host().binding_revision(), 0);

    assert!(surface.bind_direct_host(Some(env_a)));
    assert!(surface.direct_host().matches_env(Some(env_a)));
    assert!(!surface.direct_host().matches_env(Some(env_b)));
    assert_eq!(surface.direct_host().binding_revision(), 1);

    // Rebinding identical env is a strict no-op (returns false, revision unchanged).
    assert!(!surface.bind_direct_host(Some(env_a)));
    assert_eq!(surface.direct_host().binding_revision(), 1);

    // Swapping to a different env returns true and bumps revision.
    assert!(surface.bind_direct_host(Some(env_b)));
    assert!(surface.direct_host().matches_env(Some(env_b)));
    assert_eq!(surface.direct_host().binding_revision(), 2);

    // Unbinding returns true once, then false idempotently.
    assert!(surface.bind_direct_host(None));
    assert_eq!(surface.direct_host().binding_revision(), 3);
    assert!(!surface.bind_direct_host(None));
    assert_eq!(surface.direct_host().binding_revision(), 3);
}
