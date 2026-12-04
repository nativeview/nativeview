//! Push-Pull Memo diamond glitches, EvalGuard recovery, two-wave flush & cycle detection,
//! zombie child effect prevention, FlushMode, debug untracked-read lint, and ReactiveStore.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{
    batch, create_child_scope, create_effect, create_effect_in_scope, dispose_scope, flush,
    throw_ui_error, untrack, with_component_mount, CopyProp, ErrorContext, FieldSignal,
    FlushMode, LocalSignal, Memo, MemoState, ReactiveError, ReactiveRuntime, ReactiveStore,
    ScopeId, Signal, Trigger, MAX_FLUSH_PASSES,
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

        // 2. Two-wave cycle detection (`MAX_FLUSH_PASSES = 16`).
        let ping = Signal::new(0u32);
        let cycle_scope = create_child_scope(ScopeId::ROOT).expect("cycle");
        create_effect_in_scope(cycle_scope, move || {
            let v = ping.get();
            ping.set(v + 1);
        });
        let cyc = flush();
        assert!(cyc.cycle_detected);
        assert_eq!(cyc.passes, MAX_FLUSH_PASSES);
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
            "newly created child effects must execute in current_wave, not burn MAX_FLUSH_PASSES"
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
