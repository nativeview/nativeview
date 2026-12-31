//! Pass 20 adversarial review fixes (3 P1, 5 P2): conditional Round-2 deferral & sequential
//! terminal pump, raw-stored `.value(model)` acceptance, same-flush accepted+refused proposal
//! preservation, replay-independent `.value(model)` proposal matching, external handle writes
//! while IME-pending, derived-binding sync rejection, and refused-clear foreign string rejection.
use super::*;
use nativeview_view::{Node, Prop, Show};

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

#[test]
fn p1_1_at_rest_blur_and_submit_preserve_exact_host_event_order() {
    // 1. [Blur, Press(log)] preserves host order [Blur, Submit("press")].
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = UiHarness::new(move || {
        let (b_log, p_log) = (Rc::clone(&log), Rc::clone(&log));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .on_blur(move |()| b_log.borrow_mut().push(Blur))
                    .build(),
                Node::new()
                    .test_id("btn")
                    .on_press(move |_| p_log.borrow_mut().push(Submit("press".into()))),
            )))
            .build()
    });
    let (id, btn) = (h.find("m"), h.find("btn"));
    send(&mut h, |events, [blur, press]| {
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_press(SurfaceId::ROOT, btn, press, 4.0, 4.0);
    });
    assert_eq!(*reports.borrow(), [Blur, Submit("press".into())]);

    // 2. [Blur, Press(unmount)] fires Blur before Show unmounts.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = UiHarness::new(move || {
        let show = LocalSignal::new(true);
        let mask_log = Rc::clone(&log);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                Show::new(
                    move || show.get(),
                    move || {
                        let b_log = Rc::clone(&mask_log);
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .on_blur(move |()| b_log.borrow_mut().push(Blur))
                            .build()
                    },
                ),
                Node::new()
                    .test_id("hide")
                    .on_press(move |_| show.set(false)),
            )))
            .build()
    });
    let (id, btn) = (h.find("m"), h.find("hide"));
    send(&mut h, |events, [blur, press]| {
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_press(SurfaceId::ROOT, btn, press, 4.0, 4.0);
    });
    assert!(h.maybe_find("m").is_none());
    assert_eq!(*reports.borrow(), [Blur]);

    // 3. [Blur, Press(model.set("1234"))] with pending NextTick "1234" forgets BEFORE Press runs.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new("123".to_owned());
        let candidate = LocalSignal::new(String::new());
        let (v_log, c_log, b_log) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(model)
                    .on_raw_change(move |t: String| candidate.set(t))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .on_blur(move |()| b_log.borrow_mut().push(Blur))
                    .build(),
                Node::new()
                    .test_id("accept")
                    .on_press(move |_| model.set(candidate.get())),
            )))
            .build()
    });
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    let (id, btn) = (h.find("m"), h.find("accept"));
    send(&mut h, |events, [blur, press]| {
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_press(SurfaceId::ROOT, btn, press, 4.0, 4.0);
    });
    assert_eq!(
        *reports.borrow(),
        [Blur],
        "Blur before Press(accept) must clear pending edit first"
    );

    // 4. [Blur, Change("1234"), Submit("1234")] and [Blur, CompStart..CompEnd] fire Blur first.
    let Field {
        mut h, reports, ..
    } = mount(Acceptance::Immediate, "123", false);
    let id = h.find("m");
    send(&mut h, |events, [blur, edit, submit]| {
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
        events.push_submit(SurfaceId::ROOT, id, submit, "1234");
    });
    assert_eq!(
        *reports.borrow(),
        [Blur, DONE, Complete("1234".into()), Submit("1234".into())]
    );

    let Field {
        mut h, reports, ..
    } = mount(Acceptance::Immediate, "123", false);
    let id = h.find("m");
    send(&mut h, |events, [blur, start, edit, end]| {
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_composition(SurfaceId::ROOT, id, start, TextInputEvent::CompositionStart, "4");
        events.push_text_change_with_selection(SurfaceId::ROOT, id, edit, "1234", TextSelection::collapsed(4));
        events.push_composition(SurfaceId::ROOT, id, end, TextInputEvent::CompositionEnd, "4");
    });
    assert_eq!(*reports.borrow(), [Blur, DONE, Complete("1234".into())]);
}

#[test]
fn p2_3_sequential_terminal_queue_cancels_second_terminal_when_first_unmounts() {
    for with_change in [false, true] {
        for submit_first in [true, false] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let mut h = UiHarness::new(move || {
                let show = LocalSignal::new(true);
                let mask_log = Rc::clone(&log);
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(Show::new(
                        move || show.get(),
                        move || {
                            let (b_log, s_log) = (Rc::clone(&mask_log), Rc::clone(&mask_log));
                            InputMask::builder()
                                .test_id("m")
                                .pattern(MaskPattern::parse("9999"))
                                .default_value("123")
                                .on_submit(move |t| {
                                    s_log.borrow_mut().push(Submit(t));
                                    if submit_first {
                                        show.set(false);
                                    }
                                })
                                .on_blur(move |()| {
                                    b_log.borrow_mut().push(Blur);
                                    if !submit_first {
                                        show.set(false);
                                    }
                                })
                                .build()
                        },
                    )))
                    .build()
            });
            let id = h.find("m");
            if with_change {
                send(&mut h, |events, [edit, first, second]| {
                    events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
                    if submit_first {
                        events.push_submit(SurfaceId::ROOT, id, first, "1234");
                        events.push_blur(SurfaceId::ROOT, id, second);
                    } else {
                        events.push_blur(SurfaceId::ROOT, id, first);
                        events.push_submit(SurfaceId::ROOT, id, second, "1234");
                    }
                });
            } else {
                send(&mut h, |events, [first, second]| {
                    if submit_first {
                        events.push_submit(SurfaceId::ROOT, id, first, "123");
                        events.push_blur(SurfaceId::ROOT, id, second);
                    } else {
                        events.push_blur(SurfaceId::ROOT, id, first);
                        events.push_submit(SurfaceId::ROOT, id, second, "123");
                    }
                });
            }
            assert!(h.maybe_find("m").is_none());
            let expected = if submit_first {
                vec![Submit(if with_change { "1234" } else { "123" }.into())]
            } else {
                vec![Blur]
            };
            assert_eq!(
                *reports.borrow(),
                expected,
                "with_change={with_change} submit_first={submit_first}"
            );
        }
    }

    // Non-unmounting [Change("1234"), Submit("1234"), Blur] runs both in exact FIFO order.
    let Field {
        mut h, reports, ..
    } = mount(Acceptance::Immediate, "123", false);
    let id = h.find("m");
    send(&mut h, |events, [edit, submit, blur]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
        events.push_submit(SurfaceId::ROOT, id, submit, "1234");
        events.push_blur(SurfaceId::ROOT, id, blur);
    });
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into()), Submit("1234".into()), Blur]
    );
}

#[test]
fn p1_2_raw_stored_value_prop_accepts_fmt_sync_replay_and_clear_on_complete_reentry() {
    // Repro A: raw-stored .value(model) across fmt_sync replay preserves completion & user_owned.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let pat_out = Rc::new(Cell::new(None::<LocalSignal<MaskPattern>>));
    let pat_slot = Rc::clone(&pat_out);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new("415555".to_owned());
        let pattern = LocalSignal::new(MaskPattern::parse(r"\+1 (999) 999-9999"));
        pat_slot.set(Some(pattern));
        let (v_log, c_log) = (Rc::clone(&log), Rc::clone(&log));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .value(model)
                    .on_raw_change(move |raw: String| {
                        if raw.len() == 10 {
                            pattern.set(MaskPattern::parse("999-999-9999"));
                        }
                        model.set(raw);
                    })
                    .on_change(|_: String| {})
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .build(),
            ))
            .build()
    });
    let pattern = pat_out.get().expect("pattern");
    let end = field(&h).0.len();
    select(&mut h, end as u32, end as u32);
    splice(&mut h, end, end, "0199");
    assert_eq!(field(&h).0, "415-555-0199");
    assert_eq!(*reports.borrow(), [DONE, Complete("415-555-0199".into())]);
    reports.borrow_mut().clear();

    h.surface
        .in_root_scope(|| pattern.set(MaskPattern::parse("999-999-99999")));
    h.render();
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete {
            filled: 10,
            total: 11
        })],
        "raw-stored .value(model) must preserve user_owned after fmt_sync"
    );

    // Repro B: ClearOnComplete re-entry with raw-stored .value(model).
    let reports2 = Rc::new(RefCell::new(Vec::new()));
    let log2 = Rc::clone(&reports2);
    let mut h2 = UiHarness::new(move || {
        let model = LocalSignal::new(String::new());
        let handle = InputMaskHandle::new(MaskPattern::parse(r"\+1 (999) 999-9999"));
        let (v_log, c_log) = (Rc::clone(&log2), Rc::clone(&log2));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse(r"\+1 (999) 999-9999"))
                    .handle(Some(handle))
                    .value(model)
                    .on_raw_change(move |raw: String| model.set(raw))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| {
                        c_log.borrow_mut().push(Complete(t));
                        let _ = handle.set_value("");
                    })
                    .build(),
            ))
            .build()
    });
    for round in 0..2 {
        reports2.borrow_mut().clear();
        paste_all(&mut h2, "4155550199");
        assert_eq!(
            *reports2.borrow(),
            [DONE, Complete("+1 (415) 555-0199".into())],
            "round={round}"
        );
        assert_eq!(field(&h2).0, "", "round={round}");
    }
}

#[test]
fn p1_3_same_flush_accepted_write_before_refused_replay_or_second_change_preserves_both() {
    // Repro A: amex -> visa paste 16 digits; accept 15 synchronously, defer replayed 16th.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new("37".to_owned());
        let candidate = LocalSignal::new(String::new());
        slot.set(Some((model, candidate)));
        let pattern = Prop::Derived(Box::new(move || {
            if model.get().starts_with("37") {
                amex()
            } else {
                visa()
            }
        }));
        let (v_log, c_log) = (Rc::clone(&log), Rc::clone(&log));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(pattern)
                    .raw_value(model)
                    .on_raw_change(move |t: String| {
                        if t.len() <= 15 {
                            model.set(t);
                        } else {
                            candidate.set(t);
                        }
                    })
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .build(),
            ))
            .build()
    });
    let (model, candidate) = out.get().expect("mounted");
    paste_all(&mut h, "4242424242424242");
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete {
            filled: 15,
            total: 16
        })],
        "Tick 1 must deliver the accepted 15-digit transition"
    );
    reports.borrow_mut().clear();

    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert_eq!(field(&h).0, "4242 4242 4242 4242");
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("4242 4242 4242 4242".into())],
        "Tick 2 must match the deferred 16-digit replay proposal"
    );

    // Repro B: same-batch [Change("123" accepted), Change("1234" refused)], then Tick-2 accept.
    let reports2 = Rc::new(RefCell::new(Vec::new()));
    let log2 = Rc::clone(&reports2);
    let out2 = Rc::new(Cell::new(None));
    let slot2 = Rc::clone(&out2);
    let mut h2 = UiHarness::new(move || {
        let model = LocalSignal::new(String::new());
        slot2.set(Some(model));
        let (v_log, c_log) = (Rc::clone(&log2), Rc::clone(&log2));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(model)
                    .on_raw_change(move |t: String| {
                        if t.len() <= 3 {
                            model.set(t);
                        }
                    })
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .build(),
            ))
            .build()
    });
    let model2 = out2.get().expect("mounted2");
    let id = h2.find("m");
    send(&mut h2, |events, [e1, e2]| {
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e1, "123", TextSelection::collapsed(3));
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e2, "1234", TextSelection::collapsed(4));
    });
    assert_eq!(*reports2.borrow(), [THREE]);
    reports2.borrow_mut().clear();

    h2.surface.in_root_scope(|| model2.set("1234".into()));
    h2.render();
    assert_eq!(*reports2.borrow(), [DONE, Complete("1234".into())]);
}

#[test]
fn p2_1_disjoint_value_binding_matches_after_earlier_answer_or_noop_invalid_key() {
    for mode in ["two_edits", "noop_before_accept", "superseded_replay"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new(String::new());
            let candidate = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(MaskPattern::parse("aa-aa"));
            slot.set(Some((model, candidate, pattern)));
            let (v_log, c_log) = (Rc::clone(&log), Rc::clone(&log));
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    InputMask::builder()
                        .test_id("m")
                        .pattern(Prop::Derived(Box::new(move || pattern.get())))
                        .value(model)
                        .on_change(move |t: String| candidate.set(t))
                        .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                        .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                        .build(),
                ))
                .build()
        });
        let (model, candidate, pattern) = out.get().expect("mounted");

        if mode == "two_edits" {
            paste_all(&mut h, "xy");
            paste_all(&mut h, "ab-cd1234");
            h.surface.in_root_scope(|| model.set("xy".into()));
            h.render();
        } else if mode == "noop_before_accept" {
            paste_all(&mut h, "ab-cd1234");
            splice(&mut h, 0, 0, "1");
        } else {
            // Replay superseded by a later proposal ("xy"), yet accepting earlier "ab-cd" under
            // disjoint "9999" must still match PendingProposal.formatted directly.
            paste_all(&mut h, "ab-cd");
            paste_all(&mut h, "xy");
            reports.borrow_mut().clear();
            h.surface.in_root_scope(|| {
                pattern.set(MaskPattern::parse("9999"));
                model.set("ab-cd".into());
            });
            h.render();
            assert_eq!(
                *reports.borrow(),
                [],
                "initial was Empty -> Empty (user_owned preserved without Miss)"
            );
            h.surface.in_root_scope(|| model.set("1234".into()));
            h.render();
            assert!(reports.borrow().is_empty(), "later unrelated write stays silent");
            continue;
        }
        assert_eq!(h.surface.in_root_scope(|| candidate.get()), "ab-cd", "{mode}");
        reports.borrow_mut().clear();

        h.surface.in_root_scope(|| {
            pattern.set(MaskPattern::parse("9999"));
            model.set("ab-cd".into());
        });
        h.render();
        assert_eq!(
            h.surface.in_root_scope(|| candidate.get()),
            "1234",
            "{mode}: must match 'ab-cd' and replay '1234'"
        );
        h.surface.in_root_scope(|| model.set(candidate.get()));
        h.render();
        assert_eq!(field(&h).0, "1234", "{mode}");
        assert_eq!(reports.borrow().last(), Some(&Complete("1234".into())), "{mode}");
    }
}

#[test]
fn p2_2_external_handle_write_while_ime_pending_cancels_pending_answer() {
    let Field {
        mut h,
        reports,
        model,
        handle,
        ..
    } = mount(Acceptance::NextTick, "123", false);
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    let id = h.find("m");
    send(&mut h, |events, [start]| {
        events.push_composition(SurfaceId::ROOT, id, start, TextInputEvent::CompositionStart, "");
    });
    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    assert!(reports.borrow().is_empty());

    h.surface.in_root_scope(|| {
        let _ = handle.set_value("");
    });
    h.render();
    send(&mut h, |events, [end]| {
        events.push_composition(SurfaceId::ROOT, id, end, TextInputEvent::CompositionEnd, "");
    });
    assert!(
        reports.borrow().is_empty(),
        "external handle write during IME-pending must cancel completion: {:?}",
        reports.borrow()
    );
}

#[test]
fn p2_4_derived_binding_sync_rejection_cancels_pending_proposal_like_direct_signal() {
    for raw in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new("123".to_owned());
            slot.set(Some(model));
            let (v_log, c_log) = (Rc::clone(&log), Rc::clone(&log));
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c_log.borrow_mut().push(Complete(t)));
            let input = if raw {
                mask.raw_value(move || model.get())
                    .on_raw_change(move |_: String| model.set("123".into()))
                    .build()
            } else {
                mask.value(move || model.get())
                    .on_change(move |_: String| model.set("123".into()))
                    .build()
            };
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        let model = out.get().expect("mounted");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert_eq!(field(&h).0, "123", "raw={raw}");
        assert!(reports.borrow().is_empty(), "raw={raw}");

        // Tick 2 programmatic fill after explicit sync rejection must stay silent.
        h.surface.in_root_scope(|| model.set("1234".into()));
        h.render();
        assert_eq!(field(&h).0, "1234", "raw={raw}");
        assert!(
            reports.borrow().is_empty(),
            "derived binding sync rejection must cancel pending proposal (raw={raw}): {:?}",
            reports.borrow()
        );
    }
}

#[test]
fn p2_5_refused_clear_does_not_match_nonempty_foreign_string_that_sanitizes_to_empty() {
    for raw in [true, false] {
        for (reply, expect_empty) in [("abcd", false), ("", true)] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let out = Rc::new(Cell::new(None));
            let slot = Rc::clone(&out);
            let mut h = UiHarness::new(move || {
                let model = LocalSignal::new("123".to_owned());
                slot.set(Some(model));
                let v_log = Rc::clone(&log);
                let mask = InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)));
                let input = if raw {
                    mask.raw_value(model).on_raw_change(|_: String| {}).build()
                } else {
                    mask.value(model).on_change(|_: String| {}).build()
                };
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(input))
                    .build()
            });
            let model = out.get().expect("mounted");
            paste_all(&mut h, "");
            assert_eq!(field(&h).0, "123", "raw={raw} reply={reply}");
            assert!(reports.borrow().is_empty());

            h.surface.in_root_scope(|| model.set(reply.to_owned()));
            h.render();
            assert_eq!(field(&h).0, "", "raw={raw} reply={reply}");
            let expected = if expect_empty {
                vec![Validation(MaskValidationState::Empty)]
            } else {
                vec![]
            };
            assert_eq!(
                *reports.borrow(),
                expected,
                "raw={raw} reply={reply:?}: {:?}",
                reports.borrow()
            );
        }
    }
}
