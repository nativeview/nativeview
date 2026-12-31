//! Pass 28 adversarial review fixes (F1-F3, F5-F6): non-unwinding `throw_ui_error()` inside
//! `settle_before_input` (F1) and `on_change` (F2), inactive `raw_value(None)` writes not refuting
//! active `value` bindings (F3), fault-epoch invalidation of hooks parked in
//! `payload_resume_callbacks` (F5), and `deliver_hook_gen` advancement across `schedule_change_flush`
//! and `clear_aborted_batch` (F6).
use super::*;
use nativeview_reactive::{
    ErrorContext, ScopeId, create_child_scope, current_scope_id, in_scope,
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
fn f1_non_unwinding_throw_ui_error_in_settle_before_input_aborts_terminals_and_incoming_edit() {
    // Variant A: on_validation_change throws non-unwinding error during settle_before_input.
    {
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let l = Rc::clone(&log);
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let throw_once = Rc::new(Cell::new(false));
        let to = Rc::clone(&throw_once);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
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
                scope: child,
                inner: in_scope(child, move || {
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_change(move |t: String| lc.borrow_mut().push(format!("chg:{t}")))
                        .on_raw_change(move |t: String| lr.borrow_mut().push(format!("raw:{t}")))
                        .on_validation_change(move |st| {
                            lv.borrow_mut().push(format!("val:{st:?}"));
                            if st == MaskValidationState::Complete && !to.replace(true) {
                                throw_ui_error("settle-val-boom");
                            }
                        })
                        .on_complete(move |t| lcmp.borrow_mut().push(format!("cmp:{t}")))
                        .on_submit(move |t| ls.borrow_mut().push(format!("sub:{t}")))
                        .on_blur(move |()| lb.borrow_mut().push("blur".into()))
                        .build()
                }),
            }
        });
        let ctx = ctx_slot.borrow().clone().expect("ctx");
        let id = h.find("m");
        send(&mut h, |events, [e1, s1, b1, e2]| {
            events.push_text_change(SurfaceId::ROOT, id, e1, "1234");
            events.push_submit(SurfaceId::ROOT, id, s1, "s1");
            events.push_blur(SurfaceId::ROOT, id, b1);
            events.push_text_change(SurfaceId::ROOT, id, e2, "123");
        });
        assert!(ctx.is_tripped_untracked(), "F1-A: throw_ui_error must trip ErrorContext");
        assert_eq!(
            *log.borrow(),
            ["chg:1234", "raw:1234", "val:Complete"],
            "F1-A: fault in settle_before_input deliver must abort Submit, Blur, and incoming Change"
        );

        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        log.borrow_mut().clear();

        send(&mut h, |events, [b]| events.push_blur(SurfaceId::ROOT, id, b));
        assert_eq!(*log.borrow(), ["blur"], "F1-A: Frame 2 must be clean");
    }

    // Variant B: on_submit throws non-unwinding error during settle_before_input.
    {
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let l = Rc::clone(&log);
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let throw_once = Rc::new(Cell::new(false));
        let to = Rc::clone(&throw_once);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            *cs.borrow_mut() = Some(ctx);
            let (lc, ls, lb) = (Rc::clone(&l), Rc::clone(&l), Rc::clone(&l));
            InScopeView {
                scope: child,
                inner: in_scope(child, move || {
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_change(move |t: String| lc.borrow_mut().push(format!("chg:{t}")))
                        .on_submit(move |t| {
                            ls.borrow_mut().push(format!("sub:{t}"));
                            if !to.replace(true) {
                                throw_ui_error("settle-sub-boom");
                            }
                        })
                        .on_blur(move |()| lb.borrow_mut().push("blur".into()))
                        .build()
                }),
            }
        });
        let ctx = ctx_slot.borrow().clone().expect("ctx");
        let id = h.find("m");
        send(&mut h, |events, [e1, s1, b1, e2]| {
            events.push_text_change(SurfaceId::ROOT, id, e1, "12");
            events.push_submit(SurfaceId::ROOT, id, s1, "s1");
            events.push_blur(SurfaceId::ROOT, id, b1);
            events.push_text_change(SurfaceId::ROOT, id, e2, "123");
        });
        assert!(ctx.is_tripped_untracked(), "F1-B: throw_ui_error must trip ErrorContext");
        assert_eq!(
            *log.borrow(),
            ["chg:12", "sub:s1"],
            "F1-B: fault in settle_before_input Submit must abort Blur and incoming Change"
        );

        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        log.borrow_mut().clear();

        send(&mut h, |events, [b]| events.push_blur(SurfaceId::ROOT, id, b));
        assert_eq!(*log.borrow(), ["blur"], "F1-B: Frame 2 must be clean");
    }
}

#[test]
fn f2_non_unwinding_throw_ui_error_in_on_change_skips_on_raw_change_and_clears_pending_edits() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let l = Rc::clone(&log);
    let state_slot = Rc::new(RefCell::new(None));
    let ss = Rc::clone(&state_slot);
    let throw_once = Rc::new(Cell::new(false));
    let to = Rc::clone(&throw_once);
    let mut h = harness(move || {
        let root = current_scope_id();
        let bscope = create_child_scope(root).expect("bscope");
        let ctx = ErrorContext::new_in_scope(bscope);
        provide_context_in_scope(bscope, ctx.clone());
        let child = create_child_scope(bscope).expect("child");
        let model = LocalSignal::new(String::new());
        *ss.borrow_mut() = Some((ctx, model));
        let (lc, lr, lv, lcmp) = (Rc::clone(&l), Rc::clone(&l), Rc::clone(&l), Rc::clone(&l));
        InScopeView {
            scope: child,
            inner: in_scope(child, move || {
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(model)
                    .on_change(move |t: String| {
                        lc.borrow_mut().push(format!("chg:{t}"));
                        if !to.replace(true) {
                            throw_ui_error("on-change-boom");
                        }
                    })
                    .on_raw_change(move |t: String| lr.borrow_mut().push(format!("raw:{t}")))
                    .on_validation_change(move |st| lv.borrow_mut().push(format!("val:{st:?}")))
                    .on_complete(move |t| lcmp.borrow_mut().push(format!("cmp:{t}")))
                    .build()
            }),
        }
    });
    let (ctx, model) = state_slot.borrow().clone().expect("mounted");
    let id = h.find("m");
    send(&mut h, |events, [e]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
    });
    assert!(ctx.is_tripped_untracked(), "F2: throw_ui_error must trip ErrorContext");
    assert_eq!(
        *log.borrow(),
        ["chg:1234"],
        "F2: on_raw_change must not run after non-unwinding throw_ui_error in on_change"
    );

    h.surface.in_root_scope(|| ctx.clear_errors());
    h.render();
    log.borrow_mut().clear();

    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    assert!(
        log.borrow().is_empty(),
        "F2: programmatic model.set after recovery must not match aborted Frame-1 pending_edits: {:?}",
        *log.borrow()
    );
}

#[test]
fn f3_dual_binding_inactive_raw_none_write_does_not_refuse_active_value() {
    // Variant A: [TextChange("1234"), press(raw_sig.set(None))], next tick val_sig.set("1234")
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let raw_sig = LocalSignal::new(Option::<String>::None);
            let val_sig = LocalSignal::new("123".to_owned());
            slot.set(Some(val_sig));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            (
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(raw_sig)
                    .value(val_sig)
                    .on_change(|_: String| {})
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .build(),
                Node::new()
                    .test_id("touch_raw")
                    .on_press(move |_| raw_sig.set(None)),
            )
        });
        let val_sig = out.get().expect("val_sig");
        let (id, touch_raw) = (h.find("m"), h.find("touch_raw"));
        send(&mut h, |events, [e, p]| {
            events.push_text_change_with_selection(
                SurfaceId::ROOT,
                id,
                e,
                "1234",
                TextSelection::collapsed(4),
            );
            events.push_press(SurfaceId::ROOT, touch_raw, p, 4.0, 4.0);
        });
        h.render();
        reports.borrow_mut().clear();

        h.surface.in_root_scope(|| val_sig.set("1234".into()));
        h.render();
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("1234".into())],
            "F3-A: inactive raw_sig.set(None) must not refute active value proposal"
        );
    }

    // Variant B (pre_blur_settled): [press(val_sig.set("12")), TextChange("123"), press(raw_sig.set(None))]
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let raw_sig = LocalSignal::new(Option::<String>::None);
            let val_sig = LocalSignal::new("1".to_owned());
            slot.set(Some(val_sig));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            (
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(raw_sig)
                    .value(val_sig)
                    .on_change(|_: String| {})
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .build(),
                Node::new()
                    .test_id("set12")
                    .on_press(move |_| val_sig.set("12".into())),
                Node::new()
                    .test_id("touch_raw")
                    .on_press(move |_| raw_sig.set(None)),
            )
        });
        let val_sig = out.get().expect("val_sig");
        let (id, set12, touch_raw) = (h.find("m"), h.find("set12"), h.find("touch_raw"));
        send(&mut h, |events, [p1, e, p2]| {
            events.push_press(SurfaceId::ROOT, set12, p1, 4.0, 4.0);
            events.push_text_change_with_selection(
                SurfaceId::ROOT,
                id,
                e,
                "123",
                TextSelection::collapsed(3),
            );
            events.push_press(SurfaceId::ROOT, touch_raw, p2, 4.0, 4.0);
        });
        h.render();
        reports.borrow_mut().clear();

        h.surface.in_root_scope(|| val_sig.set("123".into()));
        h.render();
        assert_eq!(
            *reports.borrow(),
            [THREE],
            "F3-B: pre_blur_settled must not lose proposal when inactive raw_sig.set(None) runs"
        );
    }
}

#[test]
fn f5_parked_payload_resume_callbacks_discarded_when_scope_faulted_while_parked() {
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
        *ss.borrow_mut() = Some((ctx, show, child));
        let m_log = Rc::clone(&log);
        (
            InScopeView {
                scope: child,
                inner: Show::new(
                    move || show.get(),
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
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                            .on_blur(move |()| b.borrow_mut().push(Blur))
                            .build()
                    },
                ),
            },
            Node::new().test_id("hide").on_press(move |_| show.set(false)),
            Node::new().test_id("flush").on_press(|_| {
                let _ = nativeview_reactive::flush();
            }),
            Node::new().test_id("fault_child").on_press(move |_| {
                in_scope(child, || throw_ui_error("fault-while-parked"));
            }),
        )
    });
    let (ctx, show, _child) = state_slot.borrow().clone().expect("mounted");
    let (id, hide, flush_btn, fault_child) = (
        h.find("m"),
        h.find("hide"),
        h.find("flush"),
        h.find("fault_child"),
    );
    send(&mut h, |events, [p1, e, s, pf, pfault]| {
        events.push_press(SurfaceId::ROOT, hide, p1, 4.0, 4.0);
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        events.push_submit(SurfaceId::ROOT, id, s, "s1");
        events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        events.push_press(SurfaceId::ROOT, fault_child, pfault, 4.0, 4.0);
    });
    assert!(ctx.is_tripped_untracked(), "F5: child scope must be faulted while parked");
    assert!(reports.borrow().is_empty(), "F5: nothing should fire while parked/faulted");

    h.surface.in_root_scope(|| {
        show.set(true);
        ctx.clear_errors();
    });
    h.render();
    assert!(
        reports.borrow().is_empty(),
        "F5: parked Frame-1 callbacks must not resurrect after scope fault + recovery: {:?}",
        *reports.borrow()
    );

    send(&mut h, |events, [s, b]| {
        events.push_submit(SurfaceId::ROOT, id, s, "ok");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert_eq!(
        *reports.borrow(),
        [Submit("ok".into()), Blur],
        "F5: fresh Frame 2 terminals must work cleanly after discarding parked callbacks"
    );

    // Variant B: Frame 2 input dispatched right after `clear_errors()` BEFORE `h.render()` must
    // purge parked Frame-1 callbacks + queued terminals instead of running them before Frame 2.
    reports.borrow_mut().clear();
    send(&mut h, |events, [p1, e, s, pf, pfault]| {
        events.push_press(SurfaceId::ROOT, hide, p1, 4.0, 4.0);
        events.push_text_change(SurfaceId::ROOT, id, e, "12");
        events.push_submit(SurfaceId::ROOT, id, s, "aborted-s1");
        events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        events.push_press(SurfaceId::ROOT, fault_child, pfault, 4.0, 4.0);
    });
    assert!(ctx.is_tripped_untracked(), "F5-B: scope must fault while parked");
    assert!(reports.borrow().is_empty());

    h.surface.in_root_scope(|| {
        show.set(true);
        ctx.clear_errors();
    });
    // No `h.render()` in between: dispatch Frame 2 directly!
    send(&mut h, |events, [e, s]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "5678");
        events.push_submit(SurfaceId::ROOT, id, s, "frame2-s2");
    });
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("5678".into()), Submit("frame2-s2".into())],
        "F5-B: Frame 2 arriving before h.render() must purge parked Frame-1 callbacks and run only Frame 2"
    );
}

#[test]
fn f6_schedule_change_flush_and_abort_bump_deliver_hook_gen() {
    // Schedule Deliver(gen1) via settle_before_input on a no-op edit, then supersede with Change("1234")
    // (schedule_change_flush bumps deliver_hook_gen), then fault a later Deliver on scope fault and
    // verify Deliver(gen1) never interferes with ChangeFlush or Frame 2.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(model)
                .on_raw_change(move |t: String| {
                    if t == "1234" {
                        model.set(t);
                    }
                })
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .build(),
            Node::new()
                .test_id("accept12")
                .on_press(move |_| model.set("12".into())),
        )
    });
    h.change_text_with_selection("m", "12", TextSelection::collapsed(2));
    let (id, accept12) = (h.find("m"), h.find("accept12"));
    send(&mut h, |events, [p, noop, e]| {
        events.push_press(SurfaceId::ROOT, accept12, p, 4.0, 4.0);
        events.push_text_change(SurfaceId::ROOT, id, noop, "12x");
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
    });
    assert_eq!(
        *reports.borrow(),
        [
            Validation(MaskValidationState::Incomplete { filled: 2, total: 4 }),
            DONE,
            Complete("1234".into()),
        ],
        "F6: ChangeFlush superseding Deliver(gen1) must deliver cleanly"
    );
}
