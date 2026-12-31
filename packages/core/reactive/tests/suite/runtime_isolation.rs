//! R4 cross-runtime isolation proofs across all public reactive handle types in both debug and
//! release builds (same-thread nested/sequential runtimes, cross-thread sends, and snapshots).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect, dispose_scope, flush, in_scope, is_scope_alive,
    on_post_mount, provide_context_in_scope, register_drain_hook, scope_fault_epoch, spawn,
    throw_ui_error, ui_error, Callback, CapturedError, CopyProp, ErrorContext, FieldSignal,
    FlushMode, LocalSignal, Memo, ReactiveError, ReactiveRuntime, ReadSignal, ScopeId, Signal,
    StoredValue, Trigger, MAX_FLUSH_ROUNDS,
};

#[test]
fn flat_local_stored_split_memo_and_erased_handles_cannot_cross_talk_between_runtimes() {
    let a = ReactiveRuntime::new_auto();
    let b = ReactiveRuntime::new_auto();

    let (sig_a, str_a, vec_a, loc_a, sv_a, memo_a, field_a, trig_a, cb_a, cp_a, scope_a, task_a, eff_a, hook_a) =
        a.run(|| {
            let sig = Signal::new(11i32);
            let s = Signal::new(String::from("alpha"));
            let v = Signal::new(vec![1u32, 2]);
            let loc = LocalSignal::new(1i32);
            let sv = StoredValue::new(100i32);
            let memo = Memo::new(move || sig.get() * 10);
            assert_eq!(memo.get(), 110);
            let trig = Trigger::new_detached();
            let field = FieldSignal::project_local(loc, trig, |x| x);
            let cb = Callback::new(|n: i32| n + 1);
            let cp = CopyProp::from_derived(move || sig.get() + 5);
            let scope = create_child_scope(ScopeId::ROOT).expect("child scope in a");
            let task = spawn(std::future::pending::<()>()).expect("task in a");
            let eff = create_effect(|| {});
            let hook = register_drain_hook(ScopeId::ROOT, || {}).expect("drain hook in a");
            (sig, s, v, loc, sv, memo, field, trig, cb, cp, scope, task, eff, hook)
        });

    let (read_a, write_a) = sig_a.split();
    let cp_flat_a = CopyProp::from_signal(sig_a);
    let cp_local_a = CopyProp::from_local(loc_a);
    let cp_memo_a = CopyProp::from_memo(memo_a);
    let read_memo_a = memo_a.read_only();
    let read_field_a = field_a.read_only();

    // Outside any runtime -> NoCurrentRuntime.
    assert_eq!(sig_a.try_read(), Err(ReactiveError::NoCurrentRuntime));
    assert_eq!(loc_a.try_with(|v| *v), Err(ReactiveError::NoCurrentRuntime));

    b.run(|| {
        // In empty runtime B -> WrongRuntime (not Disposed!).
        assert_eq!(sig_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_set(99), Err(ReactiveError::WrongRuntime));
        assert!(!sig_a.is_alive());

        // Allocate matching slot indices `0@1` in runtime B.
        let sig_b = Signal::new(22i32);
        let str_b = Signal::new(String::from("beta"));
        let vec_b = Signal::new(vec![9u32]);
        let loc_b = LocalSignal::new(2i32);
        let sv_b = StoredValue::new(200i32);
        let memo_b = Memo::new(move || sig_b.get() * 10);
        assert_eq!(memo_b.get(), 220);
        let trig_b = Trigger::new_detached();
        let trig_b_hits = Rc::new(Cell::new(0u32));
        let hits_c = Rc::clone(&trig_b_hits);
        create_effect(move || {
            trig_b.track();
            hits_c.set(hits_c.get() + 1);
        });
        assert_eq!(trig_b_hits.get(), 1);
        let field_b = FieldSignal::project_local(loc_b, trig_b, |x| x);
        let cb_b = Callback::new(|n: i32| n + 100);
        let cp_b = CopyProp::from_derived(move || sig_b.get() + 5);
        let scope_b = create_child_scope(ScopeId::ROOT).expect("child scope in b");
        let task_b = spawn(std::future::pending::<()>()).expect("task in b");
        let eff_b = create_effect(|| {});
        let hook_b = register_drain_hook(ScopeId::ROOT, || {}).expect("drain hook in b");
        let (read_b, write_b) = sig_b.split();

        // Comparison & Hash: handles from different runtimes NEVER compare equal.
        assert_ne!(sig_a, sig_b);
        assert_ne!(loc_a, loc_b);
        assert_ne!(sv_a, sv_b);
        assert_ne!(read_a, read_b);
        assert_ne!(write_a, write_b);
        assert_ne!(memo_a, memo_b);
        assert_ne!(field_a, field_b);
        assert_ne!(trig_a, trig_b);
        assert_ne!(cb_a, cb_b);
        assert_ne!(cp_a, cp_b);
        assert_ne!(scope_a, scope_b);
        assert_ne!(task_a, task_b);
        assert_ne!(task_a.id(), task_b.id());
        assert_ne!(eff_a, eff_b);
        assert_ne!(hook_a, hook_b);

        let mut set = HashSet::new();
        set.insert(sig_a);
        set.insert(sig_b);
        assert_eq!(set.len(), 2);

        // Flat Signal: foreign reads/writes rejected, B's value untouched.
        assert!(!sig_a.is_alive());
        assert_eq!(sig_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_peek(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_with_view(|v| v), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_peek_view(|v| v), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_set(99), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_write(|v| *v = 99), Err(ReactiveError::WrongRuntime));
        sig_a.set(99);
        assert!(!sig_a.set_if_changed(99));
        assert_eq!(sig_b.get(), 22);

        // String & Vec collection helpers on foreign Signal.
        assert!(!str_a.set_str("pwned"));
        assert!(!str_a.push_str("!"));
        assert!(!str_a.clear());
        str_b.with_view(|s| assert_eq!(s, "beta"));
        vec_a.push(999);
        assert_eq!(vec_a.pop(), None);
        assert!(!vec_a.set_at(0, 999));
        assert!(!vec_a.clear());
        assert_eq!(vec_b.get(), vec![9u32]);

        // Split ReadSignal / WriteSignal.
        assert!(!read_a.is_alive());
        assert!(!write_a.is_alive());
        assert_eq!(read_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(write_a.try_set(77), Err(ReactiveError::WrongRuntime));
        assert_eq!(write_a.try_write(|v| *v = 77), Err(ReactiveError::WrongRuntime));
        write_a.set(77);
        assert_eq!(sig_b.get(), 22);

        // LocalSignal & StoredValue.
        assert!(!loc_a.is_alive());
        assert_eq!(loc_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(loc_a.try_set(44), Err(ReactiveError::WrongRuntime));
        assert_eq!(loc_a.try_write(|v| *v = 44), Err(ReactiveError::WrongRuntime));
        loc_a.set(44);
        assert_eq!(loc_b.get(), 2);

        assert!(!sv_a.is_alive());
        assert_eq!(sv_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(sv_a.try_set(999), Err(ReactiveError::WrongRuntime));
        sv_a.set(999);
        assert_eq!(sv_b.get(), 200);

        // Memo, FieldSignal, CopyProp, Callback.
        assert!(!memo_a.is_alive());
        assert_eq!(memo_a.state(), None);
        assert_eq!(memo_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(read_memo_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(memo_b.get(), 220);

        assert!(!field_a.is_alive());
        assert_eq!(field_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(read_field_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(field_b.get(), 2);

        assert_eq!(cp_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_flat_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_local_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_memo_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_b.get(), 27);

        assert!(!cb_a.is_alive());
        assert_eq!(cb_a.try_call(5), None);
        assert_eq!(cb_b.call(5), 105);

        // Trigger: fallible APIs reject in both debug and release; fire-and-forget no-ops in release.
        assert!(!trig_a.is_alive());
        assert_eq!(trig_a.try_track(), Err(ReactiveError::WrongRuntime));
        assert_eq!(trig_a.try_notify(), Err(ReactiveError::WrongRuntime));
        assert_eq!(trig_a.try_dispose(), Err(ReactiveError::WrongRuntime));
        #[cfg(not(debug_assertions))]
        {
            trig_a.track();
            trig_a.notify();
            trig_a.dispose();
        }
        assert!(trig_b.is_alive());
        assert_eq!(trig_b_hits.get(), 1);
        trig_b.dispose();

        // ScopeId & Task: foreign dispose/cancel never harms runtime B's matching slots.
        assert!(!is_scope_alive(scope_a));
        assert_eq!(create_child_scope(scope_a), None);
        provide_context_in_scope(scope_a, 9999u64);
        dispose_scope(scope_a);
        assert!(is_scope_alive(scope_b));

        assert!(!task_a.is_alive());
        task_a.cancel();
        assert!(task_b.is_alive());

        // Re-entering runtime A nested inside B still reads and updates A's original state.
        a.run(|| {
            assert!(sig_a.is_alive());
            assert_eq!(sig_a.get(), 11);
            assert_eq!(loc_a.get(), 1);
            assert_eq!(sv_a.get(), 100);
            assert_eq!(memo_a.get(), 110);
            assert_eq!(read_a.get(), 11);
            assert_eq!(cp_a.get(), 16);
            assert_eq!(cb_a.call(5), 6);
            assert!(is_scope_alive(scope_a));
            assert!(task_a.is_alive());
            write_a.set(12);
            assert_eq!(sig_a.get(), 12);
            assert_eq!(memo_a.get(), 120);
        });

        // Runtime B remained completely isolated during nested A execution.
        assert_eq!(sig_b.get(), 22);
        assert_eq!(loc_b.get(), 2);
        assert_eq!(memo_b.get(), 220);
    });

    // Cross-thread send of flat Signal + split WriteSignal to a third runtime C.
    let handle = std::thread::spawn(move || {
        ReactiveRuntime::new_auto().run(|| {
            let z = Signal::new(33i32);
            assert_ne!(sig_a, z);
            assert_eq!(sig_a.try_read(), Err(ReactiveError::WrongRuntime));
            assert_eq!(sig_a.try_set(88), Err(ReactiveError::WrongRuntime));
            assert_eq!(write_a.try_set(88), Err(ReactiveError::WrongRuntime));
            sig_a.set(88);
            assert_eq!(z.get(), 33);
        });
    });
    handle.join().expect("thread join");

    a.run(|| {
        assert_eq!(sig_a.get(), 12);
        trig_a.dispose();
    });
}

#[test]
fn persisted_snapshot_restoration_rebinds_cleanly_to_new_runtime_owner() {
    let rt1 = ReactiveRuntime::new_auto();
    let (sig1, snapshot) = rt1.run(|| {
        let s = Signal::persisted("r4.counter", 0i32);
        s.set(42);
        (s, rt1.dump_persisted_state())
    });

    let rt2 = ReactiveRuntime::new_auto();
    rt2.load_state_snapshot(&snapshot).expect("valid snapshot");
    rt2.run(|| {
        let sig2 = Signal::persisted("r4.counter", 0i32);
        assert_ne!(sig1, sig2);
        assert_eq!(sig2.get(), 42);
        assert_eq!(sig1.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig1.try_set(999), Err(ReactiveError::WrongRuntime));
        sig2.set(43);
        assert_eq!(sig2.get(), 43);
    });

    rt1.run(|| assert_eq!(sig1.get(), 42));
}

#[test]
fn f6_set_end_of_wave_hook_drops_previous_hook_outside_core_borrow() {
    struct ProbeDrop(StoredValue<u32>);
    impl Drop for ProbeDrop {
        fn drop(&mut self) {
            let _ = self.0.try_write(|v| *v += 1);
        }
    }

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let sv = rt.run(|| StoredValue::new(0u32));
    let guard = ProbeDrop(sv);
    rt.set_end_of_wave_hook(Some(Rc::new(RefCell::new(move || {
        let _ = &guard;
    }))));
    // Replacing the hook while entered must drop `ProbeDrop` outside `rt.core.borrow_mut()`.
    rt.run(|| rt.set_end_of_wave_hook(None));
    rt.run(|| assert_eq!(sv.try_with(|v| *v), Ok(1)));
}

#[test]
fn f7_dropping_unexecuted_post_mount_hooks_catches_drop_panics_without_abort() {
    struct PanicDrop(&'static str);
    impl Drop for PanicDrop {
        fn drop(&mut self) {
            panic!("{}", self.0);
        }
    }

    // Case A: faulted scope skips two unexecuted post_mount hooks that both panic on drop.
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let (err_ctx, child) = rt.run(|| {
            let bscope = create_child_scope(ScopeId::ROOT).expect("bscope");
            let err_ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, err_ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            in_scope(child, || {
                let g1 = PanicDrop("drop-boom-1");
                let g2 = PanicDrop("drop-boom-2");
                on_post_mount(move || {
                    let _ = &g1;
                });
                on_post_mount(move || {
                    let _ = &g2;
                });
                throw_ui_error("fault-before-hooks");
            });
            (err_ctx, child)
        });
        rt.flush();
        assert!(err_ctx.is_tripped_untracked());
        rt.run(|| assert!(is_scope_alive(child)));
    }

    // Case B: MAX_FLUSH_ROUNDS clears two unexecuted post_mount hooks that both panic on drop.
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let err_ctx = rt.run(|| {
            let bscope = create_child_scope(ScopeId::ROOT).expect("bscope");
            let err_ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, err_ctx.clone());
            fn chain(scope: ScopeId, remaining: usize) {
                in_scope(scope, || {
                    on_post_mount(move || {
                        if remaining > 0 {
                            chain(scope, remaining - 1);
                        } else {
                            in_scope(scope, || {
                                let g1 = PanicDrop("max-drop-1");
                                let g2 = PanicDrop("max-drop-2");
                                on_post_mount(move || {
                                    let _ = &g1;
                                });
                                on_post_mount(move || {
                                    let _ = &g2;
                                });
                            });
                        }
                    });
                });
            }
            chain(bscope, MAX_FLUSH_ROUNDS - 1);
            err_ctx
        });
        let res = rt.run(flush);
        assert!(res.cycle_detected);
        assert!(err_ctx.is_tripped_untracked());
    }
}

#[test]
fn f8_field_read_signal_direct_version_rejects_foreign_trigger_runtime() {
    let rt_a = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let rt_b = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let foreign_trig = rt_b.run(Trigger::new);
    let read_field = rt_a.run(|| {
        let _decoy = Trigger::new();
        let local = LocalSignal::new(1i32);
        let field = FieldSignal::project_local(local, foreign_trig, |x| x);
        ReadSignal::from(field)
    });
    rt_a.run(|| {
        assert_eq!(
            read_field.direct_version(),
            0,
            "F8: ReadSignal::direct_version must reject FieldSignal with foreign Trigger runtime_id"
        );
    });
}

#[test]
fn f4_drop_post_mount_hook_does_not_escalate_or_pollute_unhandled_error() {
    struct PanicDrop(&'static str);
    impl Drop for PanicDrop {
        fn drop(&mut self) {
            panic!("{}", self.0);
        }
    }

    // Case A: nested outer_ctx -> inner_ctx -> child where inner_ctx already absorbed its error
    // (`take_pending_error()` leaves `tripped == true`, `can_absorb_error_untracked() == false`).
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let (outer_ctx, inner_ctx) = rt.run(|| {
            let outer_scope = create_child_scope(ScopeId::ROOT).expect("outer");
            let outer_ctx = ErrorContext::new_in_scope(outer_scope);
            provide_context_in_scope(outer_scope, outer_ctx.clone());
            let inner_scope = create_child_scope(outer_scope).expect("inner");
            let inner_ctx = ErrorContext::new_in_scope(inner_scope);
            provide_context_in_scope(inner_scope, inner_ctx.clone());
            let child = create_child_scope(inner_scope).expect("child");
            in_scope(child, || {
                let g = PanicDrop("faulted-hook-drop");
                on_post_mount(move || {
                    let _ = &g;
                });
                throw_ui_error("inner-primary");
            });
            let _ = inner_ctx.take_pending_error();
            (outer_ctx, inner_ctx)
        });
        rt.flush();
        assert!(inner_ctx.is_tripped_untracked());
        assert!(
            !outer_ctx.is_tripped_untracked(),
            "F4-A: dropping skipped hook on faulted child must not escalate to outer ErrorContext"
        );
        assert!(
            rt.take_unhandled_error().is_none(),
            "F4-A: dropping skipped hook on faulted child must not pollute unhandled_error"
        );
    }

    // Case B: disposed dead scope with a panicking post_mount hook must not pollute unhandled_error.
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        rt.run(|| {
            let child = create_child_scope(ScopeId::ROOT).expect("child");
            in_scope(child, || {
                let g = PanicDrop("dead-hook-drop");
                on_post_mount(move || {
                    let _ = &g;
                });
            });
            dispose_scope(child);
        });
        rt.flush();
        assert!(
            rt.take_unhandled_error().is_none(),
            "F4-B: dropping skipped hook on dead scope must not pollute unhandled_error"
        );
    }

    // Case C: MAX_FLUSH_ROUNDS dropping a hook owned by an already-faulted scope must not escalate.
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let outer_ctx = rt.run(|| {
            let outer_scope = create_child_scope(ScopeId::ROOT).expect("outer");
            let outer_ctx = ErrorContext::new_in_scope(outer_scope);
            provide_context_in_scope(outer_scope, outer_ctx.clone());
            let inner_scope = create_child_scope(outer_scope).expect("inner");
            let inner_ctx = ErrorContext::new_in_scope(inner_scope);
            provide_context_in_scope(inner_scope, inner_ctx.clone());
            let child = create_child_scope(inner_scope).expect("child");
            fn chain(
                root_scope: ScopeId,
                child: ScopeId,
                inner_ctx: ErrorContext,
                remaining: usize,
            ) {
                in_scope(root_scope, || {
                    on_post_mount(move || {
                        if remaining > 0 {
                            chain(root_scope, child, inner_ctx, remaining - 1);
                        } else {
                            in_scope(child, || {
                                let g = PanicDrop("max-faulted-drop");
                                on_post_mount(move || {
                                    let _ = &g;
                                });
                                throw_ui_error("inner-at-max");
                            });
                            let _ = inner_ctx.take_pending_error();
                        }
                    });
                });
            }
            chain(ScopeId::ROOT, child, inner_ctx, MAX_FLUSH_ROUNDS - 1);
            outer_ctx
        });
        let res = rt.run(flush);
        assert!(res.cycle_detected);
        assert!(
            !outer_ctx.is_tripped_untracked(),
            "F4-C: MAX_FLUSH_ROUNDS drop of already-faulted hook must not escalate to outer_ctx"
        );
        assert!(
            rt.take_unhandled_error().is_none(),
            "F4-C: MAX_FLUSH_ROUNDS drop of already-faulted hook must not pollute unhandled_error"
        );
    }
}

#[test]
fn p2_3_error_context_record_error_bumps_boundary_fault_epoch() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        let bscope = create_child_scope(ScopeId::ROOT).expect("bscope");
        let ctx = ErrorContext::new_in_scope(bscope);
        provide_context_in_scope(bscope, ctx.clone());
        let child = create_child_scope(bscope).expect("child");
        let e0_bscope = scope_fault_epoch(bscope);
        let e0_child = scope_fault_epoch(child);
        ctx.record_error(CapturedError::from_error(ui_error("direct-record")));
        assert_ne!(
            scope_fault_epoch(bscope),
            e0_bscope,
            "P2-3: ErrorContext::record_error must bump boundary_scope.fault_epoch"
        );
        assert_ne!(
            scope_fault_epoch(child),
            e0_child,
            "P2-3: ErrorContext::record_error must advance scope_fault_epoch for descendants"
        );
        let e1 = scope_fault_epoch(child);
        ctx.clear_errors();
        assert_eq!(
            scope_fault_epoch(child),
            e1,
            "P2-3: scope_fault_epoch must remain advanced after clear_errors()"
        );
    });
}

#[test]
fn p2_1_drop_post_mount_hook_rechecks_alive_and_faulted_after_drop_panics() {
    struct ActionPanicDrop(Option<Box<dyn FnOnce()>>);
    impl Drop for ActionPanicDrop {
        fn drop(&mut self) {
            if let Some(f) = self.0.take() {
                f();
            }
            panic!("drop-secondary");
        }
    }

    fn push_chain(root: ScopeId, remaining: usize, leaf: Box<dyn FnOnce()>) {
        in_scope(root, || {
            on_post_mount(move || {
                if remaining > 0 {
                    push_chain(root, remaining - 1, leaf);
                } else {
                    leaf();
                }
            });
        });
    }

    // Case A: At MAX_FLUSH_ROUNDS, live unfaulted child hook's Drop disposes child then panics.
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        rt.run(|| {
            let child = create_child_scope(ScopeId::ROOT).expect("child");
            push_chain(
                ScopeId::ROOT,
                MAX_FLUSH_ROUNDS - 1,
                Box::new(move || {
                    in_scope(child, || {
                        let g = ActionPanicDrop(Some(Box::new(move || dispose_scope(child))));
                        on_post_mount(move || {
                            let _ = &g;
                        });
                    });
                }),
            );
        });
        let res = rt.run(flush);
        assert!(res.cycle_detected);
        assert!(
            rt.take_unhandled_error().is_none(),
            "P2-1A: hook Drop disposing its owner before panicking must not pollute unhandled_error"
        );
    }

    // Case B: At MAX_FLUSH_ROUNDS, child hook's Drop faults child + consumes inner_ctx then panics.
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let outer_ctx = rt.run(|| {
            let outer_scope = create_child_scope(ScopeId::ROOT).expect("outer");
            let outer_ctx = ErrorContext::new_in_scope(outer_scope);
            provide_context_in_scope(outer_scope, outer_ctx.clone());
            let inner_scope = create_child_scope(outer_scope).expect("inner");
            let inner_ctx = ErrorContext::new_in_scope(inner_scope);
            provide_context_in_scope(inner_scope, inner_ctx.clone());
            let child = create_child_scope(inner_scope).expect("child");
            push_chain(
                ScopeId::ROOT,
                MAX_FLUSH_ROUNDS - 1,
                Box::new(move || {
                    in_scope(child, || {
                        let g = ActionPanicDrop(Some(Box::new(move || {
                            throw_ui_error("primary");
                            let _ = inner_ctx.take_pending_error();
                        })));
                        on_post_mount(move || {
                            let _ = &g;
                        });
                    });
                }),
            );
            outer_ctx
        });
        let res = rt.run(flush);
        assert!(res.cycle_detected);
        assert!(
            !outer_ctx.is_tripped_untracked(),
            "P2-1B: hook Drop faulting child + consuming inner_ctx before panicking must not trip outer_ctx"
        );
        assert!(rt.take_unhandled_error().is_none());
    }

    // Case C: Own-boundary (`inner_scope`) hook Drop faults inner_scope + consumes inner_ctx then panics.
    {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let outer_ctx = rt.run(|| {
            let outer_scope = create_child_scope(ScopeId::ROOT).expect("outer");
            let outer_ctx = ErrorContext::new_in_scope(outer_scope);
            provide_context_in_scope(outer_scope, outer_ctx.clone());
            let inner_scope = create_child_scope(outer_scope).expect("inner");
            let inner_ctx = ErrorContext::new_in_scope(inner_scope);
            provide_context_in_scope(inner_scope, inner_ctx.clone());
            push_chain(
                ScopeId::ROOT,
                MAX_FLUSH_ROUNDS - 1,
                Box::new(move || {
                    in_scope(inner_scope, || {
                        let g = ActionPanicDrop(Some(Box::new(move || {
                            throw_ui_error("own-primary");
                            let _ = inner_ctx.take_pending_error();
                        })));
                        on_post_mount(move || {
                            let _ = &g;
                        });
                    });
                }),
            );
            outer_ctx
        });
        let res = rt.run(flush);
        assert!(res.cycle_detected);
        assert!(
            !outer_ctx.is_tripped_untracked(),
            "P2-1C: own-boundary hook Drop faulting + consuming inner_ctx before panicking must not trip outer_ctx"
        );
        assert!(rt.take_unhandled_error().is_none());
    }
}
