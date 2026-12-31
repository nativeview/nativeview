//! Pass 31 adversarial review fixes (`P1-1`, `P1-2`, `P2-1`, `P2-2`): guarding `run_replay`
//! against `is_raw_bound()` faults without mutating `mask_handle` or re-entering `emit_result`
//! (`P1-1`), wrapping `ancestor_unmount_pending` in `settle_before_input` with `probe_causal`
//! (`P1-2`), short-circuiting `probe_causal` before pulling dirty memos on an already-faulted
//! batch (`P2-1`), and clearing `last_reconciled_parent` in `clear_aborted_batch_fields` so
//! Frame-2 recovery restores a diverged controlled handle (`P2-2`).
use super::*;
use nativeview_reactive::{
    ErrorContext, Memo, ScopeId, create_child_scope, current_scope_id, in_scope, on_post_mount,
    provide_context_in_scope, throw_ui_error,
};
use nativeview_view::{Node, Show, View};

fn harness<V: View + 'static>(f: impl FnOnce() -> V + 'static) -> UiHarness {
    UiHarness::new(move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(f()))
            .build()
    })
}

struct InScopeView<V> {
    scope: ScopeId,
    inner: V,
}

impl<V: View> View for InScopeView<V> {
    fn mount(
        self,
        cx: &mut nativeview_view::MountCx<'_>,
        target: &mut nativeview_view::ChildTarget<'_>,
    ) {
        in_scope(self.scope, || self.inner.mount(cx, target));
    }
}

#[test]
fn p1_1_run_replay_guards_is_raw_bound_fault_without_mutating_handle_or_reentering_emit_result() {
    // Variant A1 & A2: bscope (is_own_boundary == true) with external handle, reactive pattern
    // `"9999"` -> `"(99) 99"`, and `raw_memo` owned directly by `bscope` calling
    // `throw_ui_error("replay-raw")` once `handle.pattern() == narrow`.
    for return_none_on_fault in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let changes = Rc::new(RefCell::new(Vec::<String>::new()));
        let epoch_at_throw = Rc::new(Cell::new(0u64));
        let log = Rc::clone(&reports);
        let chg_log = Rc::clone(&changes);
        let eat = Rc::clone(&epoch_at_throw);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let narrow = MaskPattern::parse("(99) 99");
        let narrow_for_raw = narrow.clone();
        let narrow_for_chg = narrow.clone();
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            let model = LocalSignal::new("123".to_owned());
            let handle = in_scope(bscope, || use_input_mask(MaskPattern::parse("9999")));
            let eat_raw = Rc::clone(&eat);
            let raw_memo = in_scope(bscope, move || {
                Memo::new(move || {
                    if handle.with(|s| *s.pattern() == narrow_for_raw) == Some(true) {
                        eat_raw.set(handle.write_epoch());
                        throw_ui_error("replay-raw");
                        if return_none_on_fault {
                            return None;
                        }
                    }
                    Some(model.get())
                })
            });
            *ss.borrow_mut() = Some((ctx, handle, pat, model));
            let (v, c, chg) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&chg_log));
            InScopeView {
                scope: bscope,
                inner: in_scope(bscope, move || {
                    InputMask::builder()
                        .test_id("m")
                        .handle(Some(handle))
                        .pattern(pat)
                        .raw_value(raw_memo)
                        .on_change(move |text| {
                            chg.borrow_mut().push(text);
                            model.set("0123".into());
                            pat.set(narrow_for_chg.clone());
                        })
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .build()
                }),
            }
        });
        let (ctx, handle, _pat, _model) = state_slot.borrow().clone().expect("mounted");
        let epoch_before_edit = h.surface.in_root_scope(|| handle.write_epoch());
        // Edit (+1) -> reconcile apply_pattern (+1); sync_external is a no-op because raw already
        // equals "0123". If `run_replay` calls `write_mask` before probing `is_raw_bound()`,
        // write_epoch advances to +3 instead of staying at +2.
        h.change_text_with_selection("m", "0123", TextSelection::collapsed(1));
        assert!(
            ctx.is_tripped_untracked(),
            "P1-1 (none={return_none_on_fault}): bscope ErrorContext must trip on replay-raw"
        );
        assert_eq!(
            changes.borrow().len(),
            1,
            "P1-1 (none={return_none_on_fault}): run_replay must not re-enter emit_result / on_change on fault: {:?}",
            *changes.borrow()
        );
        assert!(
            reports.borrow().is_empty(),
            "P1-1 (none={return_none_on_fault}): run_replay must not deliver validation/complete after fault: {:?}",
            *reports.borrow()
        );
        let final_epoch = h.surface.in_root_scope(|| handle.write_epoch());
        assert_eq!(
            epoch_at_throw.get(),
            epoch_before_edit + 2,
            "P1-1 (none={return_none_on_fault}): run_replay must probe is_raw_bound() before calling write_mask"
        );
        assert_eq!(
            final_epoch,
            epoch_before_edit + 2,
            "P1-1 (none={return_none_on_fault}): run_replay must not mutate mask_handle after is_raw_bound() faults"
        );
    }

    // Variant B: unwinding panic inside `is_raw_bound()` during `run_replay` must be cleaned up
    // by `UnwindAbortGuard` so Frame-2 recovery works cleanly.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let narrow = MaskPattern::parse("(99) 99");
        let narrow_for_raw = narrow.clone();
        let narrow_for_chg = narrow.clone();
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            let model = LocalSignal::new(String::new());
            let armed = LocalSignal::new(true);
            let handle = in_scope(child, || use_input_mask(MaskPattern::parse("9999")));
            let raw_memo = in_scope(child, move || {
                Memo::new(move || {
                    if armed.get()
                        && handle.with(|s| *s.pattern() == narrow_for_raw) == Some(true)
                    {
                        panic!("replay-raw-unwind");
                    }
                    Some(model.get())
                })
            });
            *ss.borrow_mut() = Some((ctx, armed, pat, model));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            InScopeView {
                scope: child,
                inner: in_scope(child, move || {
                    InputMask::builder()
                        .test_id("m")
                        .handle(Some(handle))
                        .pattern(pat)
                        .raw_value(raw_memo)
                        .on_change(move |_| {
                            model.set("1234".into());
                            pat.set(narrow_for_chg.clone());
                        })
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .build()
                }),
            }
        });
        let (ctx, armed, pat, model) = state_slot.borrow().clone().expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(ctx.is_tripped_untracked(), "P1-1B: ErrorContext must catch replay panic");
        assert!(reports.borrow().is_empty(), "P1-1B: no callbacks on panic");

        // Recover in Frame 2 and verify normal editing works with zero wedged state.
        h.surface.in_root_scope(|| {
            armed.set(false);
            pat.set(MaskPattern::parse("9999"));
            model.set(String::new());
            ctx.clear_errors();
        });
        h.render();
        reports.borrow_mut().clear();
        h.change_text_with_selection("m", "5678", TextSelection::collapsed(4));
        assert_eq!(field(&h).0, "(12) 34", "P1-1B: Frame 2 recovered cleanly");
        assert!(
            reports.borrow().contains(&Complete("(12) 34".into())),
            "P1-1B: Frame 2 must deliver Complete cleanly: {:?}",
            *reports.borrow()
        );
    }
}

#[test]
fn p1_2_settle_before_input_guards_ancestor_unmount_pending_against_bscope_unchanged_true_fault() {
    // Variant A (lifecycle.rs:271): when `bscope` `show_memo` throws `throw_ui_error` and returns
    // unchanged `true` at the top of `settle_before_input`, it must abort immediately without
    // falling through to pull `raw_memo` via `pending_reconcile_dirty_count`.
    {
        let raw_pulls = Rc::new(Cell::new(0usize));
        let pulls_after_change = Rc::new(Cell::new(usize::MAX));
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let rp = Rc::clone(&raw_pulls);
        let pac = Rc::clone(&pulls_after_change);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let trigger = LocalSignal::new(false);
            let model = LocalSignal::new("1".to_owned());
            *ss.borrow_mut() = Some((ctx, trigger, model));
            let show_memo = in_scope(bscope, move || {
                Memo::new(move || {
                    if trigger.get() {
                        throw_ui_error("show-unchanged-271");
                    }
                    true
                })
            });
            let rp_memo = Rc::clone(&rp);
            let raw_memo = in_scope(bscope, move || {
                Memo::new(move || {
                    rp_memo.set(rp_memo.get() + 1);
                    model.get()
                })
            });
            let baseline = Rc::new(Cell::new(0usize));
            let bl_trip = Rc::clone(&baseline);
            let rp_trip = Rc::clone(&rp);
            let bl_snap = Rc::clone(&baseline);
            let rp_snap = Rc::clone(&rp);
            let pac_snap = Rc::clone(&pac);
            (
                InScopeView {
                    scope: bscope,
                    inner: in_scope(bscope, move || {
                        Show::new(
                            move || show_memo.get(),
                            move || {
                                InputMask::builder()
                                    .test_id("m")
                                    .pattern(MaskPattern::parse("9999"))
                                    .raw_value(raw_memo)
                                    .build()
                            },
                        )
                    }),
                },
                Node::new().test_id("trip").on_press(move |_| {
                    bl_trip.set(rp_trip.get());
                    model.set("12".into());
                    trigger.set(true);
                }),
                Node::new().test_id("snap").on_press(move |_| {
                    pac_snap.set(rp_snap.get().saturating_sub(bl_snap.get()));
                }),
            )
        });
        let (ctx, _trigger, _model) = state_slot.borrow().clone().expect("mounted");
        let (id, trip, snap) = (h.find("m"), h.find("trip"), h.find("snap"));
        send(&mut h, |events, [p1, e, p2]| {
            events.push_press(SurfaceId::ROOT, trip, p1, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, e, "123");
            events.push_press(SurfaceId::ROOT, snap, p2, 4.0, 4.0);
        });
        assert!(ctx.is_tripped_untracked(), "P1-2A: bscope must trip");
        assert_eq!(
            pulls_after_change.get(),
            0,
            "P1-2A: line 271 must abort on unchanged-true fault without falling through to pull raw_memo"
        );
    }

    // Variant B (lifecycle.rs:354): when `settle_fixpoint` exits after `MAX_SETTLE_ITERS` with
    // `trigger == true`, line 354's `ancestor_unmount_pending` pulls `show_memo` (throws
    // `throw_ui_error`, returns unchanged `true`) and must NOT pop & invoke `Submit("s1")`.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let trigger = LocalSignal::new(false);
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            let val_hits = Rc::new(Cell::new(0usize));
            *ss.borrow_mut() = Some((ctx, trigger, pat));
            let show_memo = in_scope(bscope, move || {
                Memo::new(move || {
                    if trigger.get() {
                        throw_ui_error("show-unchanged-354");
                    }
                    true
                })
            });
            let m_log = Rc::clone(&log);
            let vh = Rc::clone(&val_hits);
            InScopeView {
                scope: bscope,
                inner: in_scope(bscope, move || {
                    Show::new(
                        move || show_memo.get(),
                        move || {
                            let s = Rc::clone(&m_log);
                            let vh = Rc::clone(&vh);
                            InputMask::builder()
                                .test_id("m")
                                .pattern(pat)
                                .on_validation_change(move |_| {
                                    let n = vh.get() + 1;
                                    vh.set(n);
                                    if n < 16 {
                                        pat.set(if n % 2 == 1 {
                                            MaskPattern::parse("999")
                                        } else {
                                            MaskPattern::parse("9999")
                                        });
                                    } else if n == 16 {
                                        trigger.set(true);
                                    }
                                })
                                .on_submit(move |t: String| s.borrow_mut().push(Submit(t)))
                                .build()
                        },
                    )
                }),
            }
        });
        let (ctx, _trigger, _pat) = state_slot.borrow().clone().expect("mounted");
        let id = h.find("m");
        send(&mut h, |events, [e1, sub, e2]| {
            events.push_text_change(SurfaceId::ROOT, id, e1, "12");
            events.push_submit(SurfaceId::ROOT, id, sub, "s1");
            events.push_text_change(SurfaceId::ROOT, id, e2, "123");
        });
        assert!(ctx.is_tripped_untracked(), "P1-2B: bscope must trip");
        assert!(
            reports.borrow().is_empty(),
            "P1-2B: line 354 must abort on unchanged-true fault without invoking queued Submit: {:?}",
            *reports.borrow()
        );
    }
}

#[test]
fn p2_1_probe_causal_short_circuits_without_pulling_memo_when_already_faulted() {
    let memo_pulls = Rc::new(Cell::new(0usize));
    let baseline = Rc::new(Cell::new(0usize));
    let pulls_in_round1 = Rc::new(Cell::new(usize::MAX));
    let state_slot = Rc::new(RefCell::new(None));
    let ss = Rc::clone(&state_slot);
    let mp = Rc::clone(&memo_pulls);
    let bl = Rc::clone(&baseline);
    let pr1 = Rc::clone(&pulls_in_round1);
    let mut h = harness(move || {
        let bscope = create_child_scope(current_scope_id()).expect("bscope");
        let ctx = ErrorContext::new_in_scope(bscope);
        provide_context_in_scope(bscope, ctx.clone());
        let show_flag = LocalSignal::new(true);
        let trigger = LocalSignal::new(false);
        *ss.borrow_mut() = Some((ctx, show_flag, trigger));
        let mp_memo = Rc::clone(&mp);
        let show_memo = in_scope(bscope, move || {
            Memo::new(move || {
                let _ = trigger.get();
                mp_memo.set(mp_memo.get() + 1);
                true
            })
        });
        let mp_sub = Rc::clone(&mp);
        let bl_sub = Rc::clone(&bl);
        let mp_obs_btn = Rc::clone(&mp);
        let bl_obs_btn = Rc::clone(&bl);
        let pr1_obs_btn = Rc::clone(&pr1);
        (
            InScopeView {
                scope: bscope,
                inner: in_scope(bscope, move || {
                    Show::new(
                        move || show_flag.get() && show_memo.get(),
                        move || {
                            let mp_cb = Rc::clone(&mp_sub);
                            let bl_cb = Rc::clone(&bl_sub);
                            InputMask::builder()
                                .test_id("m")
                                .pattern(MaskPattern::parse("9999"))
                                .on_change(move |_| show_flag.set(true))
                                .on_submit(move |_| {
                                    bl_cb.set(mp_cb.get());
                                    trigger.set(true);
                                    in_scope(bscope, || throw_ui_error("submit-fault"));
                                })
                                .build()
                        },
                    )
                }),
            },
            Node::new()
                .test_id("hide")
                .on_press(move |_| show_flag.set(false)),
            Node::new().test_id("obs").on_press(move |_| {
                // Registered in the host batch so this hook runs in Round 1 immediately after
                // `pump_pre_edit_and_deliver` and strictly BEFORE Wave 2 flushes `Show`.
                let mp_obs = Rc::clone(&mp_obs_btn);
                let bl_obs = Rc::clone(&bl_obs_btn);
                let pr1_obs = Rc::clone(&pr1_obs_btn);
                in_scope(bscope, move || {
                    on_post_mount(move || {
                        pr1_obs.set(mp_obs.get().saturating_sub(bl_obs.get()));
                    });
                });
            }),
        )
    });
    let (ctx, _show_flag, _trigger) = state_slot.borrow().clone().expect("mounted");
    let (id, hide, obs) = (h.find("m"), h.find("hide"), h.find("obs"));
    send(&mut h, |events, [p, sub, e, o]| {
        events.push_press(SurfaceId::ROOT, hide, p, 4.0, 4.0);
        events.push_submit(SurfaceId::ROOT, id, sub, "s1");
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        events.push_press(SurfaceId::ROOT, obs, o, 4.0, 4.0);
    });
    assert!(ctx.is_tripped_untracked(), "P2-1: bscope must trip");
    assert_eq!(
        pulls_in_round1.get(),
        0,
        "P2-1: probe_causal must short-circuit without pulling dirty show_memo after fault"
    );
}

#[test]
fn p2_2_clear_aborted_batch_resets_last_reconciled_parent_so_recovery_restores_diverged_handle() {
    // Variant A: direct `value(val_sig = "12")` + `raw_value(raw_sig = None)`.
    // Variant B: memo-backed `value(memo = "12")` + `raw_value(raw_sig = None)`.
    for use_memo in [false, true] {
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let val_sig = LocalSignal::new("12".to_owned());
            let raw_sig = LocalSignal::new(None::<String>);
            *ss.borrow_mut() = Some((ctx, val_sig, raw_sig));
            let val_memo = in_scope(child, move || Memo::new(move || val_sig.get()));
            InScopeView {
                scope: child,
                inner: in_scope(child, move || {
                    let b = InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .raw_value(raw_sig)
                        .on_change(move |_| {
                            raw_sig.set(None);
                            throw_ui_error("chg-abort");
                        });
                    if use_memo {
                        b.value(val_memo).build()
                    } else {
                        b.value(val_sig).build()
                    }
                }),
            }
        });
        let (ctx, _val_sig, _raw_sig) = state_slot.borrow().clone().expect("mounted");
        assert_eq!(field(&h).0, "12");

        // Frame 1: edit mutates mask_handle to "1234", then on_change dirties reconcile_effect
        // via raw_sig.set(None) and faults `child`.
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(ctx.is_tripped_untracked(), "P2-2 (memo={use_memo}): ErrorContext must trip");

        // Frame 2: recover; reconcile_effect re-runs and MUST restore mask_handle to "12".
        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        assert_eq!(
            field(&h).0,
            "12",
            "P2-2 (memo={use_memo}): Frame-2 recovery must restore controlled mask_handle from diverged \"1234\" back to \"12\""
        );
    }
}
