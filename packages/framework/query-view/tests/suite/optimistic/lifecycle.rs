//! Pass 1 Neon review regression tests for optimistic settlement ordering, disposed scopes,
//! and unmounted `QueryBridge` guards (P2 #1 and P2 #3a/g).

use super::*;
use core::cell::Cell;
use core::future::Future;
use core::pin::pin;
use core::task::Context;
use nativeview_reactive::{
    ScopeId, create_child_scope, current_scope_id, dispose_scope, in_scope,
    provide_context_in_scope,
};
use nativeview_view::Show;

#[test]
fn use_optimistic_action_later_m2_settles_before_earlier_m1_fails() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "Original", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let entity_store = EntityStore::with_clock(client.clock());
    entity_store.upsert(TaskItem {
        id: 1,
        title: "Original".into(),
        done: false,
    });

    let opt_slot: Rc<RefCell<Option<UseOptimisticAction<UpdateTask>>>> =
        Rc::new(RefCell::new(None));
    let opt_cap = Rc::clone(&opt_slot);
    let client_mount = client.clone();
    let entities_mount = entity_store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_of_with(GetTask, 1u64, QueryOptions::default().stale_time_ms(60_000));
            let ent = use_entity::<TaskItem, _>(EntityId::new("task-1"));
            let act = use_optimistic_action::<UpdateTask>();
            *opt_cap.borrow_mut() = Some(act);
            Text(move || {
                let qt = q.data().map_or_else(|| "none".into(), |t| t.title.clone());
                let et = ent.get().map_or_else(|| "none".into(), |t| t.title.clone());
                let eo = ent.is_optimistic();
                let pk = act.is_pending_key(ActionKey::record("tasks", "task-1"));
                format!("q={qt}|e={et}|eo={eo}|pk={pk}")
            })
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let act = opt_slot.borrow().expect("optimistic action");
    let key = ActionKey::record("tasks", "task-1");

    let g1 = transport.arm_gate();
    let g2 = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(UpdateTaskArgs {
            id: 1,
            title: "M1Fail".into(),
            done: false,
            fail: true,
        });
        act.run(UpdateTaskArgs {
            id: 1,
            title: "M2Ok".into(),
            done: true,
            fail: false,
        });
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert_eq!(surface.run_in_runtime(|| act.pending_count()), 2);
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("q=M2Ok|e=M2Ok|eo=true|pk=true")
    );

    // Later M2 succeeds FIRST while earlier M1 is still in flight.
    g2.open();
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(act.pending_count(), 1);
        assert!(act.is_pending_key(key));
        assert_eq!(act.data().map(|d| d.title.clone()), Some("M2Ok".into()));
        assert!(act.error().is_none());
        assert!(act.error_for_key(key).is_none());
    });

    // Earlier M1 fails SECOND -> rolls back its overlay cleanly without clobbering M2's data/entity!
    g1.open();
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(act.pending_count(), 0);
        assert!(!act.is_pending_key(key));
        assert_eq!(act.data().map(|d| d.title.clone()), Some("M2Ok".into()));
        assert!(
            act.error().is_none(),
            "stale M1 error must not overwrite newer M2 success"
        );
        assert!(
            act.error_for_key(key).is_none(),
            "stale M1 key error must not overwrite newer M2 success"
        );
    });
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("q=M2Ok|e=M2Ok (confirmed)|eo=false|pk=false"),
        "got: {}",
        live_texts(surface.store()).join("|")
    );
    let h = client
        .subscribe::<GetTask>(&1u64, QueryOptions::default())
        .expect("sub");
    let snap = client.read::<GetTask>(h);
    assert_eq!(snap.optimistic_count, 0);
    assert_eq!(snap.data.expect("data").title, "M2Ok");
    client.unsubscribe(h);
}

#[test]
fn disposed_action_and_optimistic_action_scopes_never_panic_or_mutate() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "Original", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let entity_store = EntityStore::with_clock(client.clock());
    entity_store.upsert(TaskItem {
        id: 1,
        title: "Original".into(),
        done: false,
    });

    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let act_slot: Rc<RefCell<Option<UseAction<UpdateTask>>>> = Rc::new(RefCell::new(None));
    let opt_slot: Rc<RefCell<Option<UseOptimisticAction<UpdateTask>>>> =
        Rc::new(RefCell::new(None));
    let (sc, ac, oc) = (
        Rc::clone(&show_slot),
        Rc::clone(&act_slot),
        Rc::clone(&opt_slot),
    );
    let client_mount = client.clone();
    let entities_mount = entity_store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let show = Signal::new(true);
            *sc.borrow_mut() = Some(show);
            let ac = Rc::clone(&ac);
            let oc = Rc::clone(&oc);
            Show::new(show, move || {
                *ac.borrow_mut() = Some(use_action::<UpdateTask>());
                *oc.borrow_mut() = Some(use_optimistic_action::<UpdateTask>());
                Text("mounted")
            })
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let act = act_slot.borrow().expect("act");
    let opt = opt_slot.borrow().expect("opt");

    // Dispose the child scope owning `act` and `opt`.
    surface.run_in_runtime(|| show_slot.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);

    let key = ActionKey::record("tasks", "task-1");
    let args = UpdateTaskArgs {
        id: 1,
        title: "Disposed".into(),
        done: true,
        fail: false,
    };
    let opt_called = Rc::new(Cell::new(false));
    let opt_cap = Rc::clone(&opt_called);

    surface.run_in_runtime(|| {
        assert!(!act.is_pending());
        assert_eq!(act.pending_count(), 0);
        assert!(!act.is_pending_key(key));
        assert!(act.data().is_none());
        assert!(act.error().is_none());
        assert!(act.error_for_key(key).is_none());
        act.clear_error_for_key(key);
        act.reset();
        act.run(args.clone());
        act.run_keyed(key, args.clone());
        act.run_optimistic(args.clone(), |_| opt_cap.set(true));
        act.run_optimistic_keyed(key, args.clone(), |_| opt_cap.set(true));
        act.run_default(args.clone());

        assert!(!opt.is_pending());
        assert_eq!(opt.pending_count(), 0);
        assert!(!opt.is_pending_key(key));
        assert!(opt.data().is_none());
        assert!(opt.error().is_none());
        assert!(opt.error_for_key(key).is_none());
        opt.clear_error_for_key(key);
        opt.reset();
        opt.run(args.clone());

        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        let call_res = pin!(act.call(args.clone())).poll(&mut cx);
        assert!(matches!(call_res, Poll::Ready(Err(_))));
        let default_res = pin!(opt.call(args)).poll(&mut cx);
        assert!(matches!(default_res, Poll::Ready(Err(_))));
    });

    assert!(!opt_called.get());
    assert_eq!(
        entity_store
            .get::<TaskItem>("task-1")
            .expect("entity")
            .title,
        "Original"
    );
    assert!(
        !entity_store
            .record_status::<TaskItem>("task-1")
            .is_optimistic
    );
}

#[test]
fn unmounted_query_bridge_skips_optimistic_apply_rollback_and_ui_mutation() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "Original", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let entity_store = EntityStore::with_clock(client.clock());
    entity_store.upsert(TaskItem {
        id: 1,
        title: "Original".into(),
        done: false,
    });

    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let (sc, bc) = (Rc::clone(&show_slot), Rc::clone(&bridge_slot));
    let client_mount = client.clone();
    let entities_mount = entity_store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sc.borrow_mut() = Some(show);
        let bc = Rc::clone(&bc);
        let client_inner = client_mount.clone();
        let entities_inner = entities_mount.clone();
        Show::new(show, move || {
            let bc = Rc::clone(&bc);
            QueryClientProvider::new(client_inner.clone(), move || {
                *bc.borrow_mut() = Some(use_query_bridge());
                Text("provider")
            })
            .entity_store(entities_inner.clone())
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_slot.borrow().clone().expect("bridge");

    // Unmount QueryClientProvider -> bridge.slots.borrow().alive becomes false.
    surface.run_in_runtime(|| show_slot.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);

    // Track wake callbacks on QueryClient and EntityStore: zero optimistic writes may occur!
    let query_wakes = Shared::new(AtomicUsize::new(0));
    let entity_wakes = Shared::new(AtomicUsize::new(0));
    let qw = Shared::clone(&query_wakes);
    let ew = Shared::clone(&entity_wakes);
    let qt = client.set_wake_callback(Shared::new(move || {
        qw.fetch_add(1, Ordering::Relaxed);
    }));
    let et = entity_store.set_wake_callback(Shared::new(move || {
        ew.fetch_add(1, Ordering::Relaxed);
    }));
    let qh = client
        .subscribe::<GetTask>(&1u64, QueryOptions::default())
        .expect("sub");
    client
        .set_query_data::<GetTask>(
            &1u64,
            TaskItem {
                id: 1,
                title: "Original".into(),
                done: false,
            },
        )
        .expect("seed");
    query_wakes.store(0, Ordering::Relaxed);
    entity_wakes.store(0, Ordering::Relaxed);

    let opt_called = Rc::new(Cell::new(false));
    let opt_cap = Rc::clone(&opt_called);
    let args = UpdateTaskArgs {
        id: 1,
        title: "ShouldNotApply".into(),
        done: true,
        fail: false,
    };

    surface.run_in_runtime(|| {
        let scope = create_child_scope(current_scope_id()).expect("scope");
        in_scope(scope, || {
            provide_context_in_scope(scope, bridge.clone());
            let act = use_action::<UpdateTask>();
            let opt = use_optimistic_action::<UpdateTask>();
            let form = use_action_form::<UpdateTask>();
            form.register_field("id", "1");
            form.register_field("title", "ShouldNotApply");
            form.set_field_error("title", Some("kept".into()));

            let opt_form = Rc::clone(&opt_called);
            act.run_optimistic(args.clone(), |_| opt_cap.set(true));
            opt.run(args.clone());
            form.submit_optimistic(false, move |_| opt_form.set(true), None, None);

            assert_eq!(act.pending_count(), 0);
            assert_eq!(opt.pending_count(), 0);
            assert_eq!(
                form.field_error("title").as_deref(),
                Some("kept"),
                "unmounted bridge must bail before mutating form/action state"
            );
        });
        dispose_scope(scope);
    });

    assert!(
        !opt_called.get(),
        "optimistic closure must not execute on an unmounted QueryBridge"
    );
    assert_eq!(
        query_wakes.load(Ordering::Relaxed),
        0,
        "QueryClient must not undergo wasted apply+rollback on unmounted QueryBridge"
    );
    assert_eq!(
        entity_wakes.load(Ordering::Relaxed),
        0,
        "EntityStore must not undergo wasted apply+rollback on unmounted QueryBridge"
    );

    client.unsubscribe(qh);
    client.clear_wake_callback(qt);
    entity_store.clear_wake_callback(et);
}

thread_local! {
    static DISPOSE_ON_DECODE: Cell<Option<ScopeId>> = const { Cell::new(None) };
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct DisposeArgs;

impl FormDecode for DisposeArgs {
    fn from_form(_pairs: &FormPairs) -> Result<Self, FieldErrors> {
        if let Some(scope) = DISPOSE_ON_DECODE.with(Cell::take) {
            dispose_scope(scope);
        }
        Ok(Self)
    }
}

procedures! {
    action DisposeAction = "opt_test.v1.Tasks/Dispose" (DisposeArgs) -> TaskItem, TaskErr,
        invalidates |_args, _sink| {};
}

#[test]
fn submission_bails_when_form_state_disposes_before_clear_errors() {
    struct CountTransport(Arc<AtomicUsize>);
    impl Transport for CountTransport {
        fn call_raw<'a>(
            &'a self,
            _req: RawCall,
        ) -> BoxFuture<'a, Result<RawReply, TransportError>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Box::pin(async { Err(TransportError::network("should not fire")) })
        }
    }

    let clock = Shared::new(ManualClock::new(1_000));
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_tr = Arc::clone(&calls);

    let client = erased_query_client_with_clock(
        CountTransport(calls_tr),
        clock,
        QueryClientConfig::default(),
    );
    let form_slot = Rc::new(RefCell::new(None));
    let fc = Rc::clone(&form_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let scope = create_child_scope(current_scope_id()).expect("child");
            in_scope(scope, || {
                *fc.borrow_mut() = Some((scope, use_action_form::<DisposeAction>()));
            });
            Text("root")
        })
    });
    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);

    let (scope, form) = form_slot.borrow().expect("form");
    let opt_called = Rc::new(Cell::new(false));
    let opt_cap = Rc::clone(&opt_called);
    DISPOSE_ON_DECODE.with(|c| c.set(Some(scope)));
    surface.run_in_runtime(|| {
        form.submit_optimistic(false, move |_| opt_cap.set(true), None, None);
    });
    pump_settled(&mut surface, &mut frame);

    assert!(
        !opt_called.get(),
        "disposed form state at clear_errors must bail before optimistic apply"
    );
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "disposed form state at clear_errors must not dispatch RPC"
    );
}
