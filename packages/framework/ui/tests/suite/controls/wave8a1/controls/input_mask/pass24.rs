//! Pass 23 adversarial review fixes (F1-F8): healthy ErrorBoundary reset_key non-tracking (F1),
//! panic-safe effect_will_run / ancestor_owner_will_run (F2), 2-hop sibling effect yield in
//! pump_deferred_terminal (F3), epoch-tagged ready transitions & re-yielding pre-edit delivery
//! (F4), memo-backed binding pre-blur settlement & transient A->B->A early cutoff (F5 & F7),
//! fixpoint replay settlement without terminals (F6), and active-only is_memo detection (F8).
use super::*;
use nativeview_reactive::{Memo, ancestor_owner_will_run, create_effect, current_scope_id};
use nativeview_view::{ErrorBoundary, Node, Prop, Show, View};

fn amex() -> MaskPattern {
    MaskPattern::parse("9999 999999 99999")
}

fn visa() -> MaskPattern {
    MaskPattern::parse("9999 9999 9999 9999")
}

fn paste_all(h: &mut UiHarness, text: &str) {
    let end = field(h).0.len() as u32;
    select(h, 0, end);
    splice(h, 0, end as usize, text);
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
struct FormData {
    phone: String,
    other: usize,
}

#[test]
fn f1_healthy_error_boundary_reset_key_never_dirties_or_defers_child_mask() {
    // 1. Direct query + 2. [Press(rk), Blur, Focus(other)] + 3. [Press(rk), Blur, Press(hide)]
    for mode in ["focus", "hide", "blur_then_change"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let child_scope_slot = Rc::new(Cell::new(None));
        let scope_cb = Rc::clone(&child_scope_slot);
        let rk_slot = Rc::new(Cell::new(None));
        let rk_cb = Rc::clone(&rk_slot);
        let mut h = harness(move || {
            let outer_show = LocalSignal::new(true);
            let rk = LocalSignal::new(0u32);
            rk_cb.set(Some(rk));
            let mask_log = Rc::clone(&log);
            let f_log = Rc::clone(&log);
            (
                Show::new(
                    move || outer_show.get(),
                    move || {
                        let m_log = Rc::clone(&mask_log);
                        let sc = Rc::clone(&scope_cb);
                        ErrorBoundary::new(
                            move || {
                                sc.set(Some(current_scope_id()));
                                let (v, c, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                                InputMask::builder()
                                    .test_id("m")
                                    .pattern(MaskPattern::parse("9999"))
                                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                                    .on_blur(move |()| b.borrow_mut().push(Blur))
                                    .build()
                            },
                            |_, _| AnyView::empty(),
                        )
                        .reset_key(rk)
                    },
                ),
                Node::new().test_id("rk").on_press(move |_| rk.set(1)),
                Node::new().test_id("hide").on_press(move |_| outer_show.set(false)),
                Node::new()
                    .test_id("other")
                    .on_focus(move |_| f_log.borrow_mut().push(Submit("other".into()))),
            )
        });
        if mode == "focus" {
            let cs = child_scope_slot.get().expect("child scope");
            let rk = rk_slot.get().expect("rk");
            h.surface.in_root_scope(|| {
                rk.set(99);
                assert!(
                    !ancestor_owner_will_run(cs),
                    "F1-1: healthy ErrorBoundary reset_key write must not dirty creator_effect"
                );
                rk.set(0);
            });
            h.render();
        }
        let (id, rk_btn, hide, other) = (h.find("m"), h.find("rk"), h.find("hide"), h.find("other"));
        match mode {
            "focus" => {
                send(&mut h, |events, [p, b, f]| {
                    events.push_press(SurfaceId::ROOT, rk_btn, p, 4.0, 4.0);
                    events.push_blur(SurfaceId::ROOT, id, b);
                    events.push_focus(SurfaceId::ROOT, other, f);
                });
                assert_eq!(*reports.borrow(), [Blur, Submit("other".into())], "F1-2");
            }
            "hide" => {
                send(&mut h, |events, [p, b, h_btn]| {
                    events.push_press(SurfaceId::ROOT, rk_btn, p, 4.0, 4.0);
                    events.push_blur(SurfaceId::ROOT, id, b);
                    events.push_press(SurfaceId::ROOT, hide, h_btn, 4.0, 4.0);
                });
                assert_eq!(*reports.borrow(), [Blur], "F1-3");
            }
            _ => {
                send(&mut h, |events, [p, e1, b, e2]| {
                    events.push_press(SurfaceId::ROOT, rk_btn, p, 4.0, 4.0);
                    events.push_text_change(SurfaceId::ROOT, id, e1, "123");
                    events.push_blur(SurfaceId::ROOT, id, b);
                    events.push_text_change(SurfaceId::ROOT, id, e2, "1234");
                });
                assert_eq!(*reports.borrow(), [THREE, Blur, DONE, Complete("1234".into())], "F1-4");
            }
        }
    }
}

#[test]
fn f2_panicking_ancestor_memo_does_not_unwind_inside_blur_or_trip_inner_boundary() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let inner_tripped = Rc::new(Cell::new(false));
    let inner_flag = Rc::clone(&inner_tripped);
    let mut h = harness(move || {
        let bad = LocalSignal::new(false);
        let memo = Memo::new(move || {
            assert!(!bad.get(), "memo-boom");
            true
        });
        let b_log = Rc::clone(&log);
        let flag = Rc::clone(&inner_flag);
        (
            ErrorBoundary::new(
                move || {
                    let b2 = Rc::clone(&b_log);
                    let f2 = Rc::clone(&flag);
                    Show::new(
                        move || memo.get(),
                        move || {
                            let b3 = Rc::clone(&b2);
                            let f3 = Rc::clone(&f2);
                            ErrorBoundary::new(
                                move || {
                                    let b4 = Rc::clone(&b3);
                                    InputMask::builder()
                                        .test_id("m")
                                        .pattern(MaskPattern::parse("9999"))
                                        .on_blur(move |()| b4.borrow_mut().push(Blur))
                                        .build()
                                },
                                move |_, _| {
                                    f3.set(true);
                                    AnyView::empty()
                                },
                            )
                        },
                    )
                },
                |_, _| AnyView::empty(),
            ),
            Node::new().test_id("trip").on_press(move |_| bad.set(true)),
            Node::new().test_id("fix").on_press(move |_| bad.set(false)),
        )
    });
    let (id, trip, fix) = (h.find("m"), h.find("trip"), h.find("fix"));
    send(&mut h, |events, [p1, b, p2]| {
        events.push_press(SurfaceId::ROOT, trip, p1, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, b);
        events.push_press(SurfaceId::ROOT, fix, p2, 4.0, 4.0);
    });
    assert!(!inner_tripped.get(), "F2: Blur must never unwind and trip InnerEB");
    assert_eq!(*reports.borrow(), [Blur], "F2: Blur settles cleanly once memo recovers");
}

#[test]
fn f3_deferred_terminal_pump_yields_for_two_hop_sibling_effects() {
    // F3-1: on_submit sets close_req -> sibling effect sets show=false -> cancels Blur
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let show = LocalSignal::new(true);
        let close_req = LocalSignal::new(false);
        create_effect(move || {
            if close_req.get() {
                show.set(false);
            }
        });
        let m_log = Rc::clone(&log);
        Show::new(
            move || show.get(),
            move || {
                let (v, s, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_submit(move |t| {
                        s.borrow_mut().push(Submit(t));
                        close_req.set(true);
                    })
                    .on_blur(move |()| b.borrow_mut().push(Blur))
                    .build()
            },
        )
    });
    let id = h.find("m");
    send(&mut h, |events, [e, s, b]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "123");
        events.push_submit(SurfaceId::ROOT, id, s, "123");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert!(h.maybe_find("m").is_none());
    assert_eq!(*reports.borrow(), [THREE, Submit("123".into())], "F3-1");

    // F3-2: on_submit sets switch_req -> sibling effect sets pattern=amex -> delivers Complete before Blur
    let reports2 = Rc::new(RefCell::new(Vec::new()));
    let log2 = Rc::clone(&reports2);
    let mut h2 = harness(move || {
        let model = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(visa());
        let switch_req = LocalSignal::new(false);
        create_effect(move || {
            if switch_req.get() {
                pattern.set(amex());
            }
        });
        let (v, c, s, b) = (
            Rc::clone(&log2),
            Rc::clone(&log2),
            Rc::clone(&log2),
            Rc::clone(&log2),
        );
        InputMask::builder()
            .test_id("m")
            .pattern(Prop::Derived(Box::new(move || pattern.get())))
            .raw_value(model)
            .on_raw_change(move |t: String| model.set(t))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .on_submit(move |t| {
                s.borrow_mut().push(Submit(t));
                switch_req.set(true);
            })
            .on_blur(move |()| b.borrow_mut().push(Blur))
            .build()
    });
    let id = h2.find("m");
    send(&mut h2, |events, [e, s, b]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "378282246310005");
        events.push_submit(SurfaceId::ROOT, id, s, "3782 8224 6310 005");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert_eq!(
        *reports2.borrow(),
        [
            Validation(MaskValidationState::Incomplete { filled: 15, total: 16 }),
            Submit("3782 8224 6310 005".into()),
            DONE,
            Complete("3782 822463 10005".into()),
            Blur,
        ],
        "F3-2"
    );
}

#[test]
fn f4_epoch_tagged_ready_and_re_yielding_pre_edit_delivery_keep_causal_order() {
    // F4-1: [Press(show=false), Blur, Change1("123" -> show=true), Change2("1234")]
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
                    let (v, c, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .raw_value(model)
                        .on_raw_change(move |t: String| {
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
    send(&mut h, |events, [p, b, e1, e2]| {
        events.push_press(SurfaceId::ROOT, hide, p, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, b);
        events.push_text_change(SurfaceId::ROOT, id, e1, "123");
        events.push_text_change(SurfaceId::ROOT, id, e2, "1234");
    });
    assert_eq!(*reports.borrow(), [Blur, THREE, DONE, Complete("1234".into())], "F4-1");

    // F4-2: [Press(show=false), Blur(pattern="999999"), Change("1234" -> show=true)]
    let reports2 = Rc::new(RefCell::new(Vec::new()));
    let log2 = Rc::clone(&reports2);
    let mut h2 = harness(move || {
        let show = LocalSignal::new(true);
        let model = LocalSignal::new("123".to_owned());
        let pattern = LocalSignal::new(MaskPattern::parse("9999"));
        let m_log = Rc::clone(&log2);
        (
            Show::new(
                move || show.get(),
                move || {
                    let (v, c, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                    InputMask::builder()
                        .test_id("m")
                        .pattern(Prop::Derived(Box::new(move || pattern.get())))
                        .raw_value(model)
                        .on_raw_change(move |t: String| {
                            show.set(true);
                            model.set(t);
                        })
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .on_blur(move |()| {
                            b.borrow_mut().push(Blur);
                            pattern.set(MaskPattern::parse("999999"));
                        })
                        .build()
                },
            ),
            Node::new().test_id("hide").on_press(move |_| show.set(false)),
        )
    });
    let (id, hide) = (h2.find("m"), h2.find("hide"));
    send(&mut h2, |events, [p, b, e]| {
        events.push_press(SurfaceId::ROOT, hide, p, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, b);
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
    });
    assert_eq!(
        *reports2.borrow(),
        [Blur, Validation(MaskValidationState::Incomplete { filled: 4, total: 6 })],
        "F4-2: must flush Blur's pattern switch before delivering Change"
    );

    // F4-3: [Change1(15 Visa -> show=false), Blur, Change2(14 -> show=true)] with on_validation(15/16) -> amex
    let reports3 = Rc::new(RefCell::new(Vec::new()));
    let log3 = Rc::clone(&reports3);
    let mut h3 = harness(move || {
        let show = LocalSignal::new(true);
        let model = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(visa());
        let m_log = Rc::clone(&log3);
        Show::new(
            move || show.get(),
            move || {
                let (v, c, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .raw_value(model)
                    .on_raw_change(move |t: String| {
                        if t.len() == 15 {
                            show.set(false);
                        } else {
                            show.set(true);
                        }
                        model.set(t);
                    })
                    .on_validation_change(move |st| {
                        v.borrow_mut().push(Validation(st));
                        if st == (MaskValidationState::Incomplete { filled: 15, total: 16 }) {
                            pattern.set(amex());
                        }
                    })
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .on_blur(move |()| b.borrow_mut().push(Blur))
                    .build()
            },
        )
    });
    let id = h3.find("m");
    send(&mut h3, |events, [e1, b, e2]| {
        events.push_text_change(SurfaceId::ROOT, id, e1, "378282246310005");
        events.push_blur(SurfaceId::ROOT, id, b);
        events.push_text_change(SurfaceId::ROOT, id, e2, "37828224631000");
    });
    assert_eq!(
        *reports3.borrow(),
        [
            Validation(MaskValidationState::Incomplete { filled: 15, total: 16 }),
            Blur,
            Validation(MaskValidationState::Incomplete { filled: 14, total: 15 }),
        ],
        "F4-3: deliver_ready's pattern switch must flush before Blur and Change2"
    );
}

#[test]
fn f5_and_f7_memo_binding_preserves_pending_and_user_owned_across_unrelated_and_aba_writes() {
    // F5-1 & F5-2
    for noop in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let form = LocalSignal::new(FormData { phone: "123".into(), other: 0 });
            let pattern = LocalSignal::new(MaskPattern::parse("99999"));
            slot.set(Some((form, pattern)));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            (
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .raw_value(move || form.get().phone)
                    .on_raw_change(|_: String| {})
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .build(),
                Node::new().test_id("acc").on_press(move |_| form.with_mut(|f| f.phone = "1234".into())),
                Node::new().test_id("bump").on_press(move |_| form.with_mut(|f| f.other += 1)),
            )
        });
        let (form, pattern) = out.get().expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        let (id, acc, bump) = (h.find("m"), h.find("acc"), h.find("bump"));
        send(&mut h, |events, [p1, e, p2]| {
            events.push_press(SurfaceId::ROOT, acc, p1, 4.0, 4.0);
            if noop {
                events.push_text_change(SurfaceId::ROOT, id, e, "1234x");
            } else {
                events.push_text_change_with_selection(SurfaceId::ROOT, id, e, "12345", TextSelection::collapsed(5));
            }
            events.push_press(SurfaceId::ROOT, bump, p2, 4.0, 4.0);
        });
        reports.borrow_mut().clear();
        if noop {
            h.surface.in_root_scope(|| pattern.set(MaskPattern::parse("9999")));
            h.render();
            assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())], "F5-2");
        } else {
            h.surface.in_root_scope(|| form.with_mut(|f| f.phone = "12345".into()));
            h.render();
            assert_eq!(*reports.borrow(), [DONE, Complete("12345".into())], "F5-1");
        }
    }

    // F7: transient A -> B -> A around Submit must not wipe pending "1234"
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let form = LocalSignal::new(FormData { phone: "123".into(), other: 0 });
        slot.set(Some(form));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(move || form.get().phone)
                .on_raw_change(|_: String| {})
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_submit(|_: String| {})
                .build(),
            Node::new().test_id("to_999").on_press(move |_| form.with_mut(|f| f.phone = "999".into())),
            Node::new().test_id("to_123").on_press(move |_| form.with_mut(|f| f.phone = "123".into())),
        )
    });
    let form = out.get().expect("form");
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    let (id, p999, p123) = (h.find("m"), h.find("to_999"), h.find("to_123"));
    send(&mut h, |events, [a, s, b]| {
        events.push_press(SurfaceId::ROOT, p999, a, 4.0, 4.0);
        events.push_submit(SurfaceId::ROOT, id, s, "123");
        events.push_press(SurfaceId::ROOT, p123, b, 4.0, 4.0);
    });
    reports.borrow_mut().clear();
    h.surface.in_root_scope(|| form.with_mut(|f| f.phone = "1234".into()));
    h.render();
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())], "F7");
}

#[test]
fn f6_terminal_free_pre_input_settlement_re_settles_replay_dirtied_reconcile() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        let pat = LocalSignal::new(amex());
        let immediate = LocalSignal::new(false);
        slot.set(Some(pat));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pat.get())))
                .raw_value(model)
                .on_raw_change(move |t: String| {
                    if immediate.with_untracked(|v| *v) {
                        model.set(t);
                    }
                })
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .build(),
            Node::new().test_id("accept").on_press(move |_| {
                immediate.set(true);
                model.set("411111111111111".into());
                pat.set(visa());
            }),
        )
    });
    let pat = out.get().expect("pat");
    paste_all(&mut h, "4111111111111111");
    let (id, acc) = (h.find("m"), h.find("accept"));
    send(&mut h, |events, [p, noop]| {
        events.push_press(SurfaceId::ROOT, acc, p, 4.0, 4.0);
        events.push_text_change(SurfaceId::ROOT, id, noop, "4111 1111 1111 1111x");
    });
    reports.borrow_mut().clear();
    h.surface
        .in_root_scope(|| pat.set(MaskPattern::parse("9999 9999 9999 9999 9")));
    h.render();
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete { filled: 16, total: 17 })],
        "F6: user_owned must survive replay-dirtied reconcile before noop Change"
    );
}

#[test]
fn f8_none_memo_raw_value_does_not_mask_direct_value_signal_explicit_refusal() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let val = LocalSignal::new("123".to_owned());
        slot.set(Some(val));
        let none_raw = Memo::new(|| Option::<String>::None);
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(none_raw)
            .value(val)
            .on_change(move |_: String| val.set("123".into()))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .build()
    });
    let val = out.get().expect("val");
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    assert!(reports.borrow().is_empty());
    h.surface.in_root_scope(|| val.set("1234".into()));
    h.render();
    assert!(
        reports.borrow().is_empty(),
        "F8: explicit direct .value(val) refusal must cancel pending edit: {:?}",
        reports.borrow()
    );
}
