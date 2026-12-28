use std::panic::{catch_unwind, AssertUnwindSafe};

use nativeview_reactive::{
    create_child_scope, dispose_scope, dump_scope_subtree, in_scope, use_local_from,
    with_scope_snapshot, FlushMode, ReactiveRuntime, ScopeId, Signal, SnapshotError,
};

fn mount_page_signals() -> (Signal<i32>, Signal<String>, Signal<i32>, Signal<u64>) {
    let count = Signal::new(0i32);
    let query = Signal::new(String::new());
    let ephemeral = Signal::new(99i32).volatile();
    let nested_scope =
        create_child_scope(nativeview_reactive::current_scope_id()).expect("nested scope");
    let nested_val = in_scope(nested_scope, || {
        let deep = create_child_scope(nested_scope).expect("deep scope");
        in_scope(deep, || Signal::new(1u64))
    });
    (count, query, ephemeral, nested_val)
}

#[test]
fn dump_and_rehydrate_subtree_across_ordinal_shift_and_cycles() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        // Sibling scope outside the dumped subtree must remain isolated.
        let sibling = create_child_scope(ScopeId::ROOT).unwrap();
        let sibling_sig = in_scope(sibling, || Signal::new(777i32));

        // First mount of route A (child_ord = 1).
        let route_a1 = create_child_scope(ScopeId::ROOT).unwrap();
        let (count, query, ephemeral, nested) = in_scope(route_a1, mount_page_signals);
        count.set(42);
        query.set("rust".to_string());
        ephemeral.set(1234);
        nested.set(9001);

        let snap1 = dump_scope_subtree(route_a1);
        dispose_scope(route_a1);

        // Allocate several unrelated scopes to shift ScopeId::ROOT's next_child_ordinal.
        for _ in 0..5 {
            let tmp = create_child_scope(ScopeId::ROOT).unwrap();
            in_scope(tmp, || {
                let _ = Signal::new(1i32);
            });
            dispose_scope(tmp);
        }

        // Remount route A into a fresh scope with a completely different ordinal.
        let route_a2 = create_child_scope(ScopeId::ROOT).unwrap();
        let (count2, query2, ephemeral2, nested2) =
            with_scope_snapshot(route_a2, &snap1, mount_page_signals).expect("valid snapshot");

        assert_eq!(count2.get(), 42);
        query2.with_view(|s| assert_eq!(s, "rust"));
        // Volatile slots are excluded from subtree snapshots and reset to default.
        assert_eq!(ephemeral2.get(), 99);
        assert_eq!(nested2.get(), 9001);
        // Sibling untouched.
        assert_eq!(sibling_sig.get(), 777);

        // Mutate and run a second dehydrate -> rehydrate cycle.
        count2.set(100);
        query2.set("nativeview".to_string());
        nested2.set(4242);
        let snap2 = dump_scope_subtree(route_a2);
        dispose_scope(route_a2);

        let route_a3 = create_child_scope(ScopeId::ROOT).unwrap();
        let (count3, query3, ephemeral3, nested3) =
            with_scope_snapshot(route_a3, &snap2, mount_page_signals).expect("valid snapshot 2");
        assert_eq!(count3.get(), 100);
        query3.with_view(|s| assert_eq!(s, "nativeview"));
        assert_eq!(ephemeral3.get(), 99);
        assert_eq!(nested3.get(), 4242);
    });
}

#[test]
fn use_local_from_rehydrates_automatically_from_scoped_snapshot() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let mount = || {
            let source = Signal::new(10u32);
            let derived = use_local_from(source, |v| format!("val={v}"));
            (source, derived)
        };

        let s1 = create_child_scope(ScopeId::ROOT).unwrap();
        let (src1, _) = in_scope(s1, mount);
        src1.set(55);
        let snap = dump_scope_subtree(s1);
        dispose_scope(s1);

        let s2 = create_child_scope(ScopeId::ROOT).unwrap();
        let (src2, local2) = with_scope_snapshot(s2, &snap, mount).expect("rehydrate");
        assert_eq!(src2.get(), 55);
        assert_eq!(local2.read().as_str(), "val=55");
    });
}

#[test]
fn nested_with_scope_snapshot_composes_and_isolates_scopes() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let mount_tab = || Signal::new(0i32);
        let mount_outer = || Signal::new(0i32);

        let outer1 = create_child_scope(ScopeId::ROOT).unwrap();
        let outer_sig1 = in_scope(outer1, mount_outer);
        outer_sig1.set(11);
        let tab1 = create_child_scope(outer1).unwrap();
        let tab_sig1 = in_scope(tab1, mount_tab);
        tab_sig1.set(22);

        let tab_snap = dump_scope_subtree(tab1);
        let outer_snap = dump_scope_subtree(outer1);
        dispose_scope(outer1);

        let outer2 = create_child_scope(ScopeId::ROOT).unwrap();
        let (outer_sig2, tab_sig2, outer_after_tab) =
            with_scope_snapshot(outer2, &outer_snap, || {
                let o1 = mount_outer();
                let tab2 = create_child_scope(outer2).unwrap();
                let t = with_scope_snapshot(tab2, &tab_snap, mount_tab).expect("tab snap");
                let after = Signal::new(3i32);
                (o1, t, after)
            })
            .expect("outer snap");

        assert_eq!(outer_sig2.get(), 11);
        assert_eq!(tab_sig2.get(), 22);
        assert_eq!(outer_after_tab.get(), 3);
    });
}

#[test]
fn panic_inside_with_scope_snapshot_unwinds_cleanly_and_invalid_bytes_err() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let s1 = create_child_scope(ScopeId::ROOT).unwrap();
        in_scope(s1, || Signal::new(7i32).set(99));
        let snap = dump_scope_subtree(s1);
        dispose_scope(s1);

        let s2 = create_child_scope(ScopeId::ROOT).unwrap();
        let res = catch_unwind(AssertUnwindSafe(|| {
            let _ = with_scope_snapshot(s2, &snap, || -> () {
                panic!("boom during mount");
            });
        }));
        assert!(res.is_err());

        // Scoped snapshot stack must be cleanly popped; fresh mount gets default value.
        let s3 = create_child_scope(ScopeId::ROOT).unwrap();
        let fresh = in_scope(s3, || Signal::new(5i32));
        assert_eq!(fresh.get(), 5);

        // Corrupt bytes return Err(SnapshotError).
        let err = with_scope_snapshot(s3, b"bad", || 1).unwrap_err();
        assert_eq!(err, SnapshotError::TooShort);
    });
}

#[test]
fn with_scope_snapshot_inside_active_effect_hydrates_deferred_child_effects() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let mount_deferred_signal = |out: Rc<RefCell<Option<Signal<u32>>>>| {
            let parent = nativeview_reactive::current_scope_id();
            nativeview_reactive::create_effect_in_scope(parent, move || {
                let branch = create_child_scope(parent).unwrap();
                let sig = in_scope(branch, || Signal::new(0u32));
                *out.borrow_mut() = Some(sig);
            });
        };

        // Initial mount inside a child scope.
        let s1 = create_child_scope(ScopeId::ROOT).unwrap();
        let captured1: Rc<RefCell<Option<Signal<u32>>>> = Rc::new(RefCell::new(None));
        in_scope(s1, || mount_deferred_signal(Rc::clone(&captured1)));
        let sig1 = captured1.borrow().expect("initial deferred signal");
        sig1.set(777);

        let snap = dump_scope_subtree(s1);
        dispose_scope(s1);

        // Remount inside an active outer effect (`is_flushing == true`), mirroring `RetainedOutlet`
        // mounting a route whose `Match`/`Show`/`For` queues an initial branch effect.
        let trigger = Signal::new(0u32);
        let captured2: Rc<RefCell<Option<Signal<u32>>>> = Rc::new(RefCell::new(None));
        let cap2_clone = Rc::clone(&captured2);
        let snap_clone = snap.clone();
        nativeview_reactive::create_effect(move || {
            if trigger.get() == 1 {
                let s2 = create_child_scope(ScopeId::ROOT).unwrap();
                let cap = Rc::clone(&cap2_clone);
                with_scope_snapshot(s2, &snap_clone, move || {
                    mount_deferred_signal(cap);
                })
                .expect("rehydrate inside active effect");
            }
        });

        trigger.set(1);
        let sig2 = captured2.borrow().expect("rehydrated deferred signal");
        assert_eq!(
            sig2.get(),
            777,
            "deferred child effect inside active flush must hydrate from scoped snapshot"
        );

        // After flush completes, deferred scoped snapshots must be drained so fresh scopes get defaults.
        let s3 = create_child_scope(ScopeId::ROOT).unwrap();
        let captured3: Rc<RefCell<Option<Signal<u32>>>> = Rc::new(RefCell::new(None));
        in_scope(s3, || mount_deferred_signal(Rc::clone(&captured3)));
        assert_eq!(captured3.borrow().unwrap().get(), 0);
    });
}
