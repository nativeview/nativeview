//! Push-Pull Memo diamond glitches, EvalGuard recovery, two-wave flush & cycle detection,
//! zombie child effect prevention, FlushMode, debug untracked-read lint, and ReactiveStore.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{
    batch, create_child_scope, create_effect, create_effect_in_scope, create_effect_with_payload,
    create_effect_with_payload_in_scope, dispose_scope, dispose_scope_with_payload, flush,
    flush_with_payload, in_scope, is_scope_faulted, on_cleanup_in_scope, on_node_cleanup_in_scope,
    on_post_mount, set_scope_activity, throw_ui_error, untrack, with_component_mount, CopyProp,
    ErrorContext, FieldSignal, FlushMode, LocalSignal, Memo, MemoState, ReactiveError,
    ReactiveRuntime, ReactiveStore, ScopeActivity, ScopeId, Signal, Trigger, WriteSignal,
    MAX_FLUSH_ROUNDS,
};

#[test]
fn push_pull_diamond_has_zero_glitches_and_early_cutoff() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let a = Signal::new(1i32);
        let b_runs = Rc::new(Cell::new(0usize));
        let c_runs = Rc::new(Cell::new(0usize));
        let d_runs = Rc::new(Cell::new(0usize));
        let observed = Rc::new(RefCell::new(Vec::<(i32, i32)>::new()));

        let b_r = Rc::clone(&b_runs);
        let b = Memo::new(move || {
            b_r.set(b_r.get() + 1);
            a.get() * 2
        });

        let c_r = Rc::clone(&c_runs);
        let c = Memo::new(move || {
            c_r.set(c_r.get() + 1);
            a.get() * 10
        });

        // Early-cutoff parity memo: changes only when `a % 2` changes.
        let parity = Memo::new(move || a.get() % 2);
        let parity_effect_runs = Rc::new(Cell::new(0usize));
        let p_r = Rc::clone(&parity_effect_runs);
        create_effect(move || {
            let _ = parity.get();
            p_r.set(p_r.get() + 1);
        });

        let d_r = Rc::clone(&d_runs);
        let d = Memo::new(move || {
            d_r.set(d_r.get() + 1);
            (b.get(), c.get())
        });

        let obs = Rc::clone(&observed);
        create_effect(move || {
            obs.borrow_mut().push(d.get());
        });

        assert_eq!(*observed.borrow(), vec![(2, 10)]);
        assert_eq!(d_runs.get(), 1);
        assert_eq!(parity_effect_runs.get(), 1);

        // Updating `a` from 1 -> 3 keeps `a % 2 == 1` (parity effect MUST NOT re-run!).
        a.set(3);
        assert_eq!(*observed.borrow(), vec![(2, 10), (6, 30)]);
        assert_eq!(d_runs.get(), 2, "diamond leaf must recompute exactly once");
        assert_eq!(
            parity_effect_runs.get(),
            1,
            "early-cutoff memo must suppress downstream effect when output is equal"
        );

        // Updating `a` from 3 -> 4 flips parity.
        a.set(4);
        assert_eq!(*observed.borrow(), vec![(2, 10), (6, 30), (8, 40)]);
        assert_eq!(d_runs.get(), 3);
        assert_eq!(parity_effect_runs.get(), 2);
    });
}

#[test]
fn dynamic_dependency_switching_unsubscribes_inactive_branch() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let cond = Signal::new(true);
        let left = Signal::new(10i32);
        let right = Signal::new(20i32);
        let runs = Rc::new(Cell::new(0usize));
        let last = Rc::new(Cell::new(0i32));

        let r = Rc::clone(&runs);
        let l = Rc::clone(&last);
        create_effect(move || {
            r.set(r.get() + 1);
            let v = if cond.get() { left.get() } else { right.get() };
            l.set(v);
        });
        assert_eq!((runs.get(), last.get()), (1, 10));

        right.set(25);
        assert_eq!(runs.get(), 1, "inactive branch must not trigger effect");

        cond.set(false);
        assert_eq!((runs.get(), last.get()), (2, 25));

        left.set(999);
        assert_eq!(runs.get(), 2, "old branch must have been unsubscribed");

        right.set(30);
        assert_eq!((runs.get(), last.get()), (3, 30));
    });
}

#[test]
fn memo_eval_guard_recovers_from_panic_and_throw_without_poisoning() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        let input = Signal::new(0i32);
        let fail_mode = Signal::new(0u8); // 0 = ok, 1 = panic, 2 = throw_error

        let m = Memo::new(move || {
            let v = input.get();
            match fail_mode.get() {
                1 => panic!("memo boom"),
                2 => {
                    throw_ui_error("memo threw");
                    -1
                }
                _ => v * 3,
            }
        });

        assert_eq!(m.get(), 0);
        assert_eq!(m.state(), Some(MemoState::Clean));

        // Trigger panic inside memo -> EvalGuard must reset `Evaluating -> Dirty` and preserve deps!
        #[cfg(panic = "unwind")]
        {
            fail_mode.set(1);
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.get()));
            assert!(caught.is_err());
            assert_eq!(
                m.state(),
                Some(MemoState::Dirty),
                "EvalGuard must reset Evaluating -> Dirty on panic"
            );

            // Fix fail_mode and verify memo recovers cleanly!
            fail_mode.set(0);
            input.set(7);
            assert_eq!(m.get(), 21);
            assert_eq!(m.state(), Some(MemoState::Clean));
        }

        // Trigger non-unwinding `throw_ui_error` inside child scope memo!
        let child = create_child_scope(ScopeId::ROOT).expect("child");
        let _ctx = ErrorContext::provide_in_scope(ScopeId::ROOT);
        let m2 = Memo::new_in_scope(child, move || {
            let v = input.get();
            if v < 0 {
                throw_ui_error("negative");
            }
            v + 1
        });
        assert_eq!(m2.get(), 8);
        input.set(-5);
        assert!(m2.try_read().is_err());
        assert_eq!(
            m2.state(),
            Some(MemoState::Dirty),
            "EvalGuard must reset Evaluating -> Dirty when scope faults"
        );
    });
}

#[test]
fn cyclic_memo_returns_cycle_detected_error() {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let slot = nativeview_reactive::StoredValue::new(Option::<Memo<i32>>::None);
        let m = Memo::new(move || {
            let me = slot.get().expect("memo stored");
            match me.try_read() {
                Ok(v) => v + 1,
                Err(ReactiveError::CycleDetected) => -999,
                Err(_) => -1,
            }
        });
        slot.set(Some(m));
        assert_eq!(m.get(), -999);
    });
}

#[test]
fn two_wave_flush_detects_cycles_and_prevents_zombie_child_effects() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        // 1. Zombie child effect prevention: parent disposes child scope when `show` flips false.
        let show = Signal::new(true);
        let data = Signal::new(1i32);
        let child_runs = Rc::new(Cell::new(0usize));
        let child_scope_slot = Rc::new(Cell::new(Option::<ScopeId>::None));

        let c_runs = Rc::clone(&child_runs);
        let c_scope = Rc::clone(&child_scope_slot);
        create_effect(move || {
            if show.get() {
                if c_scope.get().is_none() {
                    let s = create_child_scope(ScopeId::ROOT).expect("child");
                    c_scope.set(Some(s));
                    let r = Rc::clone(&c_runs);
                    create_effect_in_scope(s, move || {
                        let _ = data.get();
                        r.set(r.get() + 1);
                    });
                }
            } else if let Some(s) = c_scope.take() {
                dispose_scope(s);
            }
        });

        let res = flush();
        assert!(!res.cycle_detected);
        assert_eq!(child_runs.get(), 1);

        // Mutate BOTH `show = false` and `data = 2` in the same frame!
        // Because parent scope depth < child scope depth, parent runs FIRST, disposes child,
        // and child effect MUST NOT run as a zombie!
        show.set(false);
        data.set(2);
        let res2 = flush();
        assert!(!res2.cycle_detected);
        assert_eq!(child_runs.get(), 1, "zombie child effect must never run");

        // 2. Two-wave cycle detection (`MAX_FLUSH_ROUNDS = 16`).
        let ping = Signal::new(0u32);
        let cycle_scope = create_child_scope(ScopeId::ROOT).expect("cycle");
        create_effect_in_scope(cycle_scope, move || {
            let v = ping.get();
            ping.set(v + 1);
        });
        let cyc = flush();
        assert!(cyc.cycle_detected);
        assert_eq!(cyc.effects_run, MAX_FLUSH_ROUNDS);
        dispose_scope(cycle_scope);
    });
}

#[test]
fn deep_newly_created_effects_drain_in_single_current_wave() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let mounted = Rc::new(Cell::new(0usize));
    let m_c = Rc::clone(&mounted);

    fn mount_level(parent: ScopeId, remaining: usize, mounted: Rc<Cell<usize>>) {
        create_effect_in_scope(parent, move || {
            mounted.set(mounted.get() + 1);
            if remaining > 0 {
                let next = create_child_scope(parent).expect("child");
                mount_level(next, remaining - 1, Rc::clone(&mounted));
            }
        });
    }

    rt.run(|| {
        mount_level(ScopeId::ROOT, 24, m_c);
        let res = flush();
        assert!(!res.cycle_detected);
        assert_eq!(mounted.get(), 25);
        assert_eq!(
            res.passes, 1,
            "newly created child effects must execute in current_wave, not in waves of their own"
        );
    });
}

#[test]
fn batch_coalesces_writes_and_skips_auto_flush_on_unwind() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let a = Signal::new(1i32);
        let b = Signal::new(2i32);
        let runs = Rc::new(Cell::new(0usize));
        let r = Rc::clone(&runs);
        create_effect(move || {
            let _ = a.get() + b.get();
            r.set(r.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        batch(|| {
            a.set(10);
            b.set(20);
            assert_eq!(runs.get(), 1, "batch must defer auto flush until exit");
        });
        assert_eq!(runs.get(), 2, "batch must flush once on normal exit");

        #[cfg(panic = "unwind")]
        {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                batch(|| {
                    a.set(99);
                    panic!("abort batch");
                });
            }));
            assert_eq!(
                runs.get(),
                2,
                "BatchGuard must skip auto-flush when unwinding"
            );
        }
    });
}

#[test]
fn debug_untracked_read_lint_fires_during_component_mount() {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let sig = Signal::new(123i32);
        with_component_mount(|| {
            let _ = sig.get();
            let _ = untrack(|| sig.get());
        });
    });
    let warnings = rt.take_untracked_read_warnings();
    #[cfg(debug_assertions)]
    {
        assert_eq!(
            warnings.len(),
            1,
            "expected exactly 1 untracked-read warning (untrack must silence the second read)"
        );
        assert!(warnings[0].file.ends_with("reactivity.rs"));
    }
    #[cfg(not(debug_assertions))]
    {
        assert!(warnings.is_empty());
    }
}

struct DemoStore {
    scope: ScopeId,
    data: LocalSignal<(i32, String)>,
    trig_count: Trigger,
    trig_title: Trigger,
}

impl ReactiveStore for DemoStore {
    fn store_scope(&self) -> ScopeId {
        self.scope
    }
}

#[test]
fn reactive_store_field_signals_select_eq_and_display_work() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let store = DemoStore {
            scope: ScopeId::ROOT,
            data: LocalSignal::new((1, String::from("alpha"))),
            trig_count: Trigger::new(),
            trig_title: Trigger::new(),
        };
        assert_eq!(store.store_scope(), ScopeId::ROOT);

        let count_field = FieldSignal::project_local(store.data, store.trig_count, |s| &s.0);
        let title_field = FieldSignal::project_local(store.data, store.trig_title, |s| &s.1);

        let count_runs = Rc::new(Cell::new(0usize));
        let title_runs = Rc::new(Cell::new(0usize));
        let cr = Rc::clone(&count_runs);
        let tr = Rc::clone(&title_runs);
        create_effect(move || {
            let _ = count_field.get();
            cr.set(cr.get() + 1);
        });
        create_effect(move || {
            let _ = title_field.with(String::len);
            tr.set(tr.get() + 1);
        });
        assert_eq!((count_runs.get(), title_runs.get()), (1, 1));

        // Mutate only `count` via its trigger: `title` observer must NOT run!
        store.data.with_mut(|d| d.0 = 42);
        store.trig_count.notify();
        assert_eq!((count_runs.get(), title_runs.get()), (2, 1));

        // Verify ReadSignal::select_eq + fmt::Display across all reactive read handles!
        let flat = Signal::new(7i32);
        let rs_flat = flat.read_only();
        let rs_field = title_field.read_only();
        let selected = rs_flat.select_eq(|v| *v > 5);
        let cp = CopyProp::from_memo(selected);
        let loc = LocalSignal::new(99u32);

        assert_eq!(format!("{flat}"), "7");
        assert_eq!(format!("{rs_flat}"), "7");
        assert_eq!(format!("{rs_field}"), "alpha");
        assert_eq!(format!("{title_field}"), "alpha");
        assert_eq!(format!("{selected}"), "true");
        assert_eq!(format!("{cp}"), "true");
        assert_eq!(format!("{loc}"), "99");
    });
}

#[test]
fn memo_chain_requeues_downstream_effect_after_panic_and_cycle_abort() {
    #[cfg(panic = "unwind")]
    {
        // (a) Recovery of S -> M1 -> M2 -> E after M1 panics and S is later updated to a valid value.
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        rt.run(|| {
            let boundary = create_child_scope(ScopeId::ROOT).expect("boundary");
            let child = create_child_scope(boundary).expect("child");
            let ctx = ErrorContext::provide_in_scope(boundary);

            let s = Signal::new(2i32);
            let m1 = Memo::new_in_scope(child, move || {
                let v = s.get();
                assert!(v != 0, "m1 zero");
                10 / v
            });
            let m2 = Memo::new_in_scope(child, move || m1.get() + 1);
            let observed = Rc::new(Cell::new(0i32));
            let obs = Rc::clone(&observed);
            create_effect_in_scope(child, move || {
                obs.set(m2.get());
            });

            flush();
            assert_eq!(observed.get(), 6);

            // Trigger panic in M1: M1 stays Dirty, M2 stays Check, E is skipped.
            s.set(0);
            flush();
            assert!(ctx.is_tripped_untracked());
            assert_eq!(m1.state(), Some(MemoState::Dirty));
            assert_eq!(m2.state(), Some(MemoState::Check));

            // Clear boundary errors and fix S -> push_dirty_from_dep MUST traverse already-Check M2 and re-queue E!
            ctx.clear_errors();
            s.set(5);
            flush();
            assert_eq!(observed.get(), 3, "S -> M1 -> M2 -> E must recover after M1 panic");
        });
    }

    // (b) Recovery after an effect was stopped in a loop.
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt2.run(|| {
        let s = Signal::new(1i32);
        let m1 = Memo::new(move || s.get() * 2);
        let m2 = Memo::new(move || m1.get() + 10);
        let observed = Rc::new(Cell::new(0i32));
        let obs = Rc::clone(&observed);
        create_effect(move || {
            obs.set(m2.get());
        });
        flush();
        assert_eq!(observed.get(), 12);

        let cycle_scope = create_child_scope(ScopeId::ROOT).expect("cycle");
        let ping = Signal::new_in_scope(cycle_scope, 0u32);
        create_effect_in_scope(cycle_scope, move || {
            let p = ping.get();
            ping.set(p + 1);
            if p == (MAX_FLUSH_ROUNDS as u32) - 1 {
                s.set(3);
            }
        });
        let cyc = flush();
        assert!(cyc.cycle_detected);
        assert_eq!(observed.get(), 16, "what the loop did not touch went on");
        dispose_scope(cycle_scope);

        s.set(7);
        let res = flush();
        assert!(!res.cycle_detected);
        assert_eq!(observed.get(), 24);
    });
}

#[test]
fn auto_flush_inside_component_mount_keeps_frame_zero_and_post_mount_hooks_flush_and_route_panics() {
    let rt_src = ReactiveRuntime::new();
    let snap = rt_src.run(|| {
        let a = Signal::persisted("a", 0i32);
        let b = Signal::persisted("b", 0i32);
        a.set(111);
        b.set(222);
        rt_src.dump_all_state()
    });

    // 1. FlushMode::Auto inside `with_component_mount` must NOT prematurely call `finish_frame_zero()`.
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.load_state_snapshot(&snap).expect("load");
    rt.run(|| {
        with_component_mount(|| {
            let a = Signal::persisted("a", 0i32);
            // Creating an effect in FlushMode::Auto triggers an immediate flush!
            create_effect(move || {
                let _ = a.get();
            });
            // Signal `b` created AFTER that auto-flush MUST still hydrate from snapshot!
            let b = Signal::persisted("b", 0i32);
            assert_eq!(a.get(), 111);
            assert_eq!(b.get(), 222);
        });
        flush();
    });

    // 2. Post-mount hooks that queue effects must be flushed in the same `flush()`, and panics routed!
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt2.run(|| {
        let sig = Signal::new(0i32);
        let seen = Rc::new(Cell::new(0i32));
        let seen_c = Rc::clone(&seen);
        create_effect(move || {
            seen_c.set(sig.get());
        });
        on_post_mount(move || {
            sig.set(55);
        });
        flush();
        assert_eq!(
            seen.get(),
            55,
            "effects queued by on_post_mount must flush before flush() returns"
        );

        #[cfg(panic = "unwind")]
        {
            let boundary = create_child_scope(ScopeId::ROOT).expect("boundary");
            let child = create_child_scope(boundary).expect("child");
            let ctx = ErrorContext::provide_in_scope(boundary);
            in_scope(child, || {
                on_post_mount(|| panic!("post mount boom"));
            });
            flush();
            assert!(ctx.is_tripped_untracked());
            let err = ctx.take_pending_error().expect("routed post_mount panic");
            assert!(err.to_string().contains("post mount boom"));
        }
    });
}

#[test]
fn m2_api_readiness_new_flat_read_only_write_signal_and_flush_with_payload() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);

    // 1. Signal::new_flat(42i32).read_only().get() must NOT return TypeMismatch!
    rt.run(|| {
        let flat = Signal::new_flat(42i32);
        assert_eq!(flat.read_only().get(), 42);
        assert_eq!(CopyProp::from_read_signal(flat.read_only()).get(), 42);

        // WriteSignal::from + update + try_write for both flat Signal and LocalSignal.
        let ws_flat: WriteSignal<i32> = WriteSignal::from(flat);
        ws_flat.update(|v| *v += 8);
        assert_eq!(flat.get(), 50);
        let prev = ws_flat.try_write(|v| {
            let p = *v;
            *v *= 2;
            p
        });
        assert_eq!(prev, Ok(50));
        assert_eq!(flat.get(), 100);

        let local = LocalSignal::new(String::from("hi"));
        let ws_local: WriteSignal<String> = WriteSignal::from(local);
        ws_local.update(|s| s.push('!'));
        assert_eq!(local.get(), "hi!");
        assert_eq!(ws_local.try_write(|s| s.len()), Ok(3));
    });

    // 2. on_cleanup_in_scope, on_node_cleanup_in_scope, is_scope_faulted, and flush_with_payload.
    struct MockTx {
        ops: Vec<String>,
    }

    let mut tx = MockTx { ops: Vec::new() };
    let (sig, child_holder) = rt.run(|| {
        let sig = Signal::new(1i32);
        let child_holder = Rc::new(Cell::new(Option::<ScopeId>::None));
        let ch = Rc::clone(&child_holder);
        let mut run_count = 0usize;

        create_effect_with_payload(move |payload| {
            run_count += 1;
            let val = sig.get();
            if let Some(old_child) = ch.take() {
                dispose_scope_with_payload(old_child, payload);
            }
            if let Some(t) = payload.downcast_mut::<MockTx>() {
                t.ops.push(format!("effect#{run_count}:{val}"));
            }
            let next_child = create_child_scope(ScopeId::ROOT).expect("child");
            assert!(!is_scope_faulted(next_child));
            on_cleanup_in_scope(next_child, || {});
            on_node_cleanup_in_scope(next_child, next_child, move |p, disposing| {
                if let Some(t) = p.downcast_mut::<MockTx>() {
                    t.ops.push(format!("node_cleanup:{val}:disposing={disposing}"));
                }
            });
            ch.set(Some(next_child));
        });

        let extra_scope = create_child_scope(ScopeId::ROOT).expect("extra");
        create_effect_with_payload_in_scope(extra_scope, |payload| {
            if let Some(t) = payload.downcast_mut::<MockTx>() {
                t.ops.push(String::from("extra"));
            }
        });

        (sig, child_holder)
    });

    rt.flush_with_payload(&mut tx);
    assert_eq!(tx.ops, vec!["effect#1:1", "extra"]);

    rt.run(|| sig.set(2));
    rt.flush_with_payload(&mut tx);
    assert_eq!(
        tx.ops,
        vec![
            "effect#1:1",
            "extra",
            "node_cleanup:1:disposing=true",
            "effect#2:2"
        ]
    );
    assert!(child_holder.get().is_some());
}

#[test]
fn flush_without_payload_defers_payload_effects_until_flush_with_payload() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    struct Tx(Vec<i32>);
    let plain_runs = Rc::new(RefCell::new(Vec::<i32>::new()));
    let plain_log = Rc::clone(&plain_runs);

    let sig = rt.run(|| {
        let sig = Signal::new(1i32);
        create_effect(move || {
            plain_log.borrow_mut().push(sig.get());
        });
        create_effect_with_payload(move |payload| {
            let val = sig.get();
            if let Some(tx) = payload.downcast_mut::<Tx>() {
                tx.0.push(val);
            }
        });
        sig
    });

    // Payload-less flush runs plain effects while keeping payload effects queued.
    rt.flush();
    assert_eq!(*plain_runs.borrow(), vec![1]);

    let mut tx = Tx(Vec::new());
    rt.flush_with_payload(&mut tx);
    assert_eq!(tx.0, vec![1]);

    // Signal update followed by plain flush must still deliver the latest value to payload effects.
    rt.run(|| sig.set(2));
    rt.flush();
    assert_eq!(*plain_runs.borrow(), vec![1, 2]);
    assert_eq!(tx.0, vec![1]);

    rt.flush_with_payload(&mut tx);
    assert_eq!(tx.0, vec![1, 2]);
}

#[test]
fn deferred_payload_guard_unwind_preserves_recycled_effect_slot_queued_flag() {
    #[cfg(panic = "unwind")]
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let log = Rc::new(RefCell::new(Vec::<(usize, i32)>::new()));
        let wave = Rc::new(Cell::new(0usize));
        let (s1, s2, sig) = rt.run(|| {
            let s1 = create_child_scope(ScopeId::ROOT).expect("s1");
            let s2 = create_child_scope(ScopeId::ROOT).expect("s2");
            let sig = Signal::new(0i32);
            // Slot 0 (gen 1): deferred payload effect in `s1`, popped before `s2` plain effect.
            create_effect_with_payload_in_scope(s1, |_| {});
            // Slot 1: plain effect so wave 1 processes work and invokes `end_of_wave_hook`.
            create_effect_in_scope(s2, || {});
            (s1, s2, sig)
        });

        let log_e2 = Rc::clone(&log);
        let wave_e2 = Rc::clone(&wave);
        rt.set_end_of_wave_hook(Some(Rc::new(RefCell::new(move || {
            // Recycle slot 0 (gen 2) into a live queued effect, then unwind through
            // `DeferredPayloadEffectsGuard::drop`.
            dispose_scope(s1);
            let log_inner = Rc::clone(&log_e2);
            let wave_inner = Rc::clone(&wave_e2);
            create_effect_in_scope(s2, move || {
                let v = sig.get();
                log_inner.borrow_mut().push((wave_inner.get(), v));
                if v == 0 {
                    sig.set(1);
                }
            });
            panic!("unwind with recycled slot");
        }))));

        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
        assert!(caught.is_err());

        let wave_eow = Rc::clone(&wave);
        rt.set_end_of_wave_hook(Some(Rc::new(RefCell::new(move || {
            wave_eow.set(wave_eow.get() + 1);
        }))));

        // If `DeferredPayloadEffectsGuard::drop` wrongly cleared `queued = false` on recycled
        // slot 0 (gen 2), `activate_scope` re-pushes a duplicate copy into `current_wave`, causing
        // E2 to execute twice in wave 0 (`[(0, 0), (0, 1)]`) instead of across two waves.
        rt.run(|| {
            set_scope_activity(s2, ScopeActivity::Suspended);
            set_scope_activity(s2, ScopeActivity::Active);
        });
        let res = rt.flush();
        assert_eq!(
            *log.borrow(),
            vec![(0, 0), (1, 1)],
            "recycled slot must stay queued and run across two distinct waves"
        );
        assert_eq!((res.passes, res.effects_run), (2, 2));
    }
}

#[test]
fn deferred_payload_guard_does_not_requeue_suspended_scope_effect() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    struct Tx(Vec<i32>);

    let (child, sig) = rt.run(|| {
        let child = create_child_scope(ScopeId::ROOT).expect("child");
        let sibling = create_child_scope(ScopeId::ROOT).expect("sibling");
        let sig = Signal::new(1i32);
        // Same depth as `sibling`, earlier `creation_order` -> deferred before `sibling` runs.
        create_effect_with_payload_in_scope(child, move |payload| {
            let v = sig.get();
            if let Some(tx) = payload.downcast_mut::<Tx>() {
                tx.0.push(v);
            }
        });
        create_effect_in_scope(sibling, move || {
            set_scope_activity(child, ScopeActivity::Suspended);
        });
        (child, sig)
    });

    rt.flush();
    assert!(
        !rt.has_dirty_work(),
        "suspended deferred payload effect must not remain queued in current_wave"
    );

    let mut tx = Tx(Vec::new());
    rt.flush_with_payload(&mut tx);
    assert!(tx.0.is_empty(), "suspended scope effect must not run");

    rt.run(|| {
        sig.set(2);
        set_scope_activity(child, ScopeActivity::Active);
    });
    assert!(rt.has_dirty_work(), "reactivating must re-enqueue dirty effect");
    rt.flush_with_payload(&mut tx);
    assert_eq!(tx.0, vec![2]);
}

#[test]
fn post_mount_hook_calling_flush_with_payload_runs_deferred_payload_effects() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    struct Tx(Vec<i32>);
    let observed = Rc::new(RefCell::new(Vec::<i32>::new()));
    let obs = Rc::clone(&observed);

    rt.run(|| {
        let sig = Signal::new(7i32);
        create_effect_with_payload(move |payload| {
            let v = sig.get();
            if let Some(tx) = payload.downcast_mut::<Tx>() {
                tx.0.push(v);
            }
        });
        on_post_mount(move || {
            let mut inner_tx = Tx(Vec::new());
            flush_with_payload(&mut inner_tx);
            obs.borrow_mut().extend(inner_tx.0);
        });
    });

    rt.flush();
    assert_eq!(
        *observed.borrow(),
        vec![7],
        "on_post_mount calling flush_with_payload must execute deferred payload effects"
    );
    assert!(!rt.has_dirty_work());
}

#[test]
fn flush_without_payload_reports_zero_passes_when_only_payload_effects_deferred() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    struct Tx(Vec<i32>);
    let eow_calls = Rc::new(Cell::new(0usize));
    let eow_c = Rc::clone(&eow_calls);
    rt.set_end_of_wave_hook(Some(Rc::new(RefCell::new(move || {
        eow_c.set(eow_c.get() + 1);
    }))));

    rt.run(|| {
        let sig = Signal::new(42i32);
        create_effect_with_payload(move |payload| {
            let v = sig.get();
            if let Some(tx) = payload.downcast_mut::<Tx>() {
                tx.0.push(v);
            }
        });
    });

    let res = rt.flush();
    assert_eq!(res.passes, 0);
    assert_eq!(res.effects_run, 0);
    assert_eq!(eow_calls.get(), 0);
    assert!(rt.has_dirty_work());

    let mut tx = Tx(Vec::new());
    let res2 = rt.flush_with_payload(&mut tx);
    assert_eq!(res2.passes, 1);
    assert_eq!(res2.effects_run, 1);
    assert_eq!(eow_calls.get(), 1);
    assert_eq!(tx.0, vec![42]);
}
