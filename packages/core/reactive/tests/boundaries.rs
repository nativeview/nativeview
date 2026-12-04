//! Boundary & cross-surface tests: ErrorContext (nearest non-tripped boundary, faulted flag,
//! UiErrorReport, ErrorBoundaryReset, effect/task panic capture), SuspenseContext (many-to-many
//! shared fetch + sibling error unmount without deadlock), and unified SharedAtom / SharedSignal.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::Waker;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{
    create_child_scope, create_effect, create_effect_in_scope, dispose_scope, flush, in_scope,
    on_cleanup, spawn_in_scope, throw_ui_error, use_shared_atom, use_shared_signal, Callback,
    ErrorBoundaryReset, ErrorContext, FlushMode, ReactiveRuntime, ScopeId, SharedAtom,
    SharedAtomBridge, SharedSignal, SuspenseContext, UiErrorReport,
};


#[test]
fn error_context_routes_to_nearest_non_tripped_boundary_and_resets() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        let outer_scope = create_child_scope(ScopeId::ROOT).expect("outer");
        let inner_scope = create_child_scope(outer_scope).expect("inner");
        let leaf_scope = create_child_scope(inner_scope).expect("leaf");

        let outer_ctx = ErrorContext::provide_in_scope(outer_scope);
        let inner_ctx = ErrorContext::provide_in_scope(inner_scope);

        let reset_events = Rc::new(Cell::new(0u32));
        let re_c = Rc::clone(&reset_events);
        let reset_cb = Callback::new_in_scope(inner_scope, move |count: u32| {
            re_c.set(count);
        });
        let reset = ErrorBoundaryReset::new(inner_ctx.clone(), Some(reset_cb));

        // First throw hits nearest non-tripped boundary (`inner_ctx`).
        in_scope(leaf_scope, || {
            throw_ui_error("first failure");
        });
        assert!(inner_ctx.is_tripped_untracked());
        assert!(!outer_ctx.is_tripped_untracked());

        let captured = inner_ctx.take_pending_error().expect("captured error");
        let report = UiErrorReport::from_captured(&captured, reset.reset_count());
        assert_eq!(report.message, "first failure");
        assert!(report.source_location.is_some());
        assert!(!report.is_panic);

        // Second throw while `inner_ctx` is ALREADY tripped bubbles past it to `outer_ctx`!
        let sibling_leaf = create_child_scope(inner_scope).expect("sibling");
        in_scope(sibling_leaf, || {
            throw_ui_error("fallback failure");
        });
        assert!(outer_ctx.is_tripped_untracked());
        let outer_err = outer_ctx.take_pending_error().expect("outer error");
        assert_eq!(outer_err.to_string(), "fallback failure");

        // Reset `inner_ctx`: clears tripped state and invokes `on_reset`.
        reset.reset();
        assert!(!inner_ctx.is_tripped_untracked());
        assert_eq!(reset.reset_count(), 1);
        assert_eq!(reset_events.get(), 1);
    });
}

#[test]
fn effect_and_task_panics_are_captured_by_error_context() {
    #[cfg(panic = "unwind")]
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let ctx = rt.run(|| {
            let boundary = create_child_scope(ScopeId::ROOT).expect("boundary");
            let child = create_child_scope(boundary).expect("child");
            let ctx = ErrorContext::provide_in_scope(boundary);

            let sibling_ran = Rc::new(Cell::new(false));
            let sib_c = Rc::clone(&sibling_ran);
            create_effect_in_scope(child, || {
                panic!("effect exploded");
            });
            create_effect_in_scope(child, move || {
                sib_c.set(true);
            });

            flush();
            assert!(ctx.is_tripped_untracked());
            assert!(
                !sibling_ran.get(),
                "faulted scope must skip remaining sibling effects in the same wave"
            );
            let err = ctx.take_pending_error().expect("panic captured");
            let report = UiErrorReport::from_captured(&err, 0);
            assert!(report.is_panic);
            assert!(report.message.contains("effect exploded"));

            ctx.clear_errors();
            let task_child = create_child_scope(boundary).expect("task child");
            spawn_in_scope(task_child, async {
                panic!("task exploded");
            });
            ctx
        });

        let waker = Waker::noop();
        let _ = rt.poll_work(waker);
        assert!(ctx.is_tripped_untracked());
        let err = ctx.take_pending_error().expect("task panic captured");
        assert!(err.is_panic());
    }
}

#[test]
fn suspense_context_supports_many_to_many_and_auto_resolves_on_sibling_error_unmount() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        // Two independent SuspenseBoundaries waiting on one shared fetch, PLUS a sibling that
        // unmounts due to an error — its RAII SuspendGuard drops automatically (zero deadlock!).
        let b1_scope = create_child_scope(ScopeId::ROOT).expect("b1");
        let b2_scope = create_child_scope(ScopeId::ROOT).expect("b2");

        let susp1 = SuspenseContext::new_in_scope(b1_scope);
        let susp2 = SuspenseContext::new_in_scope(b2_scope);

        let b1_states = Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
        let b2_states = Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));

        let s1_ref = susp1.clone();
        let st1 = Rc::clone(&b1_states);
        create_effect_in_scope(b1_scope, move || {
            st1.borrow_mut().push(s1_ref.is_suspended());
        });

        let s2_ref = susp2.clone();
        let st2 = Rc::clone(&b2_states);
        create_effect_in_scope(b2_scope, move || {
            st2.borrow_mut().push(s2_ref.is_suspended());
        });

        assert_eq!(*b1_states.borrow(), vec![false]);
        assert_eq!(*b2_states.borrow(), vec![false]);

        // Sibling scope inside b1 acquires a SuspendGuard owned by that descendant scope.
        let bad_sibling = create_child_scope(b1_scope).expect("bad sibling");
        let guard_b1_shared = susp1.suspend();
        let guard_b2_shared = susp2.suspend();
        in_scope(bad_sibling, || {
            let sibling_guard = susp1.suspend();
            on_cleanup(move || drop(sibling_guard));
        });

        assert_eq!(susp1.pending_count(), 2);
        assert_eq!(susp2.pending_count(), 1);
        assert_eq!(*b1_states.borrow(), vec![false, true]);
        assert_eq!(*b2_states.borrow(), vec![false, true]);

        // Shared fetch resolves for BOTH boundaries:
        guard_b1_shared.resolve();
        guard_b2_shared.resolve();
        assert_eq!(susp2.pending_count(), 0);
        assert_eq!(*b2_states.borrow(), vec![false, true, false]);
        // b1 still waits on `bad_sibling`.
        assert_eq!(susp1.pending_count(), 1);

        // `bad_sibling` unmounts due to an error boundary -> its SuspendGuard drops automatically!
        dispose_scope(bad_sibling);
        assert_eq!(susp1.pending_count(), 0);
        assert_eq!(*b1_states.borrow(), vec![false, true, false]);
    });
}

static GLOBAL_COUNTER: SharedAtom<u64> = SharedAtom::new(|| 10);

#[test]
fn shared_atom_and_shared_signal_cross_thread_wake_and_last_seen_gen_filtering() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let bridge = SharedAtomBridge::new(SurfaceId::new(1, 0));
    let sink_wakes = Arc::new(AtomicUsize::new(0));
    let sw_c = Arc::clone(&sink_wakes);
    bridge.set_wake_sink(Arc::new(move || {
        sw_c.fetch_add(1, Ordering::AcqRel);
    }));

    let owned_sig = SharedSignal::new(String::from("init"));
    let atom_effect_runs = Rc::new(Cell::new(0usize));
    let sig_effect_runs = Rc::new(Cell::new(0usize));
    let last_atom_val = Rc::new(Cell::new(0u64));
    let last_sig_val = Rc::new(std::cell::RefCell::new(String::new()));

    let sub_scope = rt.run(|| {
        bridge.install_in_scope(ScopeId::ROOT);
        let s = create_child_scope(ScopeId::ROOT).expect("sub scope");
        let a_runs = Rc::clone(&atom_effect_runs);
        let s_runs = Rc::clone(&sig_effect_runs);
        let l_atom = Rc::clone(&last_atom_val);
        let l_sig = Rc::clone(&last_sig_val);
        let owned_clone = owned_sig.clone();

        in_scope(s, || {
            let h_atom = use_shared_atom(&GLOBAL_COUNTER);
            let h_sig = use_shared_signal(&owned_clone);
            create_effect(move || {
                l_atom.set(h_atom.get());
                a_runs.set(a_runs.get() + 1);
            });
            create_effect(move || {
                *l_sig.borrow_mut() = h_sig.get();
                s_runs.set(s_runs.get() + 1);
            });
        });
        flush();
        s
    });

    assert_eq!(bridge.active_slot_count(), 2);
    assert_eq!(atom_effect_runs.get(), 1);
    assert_eq!(sig_effect_runs.get(), 1);

    // Mutate ONLY `owned_sig` from a background thread!
    let bg_sig = owned_sig.clone();
    std::thread::spawn(move || {
        bg_sig.set(String::from("from-bg-thread"));
    })
    .join()
    .expect("bg thread");

    assert!(sink_wakes.load(Ordering::Acquire) >= 1);
    assert!(bridge.has_dirty());

    // `poll_work` runs the registered drain hook (`bridge.sync_dirty()`), which filters by
    // `last_seen_gen` so ONLY `sig_effect` re-runs, NOT `atom_effect`!
    let waker = Waker::noop();
    assert!(rt.poll_work(waker));
    rt.flush();

    assert_eq!(atom_effect_runs.get(), 1, "last_seen_gen must filter unchanged atom");
    assert_eq!(sig_effect_runs.get(), 2);
    assert_eq!(*last_sig_val.borrow(), "from-bg-thread");

    // Mutate static `GLOBAL_COUNTER` from another thread.
    std::thread::spawn(|| {
        GLOBAL_COUNTER.set(777);
    })
    .join()
    .expect("bg atom thread");

    assert!(rt.poll_work(waker));
    rt.flush();
    assert_eq!(atom_effect_runs.get(), 2);
    assert_eq!(last_atom_val.get(), 777);
    assert_eq!(sig_effect_runs.get(), 2);

    // Clean tick returns false without notifying anything.
    assert!(!bridge.sync_dirty());

    // Disposing subscriber scope auto-unsubscribes both slots!
    rt.dispose_scope(sub_scope);
    assert_eq!(bridge.active_slot_count(), 0);
    assert_eq!(owned_sig.subscriber_count(), 0);
    bridge.clear_for_drop();
}
