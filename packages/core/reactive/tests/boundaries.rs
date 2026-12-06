//! Boundary & cross-surface tests: ErrorContext (nearest non-tripped boundary, faulted flag,
//! UiErrorReport, ErrorBoundaryReset, effect/task panic capture), SuspenseContext (many-to-many
//! shared fetch + sibling error unmount without deadlock), and unified SharedAtom / SharedSignal.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Waker;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{
    Callback, ErrorBoundaryReset, ErrorContext, FlushMode, Memo, ReactiveRuntime, ScopeId,
    SharedAtom, SharedAtomBridge, SharedSignal, Signal, SlabConflictPolicy, SuspenseContext,
    UiErrorReport, create_child_scope, create_effect, create_effect_in_scope, dispose_scope, flush,
    in_scope, is_scope_faulted, on_cleanup, on_post_mount, spawn_in_scope, throw_ui_error,
    use_shared_atom, use_shared_signal,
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

    assert_eq!(
        atom_effect_runs.get(),
        1,
        "last_seen_gen must filter unchanged atom"
    );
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

#[test]
fn shared_atom_bridge_sequential_bg_writes_each_fire_ffi_wake_sink() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let bridge = SharedAtomBridge::new(SurfaceId::new(2, 0));
    let sink_wakes = Arc::new(AtomicUsize::new(0));
    let sw_c = Arc::clone(&sink_wakes);
    bridge.set_wake_sink(Arc::new(move || {
        sw_c.fetch_add(1, Ordering::AcqRel);
    }));

    let shared = SharedSignal::new(0u64);
    let observed = Rc::new(Cell::new(0u64));
    rt.run(|| {
        bridge.install_in_scope(ScopeId::ROOT);
        let h = use_shared_signal(&shared);
        let obs = Rc::clone(&observed);
        create_effect(move || {
            obs.set(h.get());
        });
        flush();
    });

    for round in 1..=5u64 {
        let s = shared.clone();
        std::thread::spawn(move || {
            s.set(round);
        })
        .join()
        .expect("bg write");

        assert_eq!(
            sink_wakes.load(Ordering::Acquire),
            round as usize,
            "WakeBridge::pending must re-arm on sync_dirty() so round {round} fires WakeCallback"
        );
        assert!(rt.run(|| bridge.sync_dirty()));
        rt.flush();
        assert_eq!(observed.get(), round);
    }

    bridge.clear_for_drop();
}

#[test]
fn owner_handle_write_does_not_latch_own_wake_bridge_and_wakes_siblings() {
    let rt_a = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let rt_b = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let bridge_a = SharedAtomBridge::new(SurfaceId::new(10, 0));
    let bridge_b = SharedAtomBridge::new(SurfaceId::new(11, 0));

    let wakes_a = Arc::new(AtomicUsize::new(0));
    let wakes_b = Arc::new(AtomicUsize::new(0));
    let wa = Arc::clone(&wakes_a);
    let wb = Arc::clone(&wakes_b);
    bridge_a.set_wake_sink(Arc::new(move || {
        wa.fetch_add(1, Ordering::AcqRel);
    }));
    bridge_b.set_wake_sink(Arc::new(move || {
        wb.fetch_add(1, Ordering::AcqRel);
    }));

    let shared = SharedSignal::new(1u64);
    let handle_a = rt_a.run(|| {
        bridge_a.install_in_scope(ScopeId::ROOT);
        use_shared_signal(&shared)
    });
    let _handle_b = rt_b.run(|| {
        bridge_b.install_in_scope(ScopeId::ROOT);
        use_shared_signal(&shared)
    });

    // Owner-thread handle write on surface A must wake sibling surface B without latching A's own WakeBridge.
    rt_a.run(|| {
        handle_a.with_mut(|v| *v = 42);
    });
    assert_eq!(wakes_a.load(Ordering::Acquire), 0);
    assert_eq!(wakes_b.load(Ordering::Acquire), 1);

    // Subsequent external write must wake surface A cleanly (not coalesced by a stale self-latch).
    shared.set(99);
    assert_eq!(wakes_a.load(Ordering::Acquire), 1);

    bridge_a.clear_for_drop();
    bridge_b.clear_for_drop();
}

#[test]
fn memo_panic_during_effect_deps_changed_is_routed_and_flush_completes() {
    #[cfg(panic = "unwind")]
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let snap = rt.dump_all_state();
        rt.stage_hot_reload(None, &snap, SlabConflictPolicy::PreferLocal)
            .expect("stage");

        let eow_ran = Rc::new(Cell::new(false));
        let eow_c = Rc::clone(&eow_ran);
        rt.set_end_of_wave_hook(Some(Rc::new(std::cell::RefCell::new(move || {
            eow_c.set(true);
        }))));

        let post_mount_ran = Rc::new(Cell::new(false));
        let sibling_runs = Rc::new(Cell::new(0usize));

        let (denom, ctx) = rt.run(|| {
            let boundary = create_child_scope(ScopeId::ROOT).expect("boundary");
            let child = create_child_scope(boundary).expect("child");
            let healthy = create_child_scope(ScopeId::ROOT).expect("healthy");
            let ctx = ErrorContext::provide_in_scope(boundary);

            let denom = Signal::new(2i32);
            let m = Memo::new_in_scope(child, move || {
                let d = denom.get();
                assert!(d != 0, "memo divide by zero");
                100 / d
            });
            create_effect_in_scope(child, move || {
                let _ = m.get();
            });

            let sr = Rc::clone(&sibling_runs);
            create_effect_in_scope(healthy, move || {
                let _ = denom.get();
                sr.set(sr.get() + 1);
            });

            flush();
            assert_eq!(sibling_runs.get(), 1);

            // Re-stage hot reload and schedule post-mount hook for the panicking wave.
            rt.stage_hot_reload(None, &snap, SlabConflictPolicy::PreferLocal)
                .expect("re-stage");
            eow_ran.set(false);
            let pm = Rc::clone(&post_mount_ran);
            in_scope(healthy, || {
                on_post_mount(move || pm.set(true));
            });

            (denom, ctx)
        });

        rt.run(|| {
            denom.set(0);
            flush();
        });

        assert!(
            ctx.is_tripped_untracked(),
            "ErrorContext must catch memo panic"
        );
        let err = ctx.take_pending_error().expect("captured memo panic");
        assert!(err.is_panic());
        assert!(err.to_string().contains("memo divide by zero"));
        assert_eq!(
            sibling_runs.get(),
            2,
            "healthy sibling effect must still run"
        );
        assert!(eow_ran.get(), "end_of_wave_hook must still run");
        assert!(post_mount_ran.get(), "post_mount_hooks must still run");
        assert!(
            !rt.with_state_slab(|s| s.has_pending_hot_reload()),
            "finish_frame_zero() must still run"
        );
    }
}

#[test]
fn parent_scope_fault_suppresses_descendants_and_boundary_stays_live_and_recovers() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let boundary_states = Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
    let child_effect_runs = Rc::new(Cell::new(0usize));
    let child_task_ran = Rc::new(Cell::new(false));

    let (boundary, parent, child, ctx, sig) = rt.run(|| {
        let boundary = create_child_scope(ScopeId::ROOT).expect("boundary");
        let parent = create_child_scope(boundary).expect("parent");
        let child = create_child_scope(parent).expect("child");
        let ctx = ErrorContext::provide_in_scope(boundary);
        let sig = Signal::new(0i32);

        let bs = Rc::clone(&boundary_states);
        let ctx_c = ctx.clone();
        create_effect_in_scope(boundary, move || {
            bs.borrow_mut().push(ctx_c.is_tripped());
        });

        let cr = Rc::clone(&child_effect_runs);
        create_effect_in_scope(child, move || {
            let _ = sig.get();
            cr.set(cr.get() + 1);
        });

        flush();
        assert_eq!(*boundary_states.borrow(), vec![false]);
        assert_eq!(child_effect_runs.get(), 1);

        // Fault `parent`: `child` must inherit faulted status, while `boundary` stays live!
        in_scope(parent, || throw_ui_error("parent boom"));
        assert!(is_scope_faulted(parent));
        assert!(is_scope_faulted(child));
        assert!(!is_scope_faulted(boundary));

        let tr = Rc::clone(&child_task_ran);
        spawn_in_scope(child, async move {
            tr.set(true);
        });
        sig.set(1);
        flush();
        (boundary, parent, child, ctx, sig)
    });

    let _ = rt.poll_work(Waker::noop());
    assert_eq!(
        child_effect_runs.get(),
        1,
        "child effect under faulted parent must be suppressed"
    );
    assert!(
        !child_task_ran.get(),
        "child task under faulted parent must be suppressed"
    );
    assert_eq!(
        *boundary_states.borrow(),
        vec![false, true],
        "boundary effect must stay live and observe tripped state"
    );

    // Clear errors -> subtree faults clear and recovery works!
    rt.run(|| {
        ctx.clear_errors();
        assert!(!is_scope_faulted(parent));
        assert!(!is_scope_faulted(child));
        assert!(!is_scope_faulted(boundary));
        sig.set(2);
        flush();
    });
    assert_eq!(*boundary_states.borrow(), vec![false, true, false]);
    assert_eq!(
        child_effect_runs.get(),
        2,
        "child effect must recover after clear_errors"
    );

    // Throwing directly inside `boundary` itself must NOT permanently fault `boundary`!
    rt.run(|| {
        in_scope(boundary, || throw_ui_error("direct boundary throw"));
        assert!(!is_scope_faulted(boundary));
        assert!(ctx.is_tripped_untracked());
        flush();
    });
    assert_eq!(*boundary_states.borrow(), vec![false, true, false, true]);
}

#[test]
fn suspense_pending_count_tracks_every_transition() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let susp = SuspenseContext::new();
        let suspended_log = Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
        let count_log = Rc::new(std::cell::RefCell::new(Vec::<usize>::new()));

        let sl = Rc::clone(&suspended_log);
        let s1 = susp.clone();
        create_effect(move || {
            sl.borrow_mut().push(s1.is_suspended());
        });

        let cl = Rc::clone(&count_log);
        let s2 = susp.clone();
        create_effect(move || {
            cl.borrow_mut().push(s2.pending_count());
        });

        let g1 = susp.suspend(); // 0 -> 1
        let g2 = susp.suspend(); // 1 -> 2
        g1.resolve(); // 2 -> 1
        g2.resolve(); // 1 -> 0

        assert_eq!(*suspended_log.borrow(), vec![false, true, false]);
        assert_eq!(*count_log.borrow(), vec![0, 1, 2, 1, 0]);
    });
}

static OWNER_WRITE_ATOM: SharedAtom<u64> = SharedAtom::new(|| 0);

#[test]
fn shared_handle_owner_writes_notify_once_and_recycle_trigger_slots() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let bridge = SharedAtomBridge::new(SurfaceId::new(3, 0));
    let owned = SharedSignal::new(0u64);
    let atom_runs = Rc::new(Cell::new(0usize));
    let sig_runs = Rc::new(Cell::new(0usize));

    let (h_atom, h_sig) = rt.run(|| {
        bridge.install_in_scope(ScopeId::ROOT);
        let ha = use_shared_atom(&OWNER_WRITE_ATOM);
        let hs = use_shared_signal(&owned);
        let ar = Rc::clone(&atom_runs);
        let sr = Rc::clone(&sig_runs);
        create_effect(move || {
            let _ = ha.get();
            ar.set(ar.get() + 1);
        });
        let hs_eff = hs.clone();
        create_effect(move || {
            let _ = hs_eff.get();
            sr.set(sr.get() + 1);
        });
        flush();
        (ha, hs)
    });
    assert_eq!((atom_runs.get(), sig_runs.get()), (1, 1));

    // Owner-thread set + with_mut followed by poll_work() + flush() must run effects strictly ONCE per write!
    rt.run(|| {
        h_atom.set(10);
        h_sig.set(20);
        flush();
    });
    assert_eq!((atom_runs.get(), sig_runs.get()), (2, 2));
    let _ = rt.poll_work(Waker::noop());
    rt.flush();
    assert_eq!(
        (atom_runs.get(), sig_runs.get()),
        (2, 2),
        "sync_dirty must not double-notify owner-thread writes"
    );

    rt.run(|| {
        h_atom.with_mut(|v| *v += 1);
        h_sig.with_mut(|v| *v += 1);
        flush();
    });
    assert_eq!((atom_runs.get(), sig_runs.get()), (3, 3));
    let _ = rt.poll_work(Waker::noop());
    rt.flush();
    assert_eq!((atom_runs.get(), sig_runs.get()), (3, 3));

    // Background write afterwards still wakes and runs once.
    let owned_bg = owned.clone();
    std::thread::spawn(move || {
        owned_bg.set(99);
    })
    .join()
    .expect("bg");
    let _ = rt.poll_work(Waker::noop());
    rt.flush();
    assert_eq!((atom_runs.get(), sig_runs.get()), (3, 4));

    // Repeated mount/unmount cycles must dispose TriggerSlots with zero leaks!
    let base_slots = rt.trigger_slot_count();
    let ephemeral = SharedSignal::new(0u32);
    rt.run(|| {
        for _ in 0..100 {
            let s = create_child_scope(ScopeId::ROOT).expect("child");
            in_scope(s, || {
                let _ = use_shared_signal(&ephemeral);
            });
            dispose_scope(s);
        }
    });
    assert!(
        rt.trigger_slot_count() <= base_slots + 1,
        "TriggerSlots must recycle on release_slot, got {} vs base {base_slots}",
        rt.trigger_slot_count()
    );

    rt.run(|| bridge.clear_for_drop());
    assert_eq!(rt.live_trigger_count(), 0);
}
