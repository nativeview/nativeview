//! Pass 26 adversarial review fixes (F1, F3, F4, F5b, F6, F7, F8): post-borrow `post_mount_hooks`
//! drop on `MAX_FLUSH_ROUNDS` (F1), `in_change_flush` guards on `deliver_now_or_defer_payload` and
//! `run_terminal_round1` (F3), RAII `ChangeFlush` guard on faulted scopes (F4), faulted
//! `payload_resume` recovery (F5b), Round-1 `deliver` yielding for cross-mask causal unmounts (F6),
//! dual-binding `raw_value(Some -> None)` explicit `value` refusal (F7), and unwind cleanup of
//! aborted Frame-1 queues on panics inside `deliver()` / `deliver_ime` (F8).
use super::*;
use nativeview_reactive::{
    ErrorContext, ScopeId, create_child_scope, create_effect, current_scope_id, in_scope,
    provide_context_in_scope,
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

#[derive(Clone, Default, PartialEq)]
struct FormData {
    opt_raw: Option<String>,
    other: usize,
}

#[test]
fn f1_max_flush_rounds_dropping_armed_pump_flag_guard_does_not_panic() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        let (v, c, s, b) = (
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
        );
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(model)
            .on_raw_change(move |t: String| model.set(t))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .on_submit(move |t: String| {
                s.borrow_mut().push(Submit(t.clone()));
                model.set(t);
            })
            .on_blur(move |()| b.borrow_mut().push(Blur))
            .build()
    });
    let id = h.find("m");
    send(&mut h, |events, toks: [_; 18]| {
        events.push_text_change(SurfaceId::ROOT, id, toks[0], "123");
        for tok in &toks[1..18] {
            events.push_submit(SurfaceId::ROOT, id, *tok, "123");
        }
    });
    h.render();
    assert!(
        reports.borrow().iter().any(|r| matches!(r, Submit(_))),
        "F1: Frame 1 must complete without RefCell borrow panic"
    );

    reports.borrow_mut().clear();
    send(&mut h, |events, [e, s, b]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        events.push_submit(SurfaceId::ROOT, id, s, "ok");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into()), Submit("ok".into()), Blur],
        "F1: Frame 2 must stay live after MAX_FLUSH_ROUNDS drop"
    );
}

#[test]
fn f3_deliver_and_terminal_round1_respect_active_in_change_flush() {
    // Repro A: Hook 0 deliver_now_or_defer_payload must yield to Hook 1 finish_change_flush_and_deliver.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new(String::new());
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c, s) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .raw_value(model)
                            .on_raw_change(move |t: String| match t.as_str() {
                                "12" => {}
                                "123" => {
                                    model.set(t);
                                    show.set(false);
                                }
                                _ => {
                                    model.set(t);
                                    show.set(true);
                                }
                            })
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .on_submit(move |t| {
                                s.borrow_mut().push(Submit(t));
                                show.set(false);
                            })
                            .build()
                    },
                ),
                Node::new()
                    .test_id("accept12")
                    .on_press(move |_| model.set("12".into())),
            )
        });
        h.change_text_with_selection("m", "12", TextSelection::collapsed(2));
        let (id, accept12) = (h.find("m"), h.find("accept12"));
        send(&mut h, |events, [p, e1, s, e2]| {
            events.push_press(SurfaceId::ROOT, accept12, p, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, e1, "123");
            events.push_submit(SurfaceId::ROOT, id, s, "mid");
            events.push_text_change(SurfaceId::ROOT, id, e2, "1234");
        });
        h.render();
        assert_eq!(
            *reports.borrow(),
            [
                Validation(MaskValidationState::Incomplete { filled: 2, total: 4 }),
                THREE,
                Submit("mid".into()),
            ],
            "F3-A: Hook 0 deliver must not bypass finish_change_flush_and_deliver"
        );
    }

    // Repro B: run_terminal_round1 must not fire deliver_ime while Wave 1 replay set in_change_flush + show=false.
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new(String::new());
            let pat = LocalSignal::new(MaskPattern::parse("999"));
            slot.set(Some((model, pat)));
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c, s) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(Prop::Derived(Box::new(move || pat.get())))
                            .raw_value(model)
                            .on_raw_change(move |t: String| {
                                if t == "1234" {
                                    model.set(t);
                                    show.set(false);
                                }
                            })
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                            .build()
                    },
                ),
                Node::new().test_id("flush").on_press(|_| {
                    let _ = nativeview_reactive::flush();
                }),
            )
        });
        let (model, pat) = out.get().expect("mounted");
        // Deferred paste "1234" under "999" -> emits "123", stashes Replay("1234").
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        let (id, flush_btn) = (h.find("m"), h.find("flush"));
        send(&mut h, |events, [start]| {
            events.push_composition(SurfaceId::ROOT, id, start, TextInputEvent::CompositionStart, "");
        });
        h.surface.in_root_scope(|| {
            model.set("123".into());
            pat.set(MaskPattern::parse("9999"));
        });
        h.render();
        assert!(reports.borrow().is_empty());

        send(&mut h, |events, [s, end, pf]| {
            events.push_submit(SurfaceId::ROOT, id, s, "mid");
            events.push_composition(SurfaceId::ROOT, id, end, TextInputEvent::CompositionEnd, "");
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        });
        h.render();
        assert!(
            reports.borrow().is_empty(),
            "F3-B: run_terminal_round1 must not fire deliver_ime when replay set in_change_flush+show=false: {:?}",
            *reports.borrow()
        );
    }
}

#[test]
fn f4_faulted_scope_dropping_change_flush_hook_does_not_wedge_in_change_flush() {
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
        let boom = LocalSignal::new(false);
        *ss.borrow_mut() = Some((ctx, boom));
        in_scope(child, move || {
            create_effect(move || {
                assert!(!boom.get(), "sibling-boom");
            });
        });
        let (v, c, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        InScopeView {
            scope: child,
            inner: InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_change(move |t: String| {
                    if t == "123" {
                        boom.set(true);
                    }
                })
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build(),
        }
    });
    let (ctx, boom) = state_slot.borrow().clone().expect("mounted");
    let id = h.find("m");
    h.change_text_with_selection("m", "123", TextSelection::collapsed(3));
    assert!(ctx.is_tripped_untracked(), "F4: sibling panic must trip ErrorContext");

    h.surface.in_root_scope(|| {
        boom.set(false);
        ctx.clear_errors();
    });
    h.render();
    reports.borrow_mut().clear();

    send(&mut h, |events, [e, b]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into()), Blur],
        "F4: Frame 2 must not wedge after faulted scope dropped change flush hook"
    );
}

#[test]
fn f5b_faulted_payload_resume_effect_recovers_after_clear_errors() {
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
        let boom = LocalSignal::new(false);
        *ss.borrow_mut() = Some((ctx, boom));
        in_scope(child, move || {
            create_effect(move || {
                assert!(!boom.get(), "f5b-boom");
            });
        });
        let m_log = Rc::clone(&log);
        (
            InScopeView {
                scope: child,
                inner: Show::new(
                    move || show.get(),
                    move || {
                        let (s, b) = (Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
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
            Node::new().test_id("reopen_boom").on_press(move |_| {
                show.set(true);
                boom.set(true);
            }),
        )
    });
    let (ctx, boom) = state_slot.borrow().clone().expect("mounted");
    let (id, hide, flush_btn, reopen_boom) = (
        h.find("m"),
        h.find("hide"),
        h.find("flush"),
        h.find("reopen_boom"),
    );
    send(&mut h, |events, [p1, b, pf, p2]| {
        events.push_press(SurfaceId::ROOT, hide, p1, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, b);
        events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        events.push_press(SurfaceId::ROOT, reopen_boom, p2, 4.0, 4.0);
    });
    h.render();
    assert!(ctx.is_tripped_untracked());

    h.surface.in_root_scope(|| {
        boom.set(false);
        ctx.clear_errors();
    });
    h.render();
    reports.borrow_mut().clear();

    send(&mut h, |events, [s, b]| {
        events.push_submit(SurfaceId::ROOT, id, s, "ok");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert_eq!(
        *reports.borrow(),
        [Submit("ok".into()), Blur],
        "F5b: payload_resume effect must recover after clear_errors"
    );
}

#[test]
fn f6_round1_deliver_yields_when_earlier_mask_callback_unmounts_second_mask() {
    let log_a = Rc::new(RefCell::new(Vec::new()));
    let log_b = Rc::new(RefCell::new(Vec::new()));
    let la = Rc::clone(&log_a);
    let lb = Rc::clone(&log_b);
    let mut h = harness(move || {
        let show_b = LocalSignal::new(true);
        let (va, ca) = (Rc::clone(&la), Rc::clone(&la));
        let lb_in = Rc::clone(&lb);
        (
            InputMask::builder()
                .test_id("a")
                .pattern(MaskPattern::parse("9999"))
                .on_validation_change(move |st| va.borrow_mut().push(Validation(st)))
                .on_complete(move |t| {
                    ca.borrow_mut().push(Complete(t));
                    show_b.set(false);
                })
                .build(),
            Show::new(
                move || show_b.get(),
                move || {
                    let (vb, cb) = (Rc::clone(&lb_in), Rc::clone(&lb_in));
                    InputMask::builder()
                        .test_id("b")
                        .pattern(MaskPattern::parse("9999"))
                        .on_validation_change(move |st| vb.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| cb.borrow_mut().push(Complete(t)))
                        .build()
                },
            ),
        )
    });
    let (id_a, id_b) = (h.find("a"), h.find("b"));
    send(&mut h, |events, [ea, eb]| {
        events.push_text_change(SurfaceId::ROOT, id_a, ea, "1234");
        events.push_text_change(SurfaceId::ROOT, id_b, eb, "5678");
    });
    h.render();
    assert_eq!(*log_a.borrow(), [DONE, Complete("1234".into())], "F6 mask A");
    assert!(
        log_b.borrow().is_empty(),
        "F6 mask B must not deliver after mask A hid show_b: {:?}",
        *log_b.borrow()
    );
}

#[test]
fn f7_dual_binding_raw_some_to_none_same_batch_explicit_value_refusal() {
    for raw_is_memo in [true, false] {
        for explicit_refusal in [true, false] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let out = Rc::new(Cell::new(None));
            let slot = Rc::clone(&out);
            let mut h = harness(move || {
                let form = LocalSignal::new(FormData {
                    opt_raw: Some("123".into()),
                    other: 0,
                });
                let raw_sig = LocalSignal::new(Some("123".to_owned()));
                let val = LocalSignal::new("123".to_owned());
                slot.set(Some(val));
                let (v, c) = (Rc::clone(&log), Rc::clone(&log));
                let b = InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .value(val)
                    .on_change(move |_: String| {
                        if explicit_refusal {
                            val.set("123".into());
                        } else {
                            form.with_mut(|f| f.other += 1);
                        }
                    })
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)));
                let mask = if raw_is_memo {
                    b.raw_value(move || form.get().opt_raw).build()
                } else {
                    b.raw_value(raw_sig).build()
                };
                (
                    mask,
                    Node::new().test_id("drop_raw").on_press(move |_| {
                        form.with_mut(|f| f.opt_raw = None);
                        raw_sig.set(None);
                    }),
                )
            });
            let val = out.get().expect("val");
            let (id, drop_raw) = (h.find("m"), h.find("drop_raw"));
            send(&mut h, |events, [p, e]| {
                events.push_press(SurfaceId::ROOT, drop_raw, p, 4.0, 4.0);
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e,
                    "1234",
                    TextSelection::collapsed(4),
                );
            });
            h.render();
            reports.borrow_mut().clear();

            h.surface.in_root_scope(|| val.set("1234".into()));
            h.render();
            let expected = if explicit_refusal {
                Vec::new()
            } else {
                vec![DONE, Complete("1234".into())]
            };
            assert_eq!(
                *reports.borrow(),
                expected,
                "F7 raw_is_memo={raw_is_memo} explicit_refusal={explicit_refusal}"
            );
        }
    }
}

#[test]
fn f8_panic_in_deliver_or_deliver_ime_clears_aborted_frame1_terminals() {
    // Variant A: panic in on_validation_change during [Change("123"), Submit("after")]
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
        let cs = Rc::clone(&ctx_slot);
        let tripped_once = Rc::new(Cell::new(false));
        let to = Rc::clone(&tripped_once);
        let mut h = harness(move || {
            let root = current_scope_id();
            let ctx = ErrorContext::new_in_scope(root);
            provide_context_in_scope(root, ctx.clone());
            *cs.borrow_mut() = Some(ctx);
            let (v, s, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_validation_change(move |st| {
                    if !to.replace(true) {
                        panic!("deliver-boom");
                    }
                    v.borrow_mut().push(Validation(st));
                })
                .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build()
        });
        let ctx = ctx_slot.borrow().clone().expect("ctx");
        let id = h.find("m");
        send(&mut h, |events, [e, s]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "123");
            events.push_submit(SurfaceId::ROOT, id, s, "after");
        });
        assert!(ctx.is_tripped_untracked());
        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        reports.borrow_mut().clear();

        send(&mut h, |events, [b]| events.push_blur(SurfaceId::ROOT, id, b));
        assert_eq!(
            *reports.borrow(),
            [Blur],
            "F8-A: Frame 2 must not replay aborted Frame-1 Submit"
        );
    }

    // Variant B: panic in IME deliver_ime before Blur in run_terminal_round1
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(RefCell::new(None));
        let slot = Rc::clone(&out);
        let tripped_once = Rc::new(Cell::new(false));
        let to = Rc::clone(&tripped_once);
        let mut h = harness(move || {
            let root = current_scope_id();
            let ctx = ErrorContext::new_in_scope(root);
            provide_context_in_scope(root, ctx.clone());
            let model = LocalSignal::new("123".to_owned());
            *slot.borrow_mut() = Some((ctx, model));
            let (v, b) = (Rc::clone(&log), Rc::clone(&log));
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(model)
                .on_raw_change(|_: String| {})
                .on_validation_change(move |st| {
                    if !to.replace(true) {
                        panic!("ime-deliver-boom");
                    }
                    v.borrow_mut().push(Validation(st));
                })
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build()
        });
        let (ctx, model) = out.borrow().clone().expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        let id = h.find("m");
        send(&mut h, |events, [start]| {
            events.push_composition(SurfaceId::ROOT, id, start, TextInputEvent::CompositionStart, "");
        });
        h.surface.in_root_scope(|| model.set("1234".into()));
        h.render();
        send(&mut h, |events, [b]| events.push_blur(SurfaceId::ROOT, id, b));
        assert!(ctx.is_tripped_untracked());
        h.surface.in_root_scope(|| ctx.clear_errors());
        h.render();
        reports.borrow_mut().clear();

        send(&mut h, |events, [b]| events.push_blur(SurfaceId::ROOT, id, b));
        assert_eq!(
            *reports.borrow(),
            [Blur],
            "F8-B: Frame 2 must emit single Blur without replaying aborted Frame-1 Blur"
        );
    }
}
