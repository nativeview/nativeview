//! Pass 24 adversarial review fixes (F1-F8): IME pending guard over skip_already_reconciled (F1),
//! gating reconcile/pattern `on_post_mount(deliver)` on `!pre_edit_pump_active` (F2), top-of-loop
//! wave yield in `pump_deferred_terminal` (F3), `active_is_memo` early-cutoff in `settle_effects`
//! (F4), RAII pump flag guards + payload-less flush bridge + wave-yield cap (F5), `effect_will_run`
//! guard on dual-binding explicit refusal (F6), and `None` memo-only `active_is_memo` (F7).
use super::*;
use nativeview_reactive::create_effect;
use nativeview_view::{Node, Prop, Show, View};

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
struct FormData {
    phone: String,
    opt_raw: Option<String>,
    other: usize,
}

#[test]
fn f1_memo_binding_ime_aba_revert_does_not_brick_pending_or_future_edits() {
    // F1-A1 (accepting): Some("123") -> Some("999") -> Some("123") during IME composition
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let form = LocalSignal::new(FormData { phone: "123".into(), ..FormData::default() });
        slot.set(Some(form));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(move || form.get().phone)
            .on_raw_change(move |t: String| form.with_mut(|f| f.phone = t))
            .build()
    });
    let form = out.get().expect("form");
    let id = h.find("m");
    send(&mut h, |events, [start, edit]| {
        events.push_composition(SurfaceId::ROOT, id, start, TextInputEvent::CompositionStart, "4");
        events.push_text_change_with_selection(SurfaceId::ROOT, id, edit, "1234", TextSelection::collapsed(4));
    });
    h.surface.in_root_scope(|| form.with_mut(|f| f.phone = "999".into()));
    h.render();
    h.surface.in_root_scope(|| form.with_mut(|f| f.phone = "123".into()));
    h.render();
    send(&mut h, |events, [end]| {
        events.push_composition(SurfaceId::ROOT, id, end, TextInputEvent::CompositionEnd, "4");
    });
    assert_eq!(field(&h).0, "1234", "F1-A1: CompositionEnd must commit after revert cleared pending");
    assert_eq!(h.surface.in_root_scope(|| form.get().phone), "1234", "F1-A1: on_raw_change must receive commit");
    h.change_text_with_selection("m", "1239", TextSelection::collapsed(4));
    assert_eq!(field(&h).0, "1239", "F1-A1: future edits must not be bricked");

    // F1-A2 (refusing): Some("123") -> Some("999") -> Some("123") reverts display on CompositionEnd
    let out_r = Rc::new(Cell::new(None));
    let slot_r = Rc::clone(&out_r);
    let mut hr = harness(move || {
        let form = LocalSignal::new(FormData { phone: "123".into(), ..FormData::default() });
        slot_r.set(Some(form));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(move || form.get().phone)
            .on_raw_change(|_: String| {})
            .build()
    });
    let form_r = out_r.get().expect("form_r");
    let id_r = hr.find("m");
    send(&mut hr, |events, [start, edit]| {
        events.push_composition(SurfaceId::ROOT, id_r, start, TextInputEvent::CompositionStart, "4");
        events.push_text_change_with_selection(SurfaceId::ROOT, id_r, edit, "1234", TextSelection::collapsed(4));
    });
    hr.surface.in_root_scope(|| form_r.with_mut(|f| f.phone = "999".into()));
    hr.render();
    hr.surface.in_root_scope(|| form_r.with_mut(|f| f.phone = "123".into()));
    hr.render();
    send(&mut hr, |events, [end]| {
        events.push_composition(SurfaceId::ROOT, id_r, end, TextInputEvent::CompositionEnd, "4");
    });
    assert_eq!(field(&hr).0, "123", "F1-A2: refusing parent must snap display back to 123");
    hr.surface.in_root_scope(|| form_r.with_mut(|f| f.phone = "5678".into()));
    hr.render();
    assert_eq!(field(&hr).0, "5678", "F1-A2: subsequent parent sync must not be bricked");

    // F1-B (with F7): None -> Some("999") -> None during IME composition
    let out2 = Rc::new(Cell::new(None));
    let slot2 = Rc::clone(&out2);
    let mut h2 = harness(move || {
        let form = LocalSignal::new(FormData::default());
        slot2.set(Some(form));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(move || form.get().opt_raw)
            .on_raw_change(|_: String| {})
            .build()
    });
    let form2 = out2.get().expect("form2");
    let id2 = h2.find("m");
    send(&mut h2, |events, [start, edit]| {
        events.push_composition(SurfaceId::ROOT, id2, start, TextInputEvent::CompositionStart, "4");
        events.push_text_change_with_selection(SurfaceId::ROOT, id2, edit, "4", TextSelection::collapsed(1));
    });
    h2.surface.in_root_scope(|| form2.with_mut(|f| f.opt_raw = Some("999".into())));
    h2.render();
    h2.surface.in_root_scope(|| form2.with_mut(|f| f.opt_raw = None));
    h2.render();
    send(&mut h2, |events, [end]| {
        events.push_composition(SurfaceId::ROOT, id2, end, TextInputEvent::CompositionEnd, "4");
    });
    h2.change_text_with_selection("m", "49", TextSelection::collapsed(2));
    assert_eq!(field(&h2).0, "49", "F1-B: None->Some->None IME revert must clear pending");
}

#[test]
fn f2_reconcile_and_pattern_effects_never_schedule_naked_deliver_during_pre_edit_pump() {
    // F2-A/B: on_validation_change(15/16) sets pat=amex OR model="37828224631000" across [Change1(hide), Submit, Blur, Change2(reopen)]
    for dirty_model in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new(String::new());
            let pat = LocalSignal::new(visa());
            let scratch = LocalSignal::new(0usize);
            create_effect(move || {
                let _ = scratch.get();
            });
            let m_log = Rc::clone(&log);
            Show::new(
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
                        .pattern(Prop::Derived(Box::new(move || pat.get())))
                        .raw_value(model)
                        .on_raw_change(move |t: String| {
                            if t.len() == 15 {
                                show.set(false);
                                model.set(t);
                            } else {
                                show.set(true);
                                if !dirty_model {
                                    model.set(t);
                                }
                            }
                        })
                        .on_validation_change(move |st| {
                            v.borrow_mut().push(Validation(st));
                            if st == (MaskValidationState::Incomplete { filled: 15, total: 16 }) {
                                if dirty_model {
                                    model.set("37828224631000".into());
                                } else {
                                    pat.set(amex());
                                }
                            }
                        })
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .on_submit(move |t| {
                            s.borrow_mut().push(Submit(t));
                            scratch.with_mut(|n| *n += 1);
                        })
                        .on_blur(move |()| b.borrow_mut().push(Blur))
                        .build()
                },
            )
        });
        let id = h.find("m");
        send(&mut h, |events, [e1, s, b, e2]| {
            events.push_text_change(SurfaceId::ROOT, id, e1, "378282246310005");
            events.push_submit(SurfaceId::ROOT, id, s, "3782 8224 6310 005");
            events.push_blur(SurfaceId::ROOT, id, b);
            events.push_text_change(SurfaceId::ROOT, id, e2, "37828224631000");
        });
        let expected = if dirty_model {
            vec![
                Validation(MaskValidationState::Incomplete { filled: 15, total: 16 }),
                Submit("3782 8224 6310 005".into()),
                Blur,
                Validation(MaskValidationState::Incomplete { filled: 14, total: 16 }),
            ]
        } else {
            vec![
                Validation(MaskValidationState::Incomplete { filled: 15, total: 16 }),
                Submit("3782 8224 6310 005".into()),
                Blur,
                Validation(MaskValidationState::Incomplete { filled: 14, total: 15 }),
            ]
        };
        assert_eq!(*reports.borrow(), expected, "F2 dirty_model={dirty_model}");
    }
}

#[test]
fn f3_pump_deferred_terminal_top_of_loop_yields_for_two_hop_sibling_effects_from_pre_edit_deliver() {
    for close_mode in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new(String::new());
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            let req = LocalSignal::new(false);
            let scratch = LocalSignal::new(0usize);
            create_effect(move || {
                let _ = scratch.get();
            });
            create_effect(move || {
                if req.get() {
                    if close_mode {
                        show.set(false);
                    } else {
                        pat.set(MaskPattern::parse("99"));
                    }
                }
            });
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(Prop::Derived(Box::new(move || pat.get())))
                            .raw_value(model)
                            .on_raw_change(move |t: String| {
                                if t == "12" {
                                    show.set(true);
                                }
                                model.set(t);
                            })
                            .on_validation_change(move |st| {
                                v.borrow_mut().push(Validation(st));
                                if st == (MaskValidationState::Incomplete { filled: 2, total: 4 }) {
                                    req.set(true);
                                }
                            })
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .on_blur(move |()| {
                                b.borrow_mut().push(Blur);
                                scratch.with_mut(|n| *n += 1);
                            })
                            .build()
                    },
                ),
                Node::new().test_id("hide").on_press(move |_| show.set(false)),
            )
        });
        let (id, hide) = (h.find("m"), h.find("hide"));
        send(&mut h, |events, [e0, p, b1, e1, b2]| {
            events.push_text_change(SurfaceId::ROOT, id, e0, "1");
            events.push_press(SurfaceId::ROOT, hide, p, 4.0, 4.0);
            events.push_blur(SurfaceId::ROOT, id, b1);
            events.push_text_change(SurfaceId::ROOT, id, e1, "12");
            events.push_blur(SurfaceId::ROOT, id, b2);
        });
        let expected = if close_mode {
            vec![
                Validation(MaskValidationState::Incomplete { filled: 1, total: 4 }),
                Blur,
                Validation(MaskValidationState::Incomplete { filled: 2, total: 4 }),
            ]
        } else {
            vec![
                Validation(MaskValidationState::Incomplete { filled: 1, total: 4 }),
                Blur,
                Validation(MaskValidationState::Incomplete { filled: 2, total: 4 }),
                DONE,
                Complete("12".into()),
                Blur,
            ]
        };
        assert_eq!(*reports.borrow(), expected, "F3 close_mode={close_mode}");
    }
}

#[test]
fn f4_settle_effects_preserves_memo_early_cutoff_across_aba_before_noop_change() {
    for deferred in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let form = LocalSignal::new(FormData { phone: "123".into(), ..FormData::default() });
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            slot.set(Some((form, pat)));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            (
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pat.get())))
                    .raw_value(move || form.get().phone)
                    .on_raw_change(move |t: String| {
                        if !deferred {
                            form.with_mut(|f| f.phone = t);
                        }
                    })
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .on_submit(|_: String| {})
                    .build(),
                Node::new().test_id("p999").on_press(move |_| form.with_mut(|f| f.phone = "999".into())),
                Node::new().test_id("p123").on_press(move |_| form.with_mut(|f| f.phone = "123".into())),
            )
        });
        let (form, pat) = out.get().expect("mounted");
        if deferred {
            h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        } else {
            h.change_text_with_selection("m", "12", TextSelection::collapsed(2));
            h.change_text_with_selection("m", "123", TextSelection::collapsed(3));
        }
        let (id, p999, p123) = (h.find("m"), h.find("p999"), h.find("p123"));
        send(&mut h, |events, [a, s, b, noop]| {
            events.push_press(SurfaceId::ROOT, p999, a, 4.0, 4.0);
            events.push_submit(SurfaceId::ROOT, id, s, "123");
            events.push_press(SurfaceId::ROOT, p123, b, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, noop, "123x");
        });
        reports.borrow_mut().clear();
        if deferred {
            h.surface.in_root_scope(|| form.with_mut(|f| f.phone = "1234".into()));
            h.render();
            assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())], "F4 deferred");
        } else {
            h.surface.in_root_scope(|| pat.set(MaskPattern::parse("999")));
            h.render();
            assert_eq!(*reports.borrow(), [DONE, Complete("123".into())], "F4 owned");
        }
    }
}

#[test]
fn f5_pump_flags_never_wedge_on_high_volume_unrelated_submits_or_payloadless_flush() {
    // F5 Repro A: 17 Submits dirtying unrelated plain effect + Blur, then Frame 2 & 3 stay live.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let ui_counter = LocalSignal::new(0usize);
        create_effect(move || {
            let _ = ui_counter.get();
        });
        let (v, s, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_submit(move |t| {
                s.borrow_mut().push(Submit(t));
                ui_counter.with_mut(|c| *c += 1);
            })
            .on_blur(move |()| b.borrow_mut().push(Blur))
            .build()
    });
    let id = h.find("m");
    send(&mut h, |events, toks: [_; 19]| {
        events.push_text_change(SurfaceId::ROOT, id, toks[0], "123");
        for tok in &toks[1..18] {
            events.push_submit(SurfaceId::ROOT, id, *tok, "123");
        }
        events.push_blur(SurfaceId::ROOT, id, toks[18]);
    });
    let submits = reports.borrow().iter().filter(|r| matches!(r, Submit(_))).count();
    let blurs = reports.borrow().iter().filter(|r| matches!(r, Blur)).count();
    assert_eq!((submits, blurs), (17, 1), "F5-A Frame 1 must run all 17 Submits + Blur");

    reports.borrow_mut().clear();
    send(&mut h, |events, [b]| events.push_blur(SurfaceId::ROOT, id, b));
    assert_eq!(*reports.borrow(), [Blur], "F5-A Frame 2 Blur must not be wedged");

    reports.borrow_mut().clear();
    send(&mut h, |events, [s, b]| {
        events.push_submit(SurfaceId::ROOT, id, s, "123");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert_eq!(*reports.borrow(), [Submit("123".into()), Blur], "F5-A Frame 3");

    // F5-C: 17 pre-edit Submits + post-edit Submits + Blur in pump_pre_edit_and_deliver never wedge.
    let reports_c = Rc::new(RefCell::new(Vec::new()));
    let log_c = Rc::clone(&reports_c);
    let mut hc = harness(move || {
        let show = LocalSignal::new(true);
        let ui_counter = LocalSignal::new(0usize);
        create_effect(move || {
            let _ = ui_counter.get();
        });
        let m_log = Rc::clone(&log_c);
        (
            Show::new(
                move || show.get(),
                move || {
                    let (v, s, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("9999"))
                        .on_change(move |_: String| show.set(true))
                        .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                        .on_submit(move |t| {
                            s.borrow_mut().push(Submit(t));
                            ui_counter.with_mut(|c| *c += 1);
                        })
                        .on_blur(move |()| b.borrow_mut().push(Blur))
                        .build()
                },
            ),
            Node::new().test_id("hide").on_press(move |_| show.set(false)),
        )
    });
    let (idc, hidec) = (hc.find("m"), hc.find("hide"));
    send(&mut hc, |events, toks: [_; 21]| {
        events.push_press(SurfaceId::ROOT, hidec, toks[0], 4.0, 4.0);
        for tok in &toks[1..18] {
            events.push_submit(SurfaceId::ROOT, idc, *tok, "pre");
        }
        events.push_text_change(SurfaceId::ROOT, idc, toks[18], "123");
        events.push_submit(SurfaceId::ROOT, idc, toks[19], "post");
        events.push_blur(SurfaceId::ROOT, idc, toks[20]);
    });
    let pre_s = reports_c.borrow().iter().filter(|r| matches!(r, Submit(t) if t == "pre")).count();
    let post_s = reports_c.borrow().iter().filter(|r| matches!(r, Submit(t) if t == "post")).count();
    let val_c = reports_c.borrow().iter().filter(|r| *r == &THREE).count();
    let blur_c = reports_c.borrow().iter().filter(|r| matches!(r, Blur)).count();
    assert_eq!((pre_s, val_c, post_s, blur_c), (17, 1, 1, 1), "F5-C must drain all pre+post terminals");

    // F5 Repro B: payload-less flush() mid-batch with pending Show never wedges pre_edit_pump_active.
    let reports2 = Rc::new(RefCell::new(Vec::new()));
    let log2 = Rc::clone(&reports2);
    let mut h2 = harness(move || {
        let show = LocalSignal::new(true);
        let model = LocalSignal::new(String::new());
        let m_log = Rc::clone(&log2);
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
            Node::new().test_id("flush").on_press(|_| {
                let _ = nativeview_reactive::flush();
            }),
        )
    });
    let (id2, hide2, flush2) = (h2.find("m"), h2.find("hide"), h2.find("flush"));
    send(&mut h2, |events, [p1, b, e, p2]| {
        events.push_press(SurfaceId::ROOT, hide2, p1, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id2, b);
        events.push_text_change(SurfaceId::ROOT, id2, e, "123");
        events.push_press(SurfaceId::ROOT, flush2, p2, 4.0, 4.0);
    });
    h2.render();
    assert_eq!(*reports2.borrow(), [Blur, THREE], "F5-B Frame 1");

    reports2.borrow_mut().clear();
    send(&mut h2, |events, [e, b]| {
        events.push_text_change(SurfaceId::ROOT, id2, e, "1234");
        events.push_blur(SurfaceId::ROOT, id2, b);
    });
    assert_eq!(*reports2.borrow(), [DONE, Complete("1234".into()), Blur], "F5-B Frame 2");

    // F5-B2: payload-less flush() while Show is genuinely hiding must NOT fire Blur prematurely.
    reports2.borrow_mut().clear();
    send(&mut h2, |events, [p1, b, p2]| {
        events.push_press(SurfaceId::ROOT, hide2, p1, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id2, b);
        events.push_press(SurfaceId::ROOT, flush2, p2, 4.0, 4.0);
    });
    h2.render();
    assert!(h2.maybe_find("m").is_none());
    assert!(reports2.borrow().is_empty(), "F5-B2: Show unmount must cancel Blur across flush(): {:?}", reports2.borrow());
}

#[test]
fn f6_dual_binding_unrelated_none_memo_mutation_is_not_explicit_refusal() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let form = LocalSignal::new(FormData::default());
        let val = LocalSignal::new("123".to_owned());
        slot.set(Some(val));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(move || form.get().opt_raw)
            .value(val)
            .on_change(move |_: String| form.with_mut(|f| f.other += 1))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .build()
    });
    let val = out.get().expect("val");
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    assert!(reports.borrow().is_empty());
    h.surface.in_root_scope(|| val.set("1234".into()));
    h.render();
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())], "F6");
}

#[test]
fn f7_none_memo_raw_value_preserves_user_owned_across_aba_probe() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let form = LocalSignal::new(FormData::default());
        let pat = LocalSignal::new(MaskPattern::parse("9999"));
        slot.set(Some(pat));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pat.get())))
                .raw_value(move || form.get().opt_raw)
                .on_raw_change(|_: String| {})
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_submit(|_: String| {})
                .build(),
            Node::new().test_id("set_some").on_press(move |_| form.with_mut(|f| f.opt_raw = Some("999".into()))),
            Node::new().test_id("set_none").on_press(move |_| form.with_mut(|f| f.opt_raw = None)),
        )
    });
    let pat = out.get().expect("pat");
    h.change_text_with_selection("m", "123", TextSelection::collapsed(3));
    let (id, s_some, s_none) = (h.find("m"), h.find("set_some"), h.find("set_none"));
    send(&mut h, |events, [a, s, b]| {
        events.push_press(SurfaceId::ROOT, s_some, a, 4.0, 4.0);
        events.push_submit(SurfaceId::ROOT, id, s, "123");
        events.push_press(SurfaceId::ROOT, s_none, b, 4.0, 4.0);
    });
    reports.borrow_mut().clear();
    h.surface.in_root_scope(|| pat.set(MaskPattern::parse("999")));
    h.render();
    assert_eq!(*reports.borrow(), [DONE, Complete("123".into())], "F7");
}
