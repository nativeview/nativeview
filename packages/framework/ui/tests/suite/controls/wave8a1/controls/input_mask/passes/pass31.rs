//! Pass 30 adversarial review fixes (`P1-1`, `P1-2`, `P2-1`): guarding derived prop reads in
//! `pat_eff`/`reconcile_effect`/`apply_parent`/`settle_effects` against non-unwinding
//! `throw_ui_error()` (`P1-1`), guarding causal `Memo` probes in pumps & terminal handlers while
//! preserving `expected_epoch` across re-schedules (`P1-2`), and ignoring out-of-flush inactive
//! `raw_value(None)` writes for direct `value` bindings (`P2-1`).
use super::*;
use nativeview_reactive::{
    ErrorContext, Memo, ScopeId, create_child_scope, current_scope_id, in_scope,
    provide_context_in_scope, throw_ui_error,
};
use nativeview_view::{Node, Prop, Show, View};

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
fn p1_1_derived_prop_throw_ui_error_in_pattern_and_value_effects_aborts_without_mutating_or_delivering() {
    // Variant A: pat_eff derived pattern throws non-unwinding throw_ui_error inside bscope.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let narrow = LocalSignal::new(false);
            *ss.borrow_mut() = Some((ctx, narrow));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            InScopeView {
                scope: bscope,
                inner: in_scope(bscope, move || {
                    InputMask::builder()
                        .test_id("m")
                        .pattern(Prop::Derived(Box::new(move || {
                            if narrow.get() {
                                throw_ui_error("pat-err");
                                return MaskPattern::parse("99");
                            }
                            MaskPattern::parse("9999")
                        })))
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .build()
                }),
            }
        });
        let (ctx, narrow) = state_slot.borrow().clone().expect("mounted");
        h.change_text_with_selection("m", "12", TextSelection::collapsed(2));
        assert_eq!(
            *reports.borrow(),
            [Validation(MaskValidationState::Incomplete {
                filled: 2,
                total: 4
            })]
        );
        reports.borrow_mut().clear();

        h.surface.in_root_scope(|| narrow.set(true));
        h.render();
        assert!(ctx.is_tripped_untracked(), "P1-1A: bscope ErrorContext must trip");
        assert!(
            reports.borrow().is_empty(),
            "P1-1A: pat_eff must not deliver Complete after derived pattern throw_ui_error: {:?}",
            *reports.borrow()
        );
    }

    // Variant B: reconcile_effect derived raw_value throws throw_ui_error inside bscope.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let model = LocalSignal::new("12".to_owned());
            let boom = LocalSignal::new(false);
            *ss.borrow_mut() = Some((ctx, model, boom));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            InScopeView {
                scope: bscope,
                inner: in_scope(bscope, move || {
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .raw_value(move || {
                            let val = model.get();
                            if boom.get() {
                                throw_ui_error("val-err");
                            }
                            val
                        })
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .build()
                }),
            }
        });
        let (ctx, model, boom) = state_slot.borrow().clone().expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(reports.borrow().is_empty());

        h.surface.in_root_scope(|| {
            boom.set(true);
            model.set("1234".into());
        });
        h.render();
        assert!(ctx.is_tripped_untracked(), "P1-1B: bscope ErrorContext must trip");
        assert!(
            reports.borrow().is_empty(),
            "P1-1B: reconcile_effect must not deliver Complete after derived raw_value throw_ui_error: {:?}",
            *reports.borrow()
        );
        assert_eq!(
            field(&h).0,
            "12",
            "P1-1B: reconcile_effect must not mutate mask_handle after derived raw_value throw_ui_error"
        );
    }

    // Variant C: settle_effects derived pattern throws throw_ui_error on bscope before incoming edit.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let narrow = LocalSignal::new(false);
            let throw_once = Rc::new(Cell::new(true));
            *ss.borrow_mut() = Some((ctx, narrow));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            (
                InScopeView {
                    scope: bscope,
                    inner: in_scope(bscope, move || {
                        InputMask::builder()
                            .test_id("m")
                            .pattern(Prop::Derived(Box::new(move || {
                                if narrow.get() {
                                    if throw_once.replace(false) {
                                        throw_ui_error("settle-pat-err");
                                    }
                                    return MaskPattern::parse("99");
                                }
                                MaskPattern::parse("9999")
                            })))
                            .default_value("1234")
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .build()
                    }),
                },
                Node::new().test_id("sw").on_press(move |_| narrow.set(true)),
            )
        });
        let (ctx, _narrow) = state_slot.borrow().clone().expect("mounted");
        let (id, sw) = (h.find("m"), h.find("sw"));
        send(&mut h, |events, [p, e]| {
            events.push_press(SurfaceId::ROOT, sw, p, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, e, "123");
        });
        assert!(ctx.is_tripped_untracked(), "P1-1C: bscope ErrorContext must trip");
        assert!(
            reports.borrow().is_empty(),
            "P1-1C: settle_effects pattern fault must abort incoming edit: {:?}",
            *reports.borrow()
        );
        assert_eq!(field(&h).0, "1234", "P1-1C: mask_handle must not mutate on settle_effects fault");
    }
}

#[test]
fn p1_2_causal_memo_throw_ui_error_in_pumps_and_terminals_aborts_without_re_stamping_epoch() {
    // Variant A: Yield/re-schedule path on bscope AND child scope (both with & without clear_errors).
    for (mount_in_child, clear_same_batch) in [(false, false), (true, true), (true, false)] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let target_scope = if mount_in_child {
                create_child_scope(bscope).expect("child")
            } else {
                bscope
            };
            let trigger = LocalSignal::new(false);
            *ss.borrow_mut() = Some((ctx.clone(), trigger));
            let show_memo = in_scope(target_scope, move || {
                Memo::new(move || {
                    if trigger.get() {
                        throw_ui_error("show-boom");
                        return false;
                    }
                    true
                })
            });
            let m_log = Rc::clone(&log);
            (
                InScopeView {
                    scope: target_scope,
                    inner: in_scope(target_scope, move || {
                        Show::new(
                            move || show_memo.get(),
                            move || {
                                let (v, c, s, b) = (
                                    Rc::clone(&m_log),
                                    Rc::clone(&m_log),
                                    Rc::clone(&m_log),
                                    Rc::clone(&m_log),
                                );
                                InputMask::builder()
                                    .test_id("m")
                                    .pattern(MaskPattern::parse("9999"))
                                    .on_change(move |_| trigger.set(true))
                                    .on_validation_change(move |st| {
                                        v.borrow_mut().push(Validation(st))
                                    })
                                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                                    .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                                    .on_blur(move |()| b.borrow_mut().push(Blur))
                                    .build()
                            },
                        )
                    }),
                },
                Node::new().test_id("flush").on_press(move |_| {
                    let _ = nativeview_reactive::flush();
                    if clear_same_batch {
                        trigger.set(false);
                        ctx.clear_errors();
                    }
                }),
            )
        });
        let (ctx, trigger) = state_slot.borrow().clone().expect("mounted");
        let (id, flush_btn) = (h.find("m"), h.find("flush"));
        send(&mut h, |events, [e, s, pf]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "1234");
            events.push_submit(SurfaceId::ROOT, id, s, "s1");
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        });
        if !clear_same_batch {
            assert!(
                ctx.is_tripped_untracked(),
                "P1-2A (child={mount_in_child}, clear={clear_same_batch}): ErrorContext must trip"
            );
        }
        assert!(
            reports.borrow().is_empty(),
            "P1-2A (child={mount_in_child}, clear={clear_same_batch}): causal probe fault must abort without re-stamping epoch: {:?}",
            *reports.borrow()
        );

        // Recover and verify Frame 2 is NOT wedged!
        h.surface.in_root_scope(|| {
            trigger.set(false);
            ctx.clear_errors();
        });
        h.render();
        let id2 = h.find("m");
        reports.borrow_mut().clear();
        send(&mut h, |events, [s, b]| {
            events.push_submit(SurfaceId::ROOT, id2, s, "ok");
            events.push_blur(SurfaceId::ROOT, id2, b);
        });
        assert_eq!(
            *reports.borrow(),
            [Submit("ok".into()), Blur],
            "P1-2A (child={mount_in_child}, clear={clear_same_batch}): Frame 2 terminals must not be wedged"
        );
    }

    // Variant B: Non-yielding own-boundary path — show_memo throws and returns unchanged `true`.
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
            *ss.borrow_mut() = Some((ctx, trigger));
            let show_memo = in_scope(bscope, move || {
                Memo::new(move || {
                    if trigger.get() {
                        throw_ui_error("show-unchanged-true-boom");
                    }
                    true
                })
            });
            let m_log = Rc::clone(&log);
            (
                InScopeView {
                    scope: bscope,
                    inner: in_scope(bscope, move || {
                        Show::new(
                            move || show_memo.get(),
                            move || {
                                let (v, c, s, b) = (
                                    Rc::clone(&m_log),
                                    Rc::clone(&m_log),
                                    Rc::clone(&m_log),
                                    Rc::clone(&m_log),
                                );
                                InputMask::builder()
                                    .test_id("m")
                                    .pattern(MaskPattern::parse("9999"))
                                    .on_validation_change(move |st| {
                                        v.borrow_mut().push(Validation(st))
                                    })
                                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                                    .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                                    .on_blur(move |()| b.borrow_mut().push(Blur))
                                    .build()
                            },
                        )
                    }),
                },
                Node::new().test_id("trip").on_press(move |_| trigger.set(true)),
            )
        });
        let (ctx, trigger) = state_slot.borrow().clone().expect("mounted");
        let (id, trip) = (h.find("m"), h.find("trip"));

        // Subcase B1: at-rest on_blur calls should_defer_terminal -> show_memo throws & returns true.
        send(&mut h, |events, [p, b]| {
            events.push_press(SurfaceId::ROOT, trip, p, 4.0, 4.0);
            events.push_blur(SurfaceId::ROOT, id, b);
        });
        assert!(ctx.is_tripped_untracked());
        assert!(
            reports.borrow().is_empty(),
            "P1-2B1: at-rest on_blur must abort when causal memo throws & returns unchanged true: {:?}",
            *reports.borrow()
        );

        h.surface.in_root_scope(|| {
            trigger.set(false);
            ctx.clear_errors();
        });
        h.render();

        // Subcase B2: at-rest on_submit calls should_defer_terminal -> show_memo throws & returns true.
        send(&mut h, |events, [p, s]| {
            events.push_press(SurfaceId::ROOT, trip, p, 4.0, 4.0);
            events.push_submit(SurfaceId::ROOT, id, s, "s1");
        });
        assert!(ctx.is_tripped_untracked());
        assert!(
            reports.borrow().is_empty(),
            "P1-2B2: at-rest on_submit must abort when causal memo throws & returns unchanged true: {:?}",
            *reports.borrow()
        );

        h.surface.in_root_scope(|| {
            trigger.set(false);
            ctx.clear_errors();
        });
        h.render();

        // Subcase B3: deliver_now_or_defer_payload + pump_deferred_terminal with unchanged true.
        send(&mut h, |events, [e, p, s]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "1234");
            events.push_press(SurfaceId::ROOT, trip, p, 4.0, 4.0);
            events.push_submit(SurfaceId::ROOT, id, s, "s2");
        });
        assert!(ctx.is_tripped_untracked());
        assert!(
            reports.borrow().is_empty(),
            "P1-2B3: deliver/terminal pump must abort when causal memo throws & returns unchanged true: {:?}",
            *reports.borrow()
        );
    }
}

#[test]
fn p2_1_out_of_flush_inactive_raw_none_write_preserves_direct_value_pending_proposals_and_refusal() {
    // Variant A: out-of-flush raw_sig.set(None) must NOT match/drain pending edits or set user_owned.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let raw_sig = LocalSignal::new(Option::<String>::None);
            let val_sig = LocalSignal::new("123".to_owned());
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            *ss.borrow_mut() = Some((raw_sig, val_sig, pat));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            InputMask::builder()
                .test_id("m")
                .pattern(pat)
                .raw_value(raw_sig)
                .value(val_sig)
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .build()
        });
        let (raw_sig, val_sig, pat) = (*state_slot.borrow()).expect("mounted");

        // Frame 1: user types "1234" (NextTick pending).
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(reports.borrow().is_empty());

        // Frame 2 (out of flush): unrelated code writes raw_sig.set(None); val_sig untouched.
        h.surface.in_root_scope(|| raw_sig.set(None));
        h.render();
        assert!(reports.borrow().is_empty());

        // Pattern narrow before acceptance must stay silent (val_sig "123" must NOT become user_owned).
        h.surface.in_root_scope(|| pat.set(MaskPattern::parse("999")));
        h.render();
        assert!(
            reports.borrow().is_empty(),
            "P2-1A: out-of-flush raw_sig.set(None) must not mark unchanged direct value as user_owned: {:?}",
            *reports.borrow()
        );
        h.surface.in_root_scope(|| pat.set(MaskPattern::parse("9999")));
        h.render();

        // Frame 3: parent accepts "1234" on val_sig -> must match pending proposal!
        h.surface.in_root_scope(|| val_sig.set("1234".into()));
        h.render();
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("1234".into())],
            "P2-1A: pending proposal must survive out-of-flush inactive raw_sig.set(None)"
        );
    }

    // Variant B: explicit out-of-flush refusal val_sig.set("123") advances version and still reconciles!
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let raw_sig = LocalSignal::new(Option::<String>::None);
            let val_sig = LocalSignal::new("123".to_owned());
            *ss.borrow_mut() = Some((raw_sig, val_sig));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(raw_sig)
                .value(val_sig)
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .build()
        });
        let (_raw_sig, val_sig) = (*state_slot.borrow()).expect("mounted");

        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(reports.borrow().is_empty());

        // Frame 2: explicit out-of-flush refusal on val_sig ("123") advances direct version.
        h.surface.in_root_scope(|| val_sig.set("123".into()));
        h.render();
        reports.borrow_mut().clear();

        // Frame 3: subsequent programmatic val_sig.set("1234") must NOT match the drained proposal.
        h.surface.in_root_scope(|| val_sig.set("1234".into()));
        h.render();
        assert!(
            reports.borrow().is_empty(),
            "P2-1B: explicit out-of-flush val_sig.set(\"123\") must still reconcile and drain pending edits: {:?}",
            *reports.borrow()
        );
    }
}
