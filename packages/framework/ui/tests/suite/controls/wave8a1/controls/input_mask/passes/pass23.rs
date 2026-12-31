//! Pass 22 adversarial review fixes (F1-F11): pending-delivery yield & fixpoint settle (F1),
//! generalized pre-change settlement (F2), settled-mask terminal rest check (F3), UI-thread
//! SharedSignal bridge sync (F4), memo early-cutoff before deferral (F5), ReadSignal::is_memo
//! (F6), multi-change refusal scoping (F7), clean terminal batching without MAX_FLUSH_ROUNDS
//! overflow (F9), ErrorBoundary reset_key cancellation (F10), and pre-change blur ordering on
//! Show reopen (F11).
use super::*;
use nativeview_reactive::{Memo, SharedSignal};
use nativeview_view::{ErrorBoundary, Node, Prop, Show, View};

fn amex() -> MaskPattern {
    MaskPattern::parse("9999 999999 99999")
}

fn visa() -> MaskPattern {
    MaskPattern::parse("9999 9999 9999 9999")
}

fn harness<V: View + 'static>(f: impl FnOnce() -> V + 'static) -> UiHarness {
    UiHarness::new(move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(f()))
            .build()
    })
}

#[derive(Clone, Default, PartialEq)]
struct FormState {
    phone: String,
    other: usize,
}

#[test]
fn f1_deliver_triggered_effects_settle_before_deferred_blur_submit_and_followup_change() {
    let inc = |filled, total| Validation(MaskValidationState::Incomplete { filled, total });

    // F1-A (Blur), F1-C (Submit), F1-D (Blur + followup Change): on_validation_change switches Visa -> Amex.
    for mode in ["blur", "submit", "blur_then_change"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let model = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(visa());
            let (v, c, s, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pattern.get())))
                .raw_value(model)
                .on_raw_change(move |t: String| model.set(t))
                .on_validation_change(move |st| {
                    v.borrow_mut().push(Validation(st));
                    if st == (MaskValidationState::Incomplete { filled: 15, total: 16 }) {
                        pattern.set(amex());
                    }
                })
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build()
        });
        let id = h.find("m");
        match mode {
            "blur" => {
                send(&mut h, |events, [e, b]| {
                    events.push_text_change(SurfaceId::ROOT, id, e, "378282246310005");
                    events.push_blur(SurfaceId::ROOT, id, b);
                });
                assert_eq!(*reports.borrow(), [inc(15, 16), DONE, Complete("3782 822463 10005".into()), Blur], "{mode}");
            }
            "submit" => {
                send(&mut h, |events, [e, s]| {
                    events.push_text_change(SurfaceId::ROOT, id, e, "378282246310005");
                    events.push_submit(SurfaceId::ROOT, id, s, "3782 8224 6310 005");
                });
                assert_eq!(
                    *reports.borrow(),
                    [inc(15, 16), DONE, Complete("3782 822463 10005".into()), Submit("3782 8224 6310 005".into())],
                    "{mode}"
                );
            }
            _ => {
                send(&mut h, |events, [e1, b, e2]| {
                    events.push_text_change(SurfaceId::ROOT, id, e1, "378282246310005");
                    events.push_blur(SurfaceId::ROOT, id, b);
                    events.push_text_change(SurfaceId::ROOT, id, e2, "3782 822463 1000");
                });
                assert_eq!(
                    *reports.borrow(),
                    [inc(15, 16), DONE, Complete("3782 822463 10005".into()), Blur, inc(14, 15)],
                    "{mode}"
                );
            }
        }
    }

    // F1-B: [Change(m1,"1234" -> on_complete sets m2="5678"), Change(m2,"5678" NextTick), Blur(m2)]
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let m1_model = LocalSignal::new("123".to_owned());
        let m2_model = LocalSignal::new("567".to_owned());
        let (v, c, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m1")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(m1_model)
                .on_raw_change(move |t: String| m1_model.set(t))
                .on_complete(move |_| m2_model.set("5678".into()))
                .build(),
            InputMask::builder()
                .test_id("m2")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(m2_model)
                .on_raw_change(|_: String| {})
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build(),
        )
    });
    let (m1, m2) = (h.find("m1"), h.find("m2"));
    send(&mut h, |events, [e1, e2, b2]| {
        events.push_text_change(SurfaceId::ROOT, m1, e1, "1234");
        events.push_text_change(SurfaceId::ROOT, m2, e2, "5678");
        events.push_blur(SurfaceId::ROOT, m2, b2);
    });
    assert_eq!(*reports.borrow(), [DONE, Complete("5678".into()), Blur], "F1-B");
}

#[test]
fn f2_pre_change_settlement_handles_deferred_submit_and_pending_reconcile_without_blur() {
    // F2-A: [Change("123"), Submit("123"), Change("1234")]
    let Field { mut h, reports, .. } = mount(Acceptance::Immediate, "", false);
    let id = h.find("m");
    send(&mut h, |events, [e1, s, e2]| {
        events.push_text_change(SurfaceId::ROOT, id, e1, "123");
        events.push_submit(SurfaceId::ROOT, id, s, "123");
        events.push_text_change(SurfaceId::ROOT, id, e2, "1234");
    });
    assert_eq!(*reports.borrow(), [THREE, Submit("123".into()), DONE, Complete("1234".into())], "F2-A");

    // F2-B: [Change("123"), Submit(model.set("")), Change("4")]
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        let (v, s) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(model)
            .on_raw_change(move |t: String| model.set(t))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_submit(move |t| {
                s.borrow_mut().push(Submit(t));
                model.set(String::new());
            })
            .build()
    });
    let id = h.find("m");
    send(&mut h, |events, [e1, s, e2]| {
        events.push_text_change(SurfaceId::ROOT, id, e1, "123");
        events.push_submit(SurfaceId::ROOT, id, s, "123");
        events.push_text_change(SurfaceId::ROOT, id, e2, "4");
    });
    assert_eq!(field(&h).0, "4", "F2-B field");
    assert_eq!(
        *reports.borrow(),
        [THREE, Submit("123".into()), Validation(MaskValidationState::Incomplete { filled: 1, total: 4 })],
        "F2-B"
    );

    // F2-C: [Change(Visa 15), Submit(pattern.set(amex)), Change("3782 822463 1000")]
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(visa());
        let (v, c, s) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(Prop::Derived(Box::new(move || pattern.get())))
            .raw_value(model)
            .on_raw_change(move |t: String| model.set(t))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .on_submit(move |t| {
                s.borrow_mut().push(Submit(t));
                pattern.set(amex());
            })
            .build()
    });
    let id = h.find("m");
    send(&mut h, |events, [e1, s, e2]| {
        events.push_text_change(SurfaceId::ROOT, id, e1, "378282246310005");
        events.push_submit(SurfaceId::ROOT, id, s, "3782 8224 6310 005");
        events.push_text_change(SurfaceId::ROOT, id, e2, "3782 822463 1000");
    });
    assert_eq!(
        *reports.borrow(),
        [
            Validation(MaskValidationState::Incomplete { filled: 15, total: 16 }),
            Submit("3782 8224 6310 005".into()),
            DONE,
            Complete("3782 822463 10005".into()),
            Validation(MaskValidationState::Incomplete { filled: 14, total: 15 }),
        ],
        "F2-C"
    );

    // F2-D ([Press(accept "1234"), Submit("1234"), Change("12345")]) & F2-E (no Submit, Tick 2 accept "12345").
    for with_submit in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let model = LocalSignal::new("123".to_owned());
            let candidate = LocalSignal::new(String::new());
            slot.set(Some((model, candidate)));
            let (v, c, s) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            (
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("99999"))
                    .raw_value(model)
                    .on_raw_change(move |t: String| candidate.set(t))
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .on_submit(move |t| s.borrow_mut().push(Submit(t)))
                    .build(),
                Node::new().test_id("accept").on_press(move |_| model.set(candidate.get())),
            )
        });
        let (model, candidate) = out.get().expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        let (id, acc) = (h.find("m"), h.find("accept"));
        if with_submit {
            send(&mut h, |events, [p, s, e]| {
                events.push_press(SurfaceId::ROOT, acc, p, 4.0, 4.0);
                events.push_submit(SurfaceId::ROOT, id, s, "1234");
                events.push_text_change_with_selection(SurfaceId::ROOT, id, e, "12345", TextSelection::collapsed(5));
            });
            assert_eq!(
                *reports.borrow(),
                [Validation(MaskValidationState::Incomplete { filled: 4, total: 5 }), Submit("1234".into())],
                "F2-D"
            );
        } else {
            send(&mut h, |events, [p, e]| {
                events.push_press(SurfaceId::ROOT, acc, p, 4.0, 4.0);
                events.push_text_change_with_selection(SurfaceId::ROOT, id, e, "12345", TextSelection::collapsed(5));
            });
            assert_eq!(
                *reports.borrow(),
                [Validation(MaskValidationState::Incomplete { filled: 4, total: 5 })],
                "F2-E tick1"
            );
            reports.borrow_mut().clear();
            h.surface.in_root_scope(|| model.set(candidate.get()));
            h.render();
            assert_eq!(*reports.borrow(), [DONE, Complete("12345".into())], "F2-E tick2");
        }
    }
}

#[test]
fn f3_settled_mask_returns_to_rest_after_noop_change_for_second_blur() {
    for controlled in [false, true] {
        for unmount in [false, true] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let mut h = harness(move || {
                let show = LocalSignal::new(true);
                let model = LocalSignal::new(String::new());
                let mask_log = Rc::clone(&log);
                let f_log = Rc::clone(&log);
                (
                    Show::new(
                        move || show.get(),
                        move || {
                            let (v, b) = (Rc::clone(&mask_log), Rc::clone(&mask_log));
                            let mb = InputMask::builder()
                                .test_id("m")
                                .pattern(MaskPattern::parse("9999"))
                                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                                .on_blur(move |()| b.borrow_mut().push(Blur));
                            if controlled {
                                mb.raw_value(model).on_raw_change(|_: String| {}).build()
                            } else {
                                mb.build()
                            }
                        },
                    ),
                    Node::new().test_id("set").on_press(move |_| model.set("123".into())),
                    Node::new().test_id("hide").on_press(move |_| show.set(false)),
                    Node::new()
                        .test_id("other")
                        .on_focus(move |_| f_log.borrow_mut().push(Submit("other".into()))),
                )
            });
            let (id, set, hide, other) = (h.find("m"), h.find("set"), h.find("hide"), h.find("other"));
            send(&mut h, |events, [e1, b1, noop, b2, tail]| {
                if controlled {
                    events.push_press(SurfaceId::ROOT, set, e1, 4.0, 4.0);
                } else {
                    events.push_text_change(SurfaceId::ROOT, id, e1, "123");
                }
                events.push_blur(SurfaceId::ROOT, id, b1);
                events.push_text_change(SurfaceId::ROOT, id, noop, "123x");
                events.push_blur(SurfaceId::ROOT, id, b2);
                if unmount {
                    events.push_press(SurfaceId::ROOT, hide, tail, 4.0, 4.0);
                } else {
                    events.push_focus(SurfaceId::ROOT, other, tail);
                }
            });
            let mut expected = Vec::new();
            if !controlled {
                expected.push(THREE);
            }
            expected.push(Blur);
            expected.push(Blur);
            if !unmount {
                expected.push(Submit("other".into()));
            }
            assert_eq!(*reports.borrow(), expected, "controlled={controlled} unmount={unmount}");
        }
    }
}

#[test]
fn f4_ui_thread_shared_signal_set_notifies_synchronously_for_blur_and_rejection() {
    for via_handle in [false, true] {
        // F4-A: NextTick pending "1234", batch [Press(shared.set("1234")), Blur]
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let shared = SharedSignal::new("123".to_owned());
        let s_mount = shared.clone();
        let s_press = shared.clone();
        let mut h = harness(move || {
            let candidate = LocalSignal::new(String::new());
            let (v, c, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            let mb = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_raw_change(move |t: String| candidate.set(t))
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_blur(move |()| b.borrow_mut().push(Blur));
            let mask = if via_handle {
                AnyView::new(mb.raw_value(s_mount.subscribe()).build())
            } else {
                AnyView::new(mb.raw_value(s_mount.clone()).build())
            };
            (
                mask,
                Node::new().test_id("accept").on_press(move |_| {
                    s_press.set(candidate.get());
                }),
            )
        });
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        let (id, acc) = (h.find("m"), h.find("accept"));
        send(&mut h, |events, [p, b]| {
            events.push_press(SurfaceId::ROOT, acc, p, 4.0, 4.0);
            events.push_blur(SurfaceId::ROOT, id, b);
        });
        assert_eq!(*reports.borrow(), [DONE, Complete("1234".into()), Blur], "F4-A via_handle={via_handle}");

        // F4-B: [Change("123" -> shared.set("123")), Change("1234" -> shared.set("123"))], Tick 2 shared.set("1234")
        let reports2 = Rc::new(RefCell::new(Vec::new()));
        let log2 = Rc::clone(&reports2);
        let shared2 = SharedSignal::new(String::new());
        let s_m = shared2.clone();
        let s_cb = shared2.clone();
        let mut h2 = harness(move || {
            let (v, c) = (Rc::clone(&log2), Rc::clone(&log2));
            let mb = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_raw_change(move |t: String| {
                    if t.len() <= 3 {
                        s_cb.set(t);
                    } else {
                        s_cb.set("123".into());
                    }
                })
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)));
            if via_handle {
                AnyView::new(mb.raw_value(s_m.subscribe()).build())
            } else {
                AnyView::new(mb.raw_value(s_m.clone()).build())
            }
        });
        let id = h2.find("m");
        send(&mut h2, |events, [e1, e2]| {
            events.push_text_change_with_selection(SurfaceId::ROOT, id, e1, "123", TextSelection::collapsed(3));
            events.push_text_change_with_selection(SurfaceId::ROOT, id, e2, "1234", TextSelection::collapsed(4));
        });
        assert_eq!(*reports2.borrow(), [THREE], "F4-B tick1 via_handle={via_handle}");
        reports2.borrow_mut().clear();
        shared2.set("1234".into());
        h2.render();
        assert!(reports2.borrow().is_empty(), "F4-B tick2 via_handle={via_handle}: {:?}", reports2.borrow());
    }
}

#[test]
fn f5_unchanged_memo_backed_derived_binding_never_defers_blur() {
    for case in ["focus_other", "unmount", "accept_after_blur"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let form = LocalSignal::new(FormState { phone: "123".into(), other: 0 });
            let mask_log = Rc::clone(&log);
            let f_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c, b) = (Rc::clone(&mask_log), Rc::clone(&mask_log), Rc::clone(&mask_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .raw_value(move || form.get().phone)
                            .on_raw_change(|_: String| {})
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .on_blur(move |()| b.borrow_mut().push(Blur))
                            .build()
                    },
                ),
                Node::new().test_id("bump").on_press(move |_| form.with_mut(|f| f.other += 1)),
                Node::new().test_id("hide").on_press(move |_| show.set(false)),
                Node::new().test_id("accept").on_press(move |_| form.with_mut(|f| f.phone = "1234".into())),
                Node::new()
                    .test_id("other")
                    .on_focus(move |_| f_log.borrow_mut().push(Submit("other".into()))),
            )
        });
        if case == "accept_after_blur" {
            h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        }
        let (id, bump, hide, acc, other) = (
            h.find("m"),
            h.find("bump"),
            h.find("hide"),
            h.find("accept"),
            h.find("other"),
        );
        send(&mut h, |events, [p1, b, tail]| {
            events.push_press(SurfaceId::ROOT, bump, p1, 4.0, 4.0);
            events.push_blur(SurfaceId::ROOT, id, b);
            match case {
                "focus_other" => events.push_focus(SurfaceId::ROOT, other, tail),
                "unmount" => events.push_press(SurfaceId::ROOT, hide, tail, 4.0, 4.0),
                _ => events.push_press(SurfaceId::ROOT, acc, tail, 4.0, 4.0),
            }
        });
        let expected = if case == "focus_other" {
            vec![Blur, Submit("other".into())]
        } else {
            vec![Blur]
        };
        assert_eq!(*reports.borrow(), expected, "F5 case={case}");
    }
}

#[test]
fn f6_memo_read_only_read_signal_preserves_pending_edits_on_unrelated_field_write() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let form = LocalSignal::new(FormState { phone: "123".into(), other: 0 });
        slot.set(Some(form));
        let phone = Memo::new(move || form.get().phone).read_only();
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(phone)
            .on_raw_change(move |_: String| form.with_mut(|f| f.other += 1))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .build()
    });
    let form = out.get().expect("form");
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    assert!(reports.borrow().is_empty());
    h.surface.in_root_scope(|| form.with_mut(|f| f.phone = "1234".into()));
    h.render();
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())], "F6");
}

#[test]
fn f7_explicit_change1_refusal_does_not_wipe_change2_next_tick_proposal() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let model = LocalSignal::new("12".to_owned());
        slot.set(Some(model));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(model)
            .on_raw_change(move |t: String| {
                if t == "123" {
                    model.set("12".into());
                }
            })
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .build()
    });
    let model = out.get().expect("model");
    let id = h.find("m");
    send(&mut h, |events, [e1, e2]| {
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e1, "123", TextSelection::collapsed(3));
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e2, "1234", TextSelection::collapsed(4));
    });
    assert!(reports.borrow().is_empty(), "F7 tick1");
    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())], "F7 tick2");
}

#[test]
fn f9_ten_consecutive_clean_deferred_terminals_all_run_without_cycle_truncation() {
    let Field { mut h, reports, .. } = mount(Acceptance::Immediate, "", false);
    let id = h.find("m");
    send(&mut h, |events, [e, t0, t1, t2, t3, t4, t5, t6, t7, t8, t9]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "123");
        for (idx, tok) in [t0, t1, t2, t3, t4, t5, t6, t7, t8, t9].into_iter().enumerate() {
            if idx % 2 == 0 {
                events.push_blur(SurfaceId::ROOT, id, tok);
            } else {
                events.push_submit(SurfaceId::ROOT, id, tok, "123");
            }
        }
    });
    assert_eq!(reports.borrow().len(), 11, "F9: 1 validation + 10 terminals: {:?}", reports.borrow());
    assert_eq!(reports.borrow()[0], THREE);
}

#[test]
fn f10_error_boundary_reset_key_in_same_batch_cancels_fallback_blur() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let rk = LocalSignal::new(0u32);
        let b_log = Rc::clone(&log);
        (
            ErrorBoundary::try_new(
                move || -> Result<AnyView, &'static str> {
                    if rk.get() == 0 {
                        Err("boom")
                    } else {
                        Ok(AnyView::empty())
                    }
                },
                move |_, _| {
                    let b = Rc::clone(&b_log);
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_blur(move |()| b.borrow_mut().push(Blur))
                        .build()
                },
            )
            .reset_key(rk),
            Node::new().test_id("reset").on_press(move |_| rk.set(1)),
        )
    });
    let (id, reset) = (h.find("m"), h.find("reset"));
    send(&mut h, |events, [p, b]| {
        events.push_press(SurfaceId::ROOT, reset, p, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert!(h.maybe_find("m").is_none());
    assert!(reports.borrow().is_empty(), "F10: reset_key must cancel fallback Blur: {:?}", reports.borrow());
}

#[test]
fn f11_pre_change_blur_precedes_completion_when_change_reopens_show() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let show = LocalSignal::new(true);
        let model = LocalSignal::new("123".to_owned());
        let mask_log = Rc::clone(&log);
        (
            Show::new(
                move || show.get(),
                move || {
                    let (v, c, b, r) = (
                        Rc::clone(&mask_log),
                        Rc::clone(&mask_log),
                        Rc::clone(&mask_log),
                        Rc::clone(&mask_log),
                    );
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .raw_value(model)
                        .on_raw_change(move |t: String| {
                            r.borrow_mut().push(Submit("reopen".into()));
                            show.set(true);
                            model.set(t);
                        })
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .on_blur(move |()| b.borrow_mut().push(Blur))
                        .build()
                },
            ),
            Node::new().test_id("hide").on_press(move |_| show.set(false)),
        )
    });
    let (id, hide) = (h.find("m"), h.find("hide"));
    send(&mut h, |events, [p, b, e]| {
        events.push_press(SurfaceId::ROOT, hide, p, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, b);
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
    });
    assert_eq!(
        *reports.borrow(),
        [Submit("reopen".into()), Blur, DONE, Complete("1234".into())],
        "F11: Blur must precede Change('1234') completion when Show reopens"
    );
}
