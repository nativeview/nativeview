//! Pass 27 adversarial review fixes (F1-F5): untracked `direct_versions` for `SharedSignalHandle`
//! (F1), RAII `Deliver` hook guards on scope fault / `MAX_FLUSH_ROUNDS` (F2), generation-tagged
//! `ChangeFlush` hooks surviving `settle_before_input` (F3), `(dc, direct_version)` keying on
//! `pre_blur_settled` / `refused_parent` for Wave-1 sibling refusals after `raw_value(Some->None)`
//! (F4), and non-unwinding `throw_ui_error()` in `on_validation_change` cancelling `on_complete`
//! and queued terminals (F5).
use super::*;
use nativeview_reactive::{
    ErrorContext, ScopeId, SharedSignal, create_child_scope, create_effect, current_scope_id,
    in_scope, provide_context_in_scope, throw_ui_error, use_shared_signal,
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
fn f1_shared_handle_direct_versions_never_leaks_subscription_to_inactive_value() {
    let raw_shared = SharedSignal::new(Some(String::new()));
    let val_shared = SharedSignal::new(String::new());
    let raw_in = raw_shared.clone();
    let val_in = val_shared.clone();
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let raw_h = use_shared_signal(&raw_in);
        let val_h = use_shared_signal(&val_in);
        let pat = LocalSignal::new(MaskPattern::parse("999"));
        slot.set(Some((raw_h.clone(), val_h.clone(), pat)));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(Prop::Derived(Box::new(move || pat.get())))
            .raw_value(raw_h)
            .value(val_h)
            .on_raw_change(|_: String| {})
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .build()
    });
    let (raw_h, val_h, pat) = out.take().expect("mounted");

    // Paste "1234" under "999" -> deferred proposal "123", stashes Replay("1234").
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    // Parent accepts "123" and switches to "9999" -> Wave 1 reconcile runs replay_now() -> emit_result -> direct_versions().
    h.surface.in_root_scope(|| {
        raw_h.set(Some("123".into()));
        pat.set(MaskPattern::parse("9999"));
    });
    h.render();
    reports.borrow_mut().clear();

    // Mutate ONLY inactive `val_h` -> must NOT trigger reconcile_effect or wipe pending "1234"!
    h.surface.in_root_scope(|| val_h.set("touched-inactive".into()));
    h.render();

    h.surface.in_root_scope(|| raw_h.set(Some("1234".into())));
    h.render();
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into())],
        "F1: inactive SharedSignalHandle mutation must not wipe pending replay proposal"
    );
}

#[test]
fn f2_guarded_deliver_hooks_clear_accepted_on_scope_fault_and_max_flush_rounds() {
    // Repro A: Mask A on_complete sets boom=true -> Mask B yields in deliver_now_or_defer_payload ->
    // Wave 2 faults Mask B's scope -> Round 2 drops yield hook -> recover -> Frame 2 Submit+Blur work.
    {
        let log_b = Rc::new(RefCell::new(Vec::new()));
        let lb = Rc::clone(&log_b);
        let state_slot = Rc::new(RefCell::new(None));
        let ss = Rc::clone(&state_slot);
        let mut h = harness(move || {
            let root = current_scope_id();
            let bscope = create_child_scope(root).expect("bscope");
            let ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let boom = LocalSignal::new(false);
            *ss.borrow_mut() = Some((ctx, boom));
            in_scope(child, move || {
                create_effect(move || {
                    assert!(!boom.get(), "f2a-boom");
                });
            });
            let (vb, cb, sb, bb) = (
                Rc::clone(&lb),
                Rc::clone(&lb),
                Rc::clone(&lb),
                Rc::clone(&lb),
            );
            (
                InputMask::builder()
                    .test_id("a")
                    .pattern(MaskPattern::parse("9999"))
                    .on_complete(move |_| boom.set(true))
                    .build(),
                InScopeView {
                    scope: child,
                    inner: InputMask::builder()
                        .test_id("b")
                        .pattern(MaskPattern::parse("9999"))
                        .on_validation_change(move |st| vb.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| cb.borrow_mut().push(Complete(t)))
                        .on_submit(move |t| sb.borrow_mut().push(Submit(t)))
                        .on_blur(move |()| bb.borrow_mut().push(Blur))
                        .build(),
                },
            )
        });
        let (ctx, boom) = state_slot.borrow().clone().expect("mounted");
        let (id_a, id_b) = (h.find("a"), h.find("b"));
        send(&mut h, |events, [ea, eb]| {
            events.push_text_change(SurfaceId::ROOT, id_a, ea, "1234");
            events.push_text_change(SurfaceId::ROOT, id_b, eb, "123");
        });
        assert!(ctx.is_tripped_untracked(), "F2-A: boom must trip ErrorContext");

        h.surface.in_root_scope(|| {
            boom.set(false);
            ctx.clear_errors();
        });
        h.render();
        log_b.borrow_mut().clear();

        send(&mut h, |events, [s, b]| {
            events.push_submit(SurfaceId::ROOT, id_b, s, "frame2");
            events.push_blur(SurfaceId::ROOT, id_b, b);
        });
        assert_eq!(
            *log_b.borrow(),
            [Submit("frame2".into()), Blur],
            "F2-A: Frame 2 terminals must not deadlock on stale v.accepted"
        );
    }

    // Repro B: pattern update on Round 16 triggers schedule_deliver dropped by MAX_FLUSH_ROUNDS ->
    // Frame 2 Submit+Blur must not deadlock on stale v.accepted.
    {
        let log_b = Rc::new(RefCell::new(Vec::new()));
        let lb = Rc::clone(&log_b);
        let mut h = harness(move || {
            let model_a = LocalSignal::new(String::new());
            let pat_b = LocalSignal::new(MaskPattern::parse("9999"));
            let submits_a = LocalSignal::new(0usize);
            let (vb, cb, sb, bb) = (
                Rc::clone(&lb),
                Rc::clone(&lb),
                Rc::clone(&lb),
                Rc::clone(&lb),
            );
            (
                InputMask::builder()
                    .test_id("a")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(model_a)
                    .on_raw_change(move |t: String| model_a.set(t))
                    .on_submit(move |t: String| {
                        let n = submits_a.get() + 1;
                        submits_a.set(n);
                        model_a.set(t);
                        if n == 15 {
                            pat_b.set(MaskPattern::parse("999"));
                        }
                    })
                    .build(),
                InputMask::builder()
                    .test_id("b")
                    .pattern(Prop::Derived(Box::new(move || pat_b.get())))
                    .on_validation_change(move |st| vb.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| cb.borrow_mut().push(Complete(t)))
                    .on_submit(move |t| sb.borrow_mut().push(Submit(t)))
                    .on_blur(move |()| bb.borrow_mut().push(Blur))
                    .build(),
            )
        });
        let (id_a, id_b) = (h.find("a"), h.find("b"));
        h.change_text_with_selection("b", "123", TextSelection::collapsed(3));
        log_b.borrow_mut().clear();

        send(&mut h, |events, toks: [_; 18]| {
            events.push_text_change(SurfaceId::ROOT, id_a, toks[0], "123");
            for tok in &toks[1..18] {
                events.push_submit(SurfaceId::ROOT, id_a, *tok, "123");
            }
        });
        h.render();
        log_b.borrow_mut().clear();

        send(&mut h, |events, [s, b]| {
            events.push_submit(SurfaceId::ROOT, id_b, s, "frame2");
            events.push_blur(SurfaceId::ROOT, id_b, b);
        });
        assert_eq!(
            *log_b.borrow(),
            [Submit("frame2".into()), Blur],
            "F2-B: MAX_FLUSH_ROUNDS drop of schedule_deliver must clear stale v.accepted"
        );
    }
}

#[test]
fn f3_stale_change_flush_hook_after_settle_before_input_does_not_overtake_intervening_mask() {
    let log_a = Rc::new(RefCell::new(Vec::new()));
    let log_b = Rc::new(RefCell::new(Vec::new()));
    let la = Rc::clone(&log_a);
    let lb = Rc::clone(&log_b);
    let mut h = harness(move || {
        let show_a = LocalSignal::new(true);
        let la_in = Rc::clone(&la);
        let (vb, cb) = (Rc::clone(&lb), Rc::clone(&lb));
        (
            Show::new(
                move || show_a.get(),
                move || {
                    let (va, ca, sa) = (
                        Rc::clone(&la_in),
                        Rc::clone(&la_in),
                        Rc::clone(&la_in),
                    );
                    InputMask::builder()
                        .test_id("a")
                        .pattern(MaskPattern::parse("9999"))
                        .on_validation_change(move |st| va.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| ca.borrow_mut().push(Complete(t)))
                        .on_submit(move |t| sa.borrow_mut().push(Submit(t)))
                        .build()
                },
            ),
            InputMask::builder()
                .test_id("b")
                .pattern(MaskPattern::parse("9999"))
                .on_validation_change(move |st| vb.borrow_mut().push(Validation(st)))
                .on_complete(move |t| {
                    cb.borrow_mut().push(Complete(t));
                    show_a.set(false);
                })
                .build(),
        )
    });
    let (id_a, id_b) = (h.find("a"), h.find("b"));
    send(&mut h, |events, [e1, s1, eb, e2]| {
        events.push_text_change(SurfaceId::ROOT, id_a, e1, "12");
        events.push_submit(SurfaceId::ROOT, id_a, s1, "s1");
        events.push_text_change(SurfaceId::ROOT, id_b, eb, "5678");
        events.push_text_change(SurfaceId::ROOT, id_a, e2, "1234");
    });
    h.render();
    assert_eq!(*log_b.borrow(), [DONE, Complete("5678".into())], "F3 mask B");
    assert_eq!(
        *log_a.borrow(),
        [
            Validation(MaskValidationState::Incomplete { filled: 2, total: 4 }),
            Submit("s1".into()),
        ],
        "F3 mask A stale ChangeFlush hook must not deliver Event 4 ahead of Mask B"
    );
}

#[test]
fn f4_same_batch_raw_some_to_none_wave1_sibling_refusal_cancels_next_tick_proposal() {
    for post_change_press in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let raw_sig = LocalSignal::new(Some("123".to_owned()));
            let val_sig = LocalSignal::new("123".to_owned());
            let trigger_refuse = LocalSignal::new(false);
            slot.set(Some(val_sig));
            // Earlier sibling effect registered BEFORE InputMask (runs before reconcile_effect in Wave 1).
            create_effect(move || {
                if trigger_refuse.get() {
                    val_sig.set("123".into());
                }
            });
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            (
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(raw_sig)
                    .value(val_sig)
                    .on_change(move |_: String| {
                        if !post_change_press {
                            trigger_refuse.set(true);
                        }
                    })
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .build(),
                Node::new()
                    .test_id("drop_raw")
                    .on_press(move |_| raw_sig.set(None)),
                Node::new()
                    .test_id("refuse_val")
                    .on_press(move |_| val_sig.set("123".into())),
            )
        });
        let val_sig = out.get().expect("val_sig");
        let (id, drop_raw, refuse_val) = (h.find("m"), h.find("drop_raw"), h.find("refuse_val"));
        if post_change_press {
            send(&mut h, |events, [p1, e, p2]| {
                events.push_press(SurfaceId::ROOT, drop_raw, p1, 4.0, 4.0);
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e,
                    "1234",
                    TextSelection::collapsed(4),
                );
                events.push_press(SurfaceId::ROOT, refuse_val, p2, 4.0, 4.0);
            });
        } else {
            send(&mut h, |events, [p1, e]| {
                events.push_press(SurfaceId::ROOT, drop_raw, p1, 4.0, 4.0);
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e,
                    "1234",
                    TextSelection::collapsed(4),
                );
            });
        }
        h.render();
        reports.borrow_mut().clear();

        h.surface.in_root_scope(|| val_sig.set("1234".into()));
        h.render();
        assert!(
            reports.borrow().is_empty(),
            "F4 post_change_press={post_change_press}: Wave-1/post-change val refusal must cancel pending 1234: {:?}",
            *reports.borrow()
        );
    }
}

#[test]
fn f5_non_unwinding_throw_ui_error_in_on_validation_change_cancels_on_complete_and_terminals() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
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
        let (v, c, s, b) = (
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
        );
        InScopeView {
            scope: child,
            inner: in_scope(child, move || {
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .on_validation_change(move |st| {
                        v.borrow_mut().push(Validation(st));
                        if !to.replace(true) {
                            throw_ui_error("non-unwinding-boom");
                        }
                    })
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                    .on_blur(move |()| b.borrow_mut().push(Blur))
                    .build()
            }),
        }
    });
    let ctx = ctx_slot.borrow().clone().expect("ctx");
    let id = h.find("m");
    send(&mut h, |events, [e, s]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        events.push_submit(SurfaceId::ROOT, id, s, "after");
    });
    assert!(ctx.is_tripped_untracked(), "F5: throw_ui_error must trip ErrorContext");
    assert_eq!(
        *reports.borrow(),
        [DONE],
        "F5: on_complete and Submit must not run after non-unwinding throw_ui_error"
    );

    h.surface.in_root_scope(|| ctx.clear_errors());
    h.render();
    reports.borrow_mut().clear();

    send(&mut h, |events, [b]| events.push_blur(SurfaceId::ROOT, id, b));
    assert_eq!(
        *reports.borrow(),
        [Blur],
        "F5: Frame 2 after recovery must emit only fresh Blur without stale Frame-1 Submit"
    );
}
