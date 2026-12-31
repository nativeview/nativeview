//! Pass 29 adversarial review fixes (`P1-1..P1-4`, `P2-2`): unified `fault_epoch` + generation
//! invalidation across all 5 post-mount hooks and own-boundary (`is_own_boundary`) guards,
//! dual-binding `raw_value(None)` with `Memo`/`Static` `value` preservation, Frame-2 validation
//! recovery after same-state Frame-1 abort, and post-execution `pre_blur_settled` recording.
use super::*;
use nativeview_reactive::{
    CapturedError, ErrorContext, ScopeId, create_child_scope, create_effect, current_scope_id,
    in_scope, provide_context_in_scope, throw_ui_error, ui_error,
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
fn p1_1_post_mount_hooks_invalidated_across_same_batch_fault_clear_bscope_fault_and_pre_edit_round2() {
    // Repro A: same-batch TextChange("1234") + Press(throw_ui_error + clear_errors) before flush().
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let (v, c, s) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            (
                InScopeView {
                    scope: child,
                    inner: InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                        .build(),
                },
                Node::new().test_id("fault_clear").on_press(move |_| {
                    in_scope(child, || throw_ui_error("same-batch-boom"));
                    ctx.clear_errors();
                }),
            )
        });
        let (id, fc) = (h.find("m"), h.find("fault_clear"));
        send(&mut h, |events, [e, s, p]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "1234");
            events.push_submit(SurfaceId::ROOT, id, s, "s1");
            events.push_press(SurfaceId::ROOT, fc, p, 4.0, 4.0);
        });
        assert!(
            reports.borrow().is_empty(),
            "P1-1A: same-batch fault+clear_errors must invalidate ChangeFlush & Terminal hooks: {:?}",
            *reports.borrow()
        );

        send(&mut h, |events, [e, s]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "5678");
            events.push_submit(SurfaceId::ROOT, id, s, "ok");
        });
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("5678".into()), Submit("ok".into())],
            "P1-1A: Frame 2 must deliver cleanly after same-batch fault+clear_errors"
        );
    }

    // Repro B: boundary_scope fault (`throw_ui_error` and `ctx.record_error`) WITHOUT clear_errors().
    for use_record_error in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            *cs.borrow_mut() = Some(ctx.clone());
            let (v, c, s) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            (
                InScopeView {
                    scope: child,
                    inner: InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                        .build(),
                },
                Node::new().test_id("fault_bscope").on_press(move |_| {
                    if use_record_error {
                        ctx.record_error(CapturedError::from_error(ui_error("record-bscope")));
                    } else {
                        in_scope(bscope, || throw_ui_error("bscope-boom"));
                    }
                }),
            )
        });
        let (id, fb) = (h.find("m"), h.find("fault_bscope"));
        send(&mut h, |events, [e, s, p]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "1234");
            events.push_submit(SurfaceId::ROOT, id, s, "s1");
            events.push_press(SurfaceId::ROOT, fb, p, 4.0, 4.0);
        });
        assert!(
            reports.borrow().is_empty(),
            "P1-1B (record_error={use_record_error}): bscope fault without clear_errors must abort hooks: {:?}",
            *reports.borrow()
        );
        let ctx = ctx_slot.borrow().clone().expect("ctx");
        assert!(ctx.is_tripped_untracked());
    }

    // Repro C: PreEdit Round-1 -> Round-2 across fault + clear_errors().
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let show = LocalSignal::new(true);
            let trigger_fault = LocalSignal::new(false);
            in_scope(root, move || {
                let ctx = ctx.clone();
                create_effect(move || {
                    if trigger_fault.get() {
                        // Fault child and clear immediately during Wave 2 between PreEdit R1 and R2.
                        in_scope(child, || throw_ui_error("pre-edit-r1-fault"));
                        ctx.clear_errors();
                    }
                });
            });
            let m_log = Rc::clone(&log);
            (
                InScopeView {
                    scope: child,
                    inner: Show::new(
                        move || show.get(),
                        move || {
                            let (v, c, s) = (
                                Rc::clone(&m_log),
                                Rc::clone(&m_log),
                                Rc::clone(&m_log),
                            );
                            InputMask::builder()
                                .test_id("m")
                                .pattern(MaskPattern::parse("9999"))
                                .on_change(move |_| show.set(true))
                                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                                .on_submit(move |t| {
                                    s.borrow_mut().push(Submit(t));
                                    trigger_fault.set(true);
                                })
                                .build()
                        },
                    ),
                },
                Node::new().test_id("hide").on_press(move |_| show.set(false)),
            )
        });
        let (id, hide) = (h.find("m"), h.find("hide"));
        send(&mut h, |events, [p1, s, e]| {
            events.push_press(SurfaceId::ROOT, hide, p1, 4.0, 4.0);
            events.push_submit(SurfaceId::ROOT, id, s, "pre");
            events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        });
        assert_eq!(
            *reports.borrow(),
            [Submit("pre".into())],
            "P1-1C: PreEdit Round-2 must abort when Wave 2 between R1 and R2 faulted+cleared"
        );
    }
}

#[test]
fn p1_4_own_boundary_mask_aborts_on_change_and_deliver_fault() {
    // Variant A: InputMask mounted directly in `bscope` (is_own_boundary == true); on_change throws.
    {
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let l = Rc::clone(&log);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let model = LocalSignal::new(String::new());
            *ss.borrow_mut() = Some((ctx, model));
            let (lc, lr, lv, lcmp) = (
                Rc::clone(&l),
                Rc::clone(&l),
                Rc::clone(&l),
                Rc::clone(&l),
            );
            InScopeView {
                scope: bscope,
                inner: in_scope(bscope, move || {
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .raw_value(model)
                        .on_change(move |t| {
                            lc.borrow_mut().push(format!("chg:{t}"));
                            throw_ui_error("own-change-boom");
                        })
                        .on_raw_change(move |t| lr.borrow_mut().push(format!("raw:{t}")))
                        .on_validation_change(move |st| lv.borrow_mut().push(format!("val:{st:?}")))
                        .on_complete(move |t| lcmp.borrow_mut().push(format!("cmp:{t}")))
                        .build()
                }),
            }
        });
        let (ctx, model) = state_slot.borrow().clone().expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(ctx.is_tripped_untracked(), "P1-4A: bscope ErrorContext must trip");
        assert_eq!(
            *log.borrow(),
            ["chg:1234"],
            "P1-4A: own-boundary on_change fault must skip on_raw_change and abort batch"
        );

        log.borrow_mut().clear();
        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        h.surface.in_root_scope(|| model.set("1234".into()));
        h.render();
        assert!(
            log.borrow().is_empty(),
            "P1-4A: Frame 2 programmatic model.set must not match aborted own-boundary proposal: {:?}",
            *log.borrow()
        );
    }

    // Variant B: InputMask directly in `bscope`; on_validation_change throws during settle_before_input.
    {
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let l = Rc::clone(&log);
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            *cs.borrow_mut() = Some(ctx);
            let (lc, lr, lv, lcmp, ls, lb) = (
                Rc::clone(&l),
                Rc::clone(&l),
                Rc::clone(&l),
                Rc::clone(&l),
                Rc::clone(&l),
                Rc::clone(&l),
            );
            InScopeView {
                scope: bscope,
                inner: in_scope(bscope, move || {
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_change(move |t| lc.borrow_mut().push(format!("chg:{t}")))
                        .on_raw_change(move |t| lr.borrow_mut().push(format!("raw:{t}")))
                        .on_validation_change(move |st| {
                            lv.borrow_mut().push(format!("val:{st:?}"));
                            throw_ui_error("own-val-boom");
                        })
                        .on_complete(move |t| lcmp.borrow_mut().push(format!("cmp:{t}")))
                        .on_submit(move |t| ls.borrow_mut().push(format!("sub:{t}")))
                        .on_blur(move |()| lb.borrow_mut().push("blur".into()))
                        .build()
                }),
            }
        });
        let id = h.find("m");
        send(&mut h, |events, [e1, s, b, e2]| {
            events.push_text_change_with_selection(
                SurfaceId::ROOT,
                id,
                e1,
                "1234",
                TextSelection::collapsed(4),
            );
            events.push_submit(SurfaceId::ROOT, id, s, "s1");
            events.push_blur(SurfaceId::ROOT, id, b);
            events.push_text_change_with_selection(
                SurfaceId::ROOT,
                id,
                e2,
                "123",
                TextSelection::collapsed(3),
            );
        });
        assert!(ctx_slot.borrow().as_ref().expect("ctx").is_tripped_untracked());
        assert_eq!(
            *log.borrow(),
            ["chg:1234", "raw:1234", "val:Complete"],
            "P1-4B: own-boundary fault in settle_before_input must abort on_complete, terminals, and incoming edit"
        );
    }
}

#[test]
fn p1_2_dual_binding_raw_none_write_preserves_memo_and_static_value_proposals() {
    // Repro 1: raw_value(direct None) + value(Memo("123")) with raw_sig.set(None) on edit.
    {
        #[derive(Clone, PartialEq)]
        struct Form {
            phone: String,
        }
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let raw_sig = LocalSignal::new(Option::<String>::None);
            let form = LocalSignal::new(Form {
                phone: "123".into(),
            });
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            *ss.borrow_mut() = Some((raw_sig, form, pat));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            InputMask::builder()
                .test_id("m")
                .pattern(pat)
                .raw_value(raw_sig)
                .value(move || form.get().phone)
                .on_change(move |_| raw_sig.set(None))
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .build()
        });
        let (_raw_sig, form, pat) = (*state_slot.borrow()).expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(
            reports.borrow().is_empty(),
            "P1-2(Memo): unchanged Memo value with raw_sig.set(None) must not emit: {:?}",
            *reports.borrow()
        );
        // Switching pattern before acceptance must NOT treat unchanged "123" as user_owned.
        h.surface.in_root_scope(|| pat.set(MaskPattern::parse("999")));
        h.render();
        assert!(
            reports.borrow().is_empty(),
            "P1-2(Memo): unchanged Memo value must not become user_owned on raw_sig.set(None): {:?}",
            *reports.borrow()
        );
        h.surface.in_root_scope(|| pat.set(MaskPattern::parse("9999")));
        h.render();

        h.surface.in_root_scope(|| {
            form.set(Form {
                phone: "1234".into(),
            })
        });
        h.render();
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("1234".into())],
            "P1-2(Memo): pending proposal must survive inactive raw_sig.set(None)"
        );
    }

    // Repro 2: raw_value(direct None) + value(Static("123")) with raw_sig.set(None) on edit.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let raw_slot = Rc::new(RefCell::new(None));
        let rs = Rc::clone(&raw_slot);
        let mut h = harness(move || {
            let raw_sig = LocalSignal::new(Option::<String>::None);
            *rs.borrow_mut() = Some(raw_sig);
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(raw_sig)
                .value("123")
                .on_change(move |_| raw_sig.set(None))
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .build()
        });
        let raw_sig = raw_slot.borrow().expect("raw_sig");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(reports.borrow().is_empty());

        h.surface.in_root_scope(|| raw_sig.set(Some("1234".into())));
        h.render();
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("1234".into())],
            "P1-2(Static): pending proposal must survive inactive raw_sig.set(None)"
        );
    }
}

#[test]
fn p1_3_frame2_same_validation_state_after_aborted_frame1_delivers_callbacks() {
    // Variant A: Frame 1 mutates editor to Complete("1234"), parks delivery, then faults.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let show = LocalSignal::new(true);
            *ss.borrow_mut() = Some((ctx, show));
            let m_log = Rc::clone(&log);
            (
                InScopeView {
                    scope: child,
                    inner: Show::new(
                        move || show.get(),
                        move || {
                            let (v, c, s) = (
                                Rc::clone(&m_log),
                                Rc::clone(&m_log),
                                Rc::clone(&m_log),
                            );
                            InputMask::builder()
                                .test_id("m")
                                .pattern(MaskPattern::parse("9999"))
                                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                                .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                                .build()
                        },
                    ),
                },
                Node::new().test_id("hide").on_press(move |_| show.set(false)),
                Node::new().test_id("flush").on_press(|_| {
                    let _ = nativeview_reactive::flush();
                }),
                Node::new().test_id("fault_child").on_press(move |_| {
                    in_scope(child, || throw_ui_error("fault-complete-parked"));
                }),
            )
        });
        let (ctx, show) = state_slot.borrow().clone().expect("mounted");
        let (id, hide, flush_btn, fault_child) = (
            h.find("m"),
            h.find("hide"),
            h.find("flush"),
            h.find("fault_child"),
        );
        send(&mut h, |events, [p1, e, s, pf, pfault]| {
            events.push_press(SurfaceId::ROOT, hide, p1, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, e, "1234");
            events.push_submit(SurfaceId::ROOT, id, s, "aborted-s1");
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
            events.push_press(SurfaceId::ROOT, fault_child, pfault, 4.0, 4.0);
        });
        assert!(reports.borrow().is_empty());

        h.surface.in_root_scope(|| {
            show.set(true);
            ctx.clear_errors();
        });
        send(&mut h, |events, [e, s]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "5678");
            events.push_submit(SurfaceId::ROOT, id, s, "f2");
        });
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("5678".into()), Submit("f2".into())],
            "P1-3A: Frame 2 editing to same Complete validation state must still deliver after aborted Frame 1"
        );
    }

    // Variant B: Uncontrolled on_change faults after write_mask mutated editor to Complete("1234").
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let fail_once = Rc::new(Cell::new(true));
        let fo = Rc::clone(&fail_once);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            *cs.borrow_mut() = Some(ctx);
            let (v, c, s) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            InScopeView {
                scope: child,
                inner: in_scope(child, move || {
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_change(move |_| {
                            if fo.replace(false) {
                                throw_ui_error("on-change-fault-after-write");
                            }
                        })
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                        .build()
                }),
            }
        });
        let id = h.find("m");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(reports.borrow().is_empty());

        let ctx = ctx_slot.borrow().clone().expect("ctx");
        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();

        send(&mut h, |events, [e, s]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "5678");
            events.push_submit(SurfaceId::ROOT, id, s, "f2");
        });
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("5678".into()), Submit("f2".into())],
            "P1-3B: Frame 2 after on_change fault must still deliver Complete"
        );
    }
}

#[test]
fn p2_2_panicking_pattern_in_settle_effects_does_not_poison_pre_blur_pattern_settled() {
    // Variant A: pattern_copy.get() panics in settle_effects; recovery must not skip pat_eff.
    {
        let fail_once = Rc::new(Cell::new(false));
        let (fo_pat, fo_btn) = (Rc::clone(&fail_once), Rc::clone(&fail_once));
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            *cs.borrow_mut() = Some(ctx);
            let narrow = LocalSignal::new(false);
            (
                InScopeView {
                    scope: child,
                    inner: in_scope(child, move || {
                        InputMask::builder()
                            .test_id("m")
                            .pattern(Prop::Derived(Box::new(move || {
                                let is_narrow = narrow.get();
                                assert!(!fo_pat.replace(false), "pattern-boom");
                                MaskPattern::parse(if is_narrow { "99" } else { "9999" })
                            })))
                            .default_value("1234")
                            .build()
                    }),
                },
                Node::new().test_id("sw").on_press(move |_| {
                    fo_btn.set(true);
                    narrow.set(true);
                }),
            )
        });
        let (id, sw) = (h.find("m"), h.find("sw"));
        send(&mut h, |events, [p, e]| {
            events.push_press(SurfaceId::ROOT, sw, p, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, e, "123");
        });
        let ctx = ctx_slot.borrow().clone().expect("ctx");
        assert!(ctx.is_tripped_untracked(), "P2-2A: pattern panic must trip ErrorContext");
        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        assert_eq!(field(&h).0, "12", "P2-2A: pat_eff must not be skipped after panic");
    }

    // Variant B: apply_parent panics in settle_effects; recovery must not skip reconcile_effect.
    {
        let fail_once = Rc::new(Cell::new(false));
        let (fo_pat, fo_btn) = (Rc::clone(&fail_once), Rc::clone(&fail_once));
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let mut h = harness(move || {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            *cs.borrow_mut() = Some(ctx);
            let model = LocalSignal::new("1234".to_owned());
            (
                InScopeView {
                    scope: child,
                    inner: in_scope(child, move || {
                        InputMask::builder()
                            .test_id("m")
                            .pattern(Prop::Derived(Box::new(move || {
                                assert!(!fo_pat.replace(false), "apply-parent-boom");
                                MaskPattern::parse("9999")
                            })))
                            .raw_value(model)
                            .build()
                    }),
                },
                Node::new().test_id("sw").on_press(move |_| {
                    fo_btn.set(true);
                    model.set("56".into());
                }),
            )
        });
        let (id, sw) = (h.find("m"), h.find("sw"));
        send(&mut h, |events, [p, e]| {
            events.push_press(SurfaceId::ROOT, sw, p, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, e, "123");
        });
        let ctx = ctx_slot.borrow().clone().expect("ctx");
        assert!(ctx.is_tripped_untracked(), "P2-2B: apply_parent panic must trip ErrorContext");
        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        assert_eq!(field(&h).0, "56", "P2-2B: reconcile_effect must not be skipped after panic");
    }
}
