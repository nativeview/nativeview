//! Pass 16 adversarial review fixes: Show unmount cancellation, repeated focus/blur,
//! programmatic user_owned clearing, stale replay clearing, literal-safe replay, NextTick
//! tick-1 incomplete preservation, evicted incomplete resync, and empty-string non-prefix.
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
fn show_unmount_in_change_cancels_validation_complete_and_blur_with_press_in_same_batch() {
    for raw in [true, false] {
        for press_kind in ["none", "save", "bg"] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let mut h = UiHarness::new(move || {
                let show = LocalSignal::new(true);
                let model = LocalSignal::new("123".to_owned());
                let mask_log = Rc::clone(&log);
                let save_log = Rc::clone(&log);
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new((
                        Show::new(
                            move || show.get(),
                            move || {
                                let v_log = Rc::clone(&mask_log);
                                let c_log = Rc::clone(&mask_log);
                                let b_log = Rc::clone(&mask_log);
                                let hide = move |text: String| {
                                    model.set(text);
                                    show.set(false);
                                };
                                let mask = InputMask::builder()
                                    .test_id("m")
                                    .pattern(MaskPattern::parse("9999"))
                                    .on_validation_change(move |s| {
                                        v_log.borrow_mut().push(Validation(s))
                                    })
                                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                                    .on_blur(move |()| b_log.borrow_mut().push(Blur));
                                if raw {
                                    mask.raw_value(model).on_raw_change(hide).build()
                                } else {
                                    mask.value(model).on_change(hide).build()
                                }
                            },
                        ),
                        Node::new()
                            .test_id("save")
                            .on_press(move |_| save_log.borrow_mut().push(Submit("save".into()))),
                        Node::new().test_id("bg"),
                    )))
                    .build()
            });
            let id = h.find("m");
            match press_kind {
                "none" => send(&mut h, |events, [edit, blur]| {
                    events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
                    events.push_blur(SurfaceId::ROOT, id, blur);
                }),
                "save" => {
                    let save = h.find("save");
                    send(&mut h, |events, [edit, blur, press]| {
                        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
                        events.push_blur(SurfaceId::ROOT, id, blur);
                        events.push_press(SurfaceId::ROOT, save, press, 4.0, 4.0);
                    });
                }
                _ => {
                    let bg = h.find("bg");
                    send(&mut h, |events, [edit, blur, press]| {
                        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
                        events.push_blur(SurfaceId::ROOT, id, blur);
                        events.push_press(SurfaceId::ROOT, bg, press, 4.0, 4.0);
                    });
                }
            }
            assert!(h.maybe_find("m").is_none(), "raw={raw} press={press_kind}");
            let expected: Vec<Report> = if press_kind == "save" {
                vec![Submit("save".into())]
            } else {
                vec![]
            };
            assert_eq!(
                *reports.borrow(),
                expected,
                "Show unmount must cancel mask callbacks (raw={raw} press={press_kind})"
            );
        }
    }
}

#[test]
fn repeated_focus_and_blur_without_edits_fires_on_blur_every_time() {
    let blurs = Rc::new(Cell::new(0usize));
    let count = Rc::clone(&blurs);
    let mut h = UiHarness::new(move || {
        let count = Rc::clone(&count);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .on_blur(move |()| count.set(count.get() + 1))
                    .build(),
            ))
            .build()
    });
    let id = h.find("m");
    for expected in 1..=2 {
        send(&mut h, |events, [focus, blur]| {
            events.push_focus(SurfaceId::ROOT, id, focus);
            events.push_blur(SurfaceId::ROOT, id, blur);
        });
        assert_eq!(blurs.get(), expected);
    }
    // Edit + blur, then another focus + blur without typing must still fire on_blur.
    send(&mut h, |events, [edit, blur]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "12");
        events.push_blur(SurfaceId::ROOT, id, blur);
    });
    assert_eq!(blurs.get(), 3);
    send(&mut h, |events, [focus, blur]| {
        events.push_focus(SurfaceId::ROOT, id, focus);
        events.push_blur(SurfaceId::ROOT, id, blur);
    });
    assert_eq!(blurs.get(), 4);
}

#[test]
fn programmatic_fill_after_user_edit_clears_user_owned_across_pattern_matrix() {
    for raw in [true, false] {
        for mode in ["separate", "model_first", "pattern_first"] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let out = Rc::new(Cell::new(None));
            let slot = Rc::clone(&out);
            let mut h = UiHarness::new(move || {
                let model = LocalSignal::new(String::new());
                let pattern = LocalSignal::new(visa());
                slot.set(Some((model, pattern)));
                let v_log = Rc::clone(&log);
                let c_log = Rc::clone(&log);
                let mask = InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)));
                let input = if raw {
                    mask.raw_value(model)
                        .on_raw_change(move |t: String| model.set(t))
                        .build()
                } else {
                    mask.value(model)
                        .on_change(move |t: String| model.set(t))
                        .build()
                };
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(input))
                    .build()
            });
            let (model, pattern) = out.get().expect("mounted");
            // Prior user edit sets `user_owned = true`.
            splice(&mut h, 0, 0, "1");
            assert_eq!(field(&h).0, "1");
            reports.borrow_mut().clear();

            let fill = if raw {
                "378282246310005".to_owned()
            } else {
                "3782 822463 10005".to_owned()
            };
            match mode {
                "separate" => {
                    h.surface.in_root_scope(|| model.set(fill));
                    h.render();
                    h.surface.in_root_scope(|| pattern.set(amex()));
                    h.render();
                }
                "model_first" => {
                    h.surface.in_root_scope(|| {
                        model.set(fill);
                        pattern.set(amex());
                    });
                    h.render();
                }
                _ => {
                    h.surface.in_root_scope(|| {
                        pattern.set(amex());
                        model.set(fill);
                    });
                    h.render();
                }
            }
            assert_eq!(field(&h).0, "3782 822463 10005", "raw={raw} mode={mode}");
            assert!(
                reports.borrow().is_empty(),
                "programmatic fill must stay silent (raw={raw} mode={mode}): {:?}",
                reports.borrow()
            );
        }
    }
}

#[test]
fn settled_edit_under_same_pattern_clears_stale_replay_before_later_pattern_switch() {
    for (start, next_pat, paste, settled, after_switch, expected_val) in [
        (
            amex(),
            visa(),
            "3782822463100059",
            "3782 822463 10005",
            "3782 8224 6310 005",
            MaskValidationState::Incomplete {
                filled: 15,
                total: 16,
            },
        ),
        (
            MaskPattern::parse("9999"),
            MaskPattern::parse("999999"),
            "123456",
            "1234",
            "1234",
            MaskValidationState::Incomplete {
                filled: 4,
                total: 6,
            },
        ),
    ] {
        for accept in [
            Acceptance::Immediate,
            Acceptance::Sibling,
            Acceptance::Uncontrolled,
        ] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let pat_slot = Rc::new(Cell::new(None::<LocalSignal<MaskPattern>>));
            let out = Rc::clone(&pat_slot);
            let start_p = start.clone();
            let mut h = UiHarness::new(move || {
                let model = LocalSignal::new(String::new());
                let candidate = LocalSignal::new(String::new());
                let pattern = LocalSignal::new(start_p.clone());
                out.set(Some(pattern));
                let v_log = Rc::clone(&log);
                let c_log = Rc::clone(&log);
                let mask = InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)));
                let input = match accept {
                    Acceptance::Immediate => mask
                        .raw_value(model)
                        .on_raw_change(move |t: String| model.set(t))
                        .build(),
                    Acceptance::Sibling => mask
                        .raw_value(model)
                        .on_raw_change(move |t: String| candidate.set(t))
                        .build(),
                    _ => mask.build(),
                };
                let sibling =
                    (accept == Acceptance::Sibling).then(|| AcceptLater::new(candidate, model));
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new((input, sibling)))
                    .build()
            });
            let pattern = pat_slot.get().expect("pattern");
            paste_all(&mut h, paste);
            assert_eq!(field(&h).0, settled, "paste={paste}");
            reports.borrow_mut().clear();

            h.surface.in_root_scope(|| pattern.set(next_pat.clone()));
            h.render();
            assert_eq!(
                field(&h).0,
                after_switch,
                "must not resurrect dropped overflow digits for paste={paste}"
            );
            assert_eq!(*reports.borrow(), [Validation(expected_val)]);
        }
    }
}

#[test]
fn replay_across_pattern_switch_strips_previous_literals_without_leaking_digits() {
    for raw in [true, false] {
        for mode in ["append", "replace_all"] {
            let mut h = UiHarness::new(move || {
                let model = LocalSignal::new(if raw {
                    "415555".to_owned()
                } else {
                    "+1 (415) 555".to_owned()
                });
                let pattern = LocalSignal::new(MaskPattern::parse(r"\+1 (999) 999-9999"));
                let wide = MaskPattern::parse("9999 9999 9999");
                let mask = InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())));
                let input = if raw {
                    mask.raw_value(model)
                        .on_raw_change(move |text: String| {
                            if text.len() >= 10 {
                                pattern.set(wide.clone());
                            }
                            model.set(text);
                        })
                        .build()
                } else {
                    mask.value(model)
                        .on_change(move |text: String| {
                            if text.chars().filter(char::is_ascii_digit).count() >= 10 {
                                pattern.set(wide.clone());
                            }
                            model.set(text);
                        })
                        .build()
                };
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(input))
                    .build()
            });
            assert_eq!(field(&h).0, "+1 (415) 555");
            if mode == "append" {
                let end = field(&h).0.len();
                splice(&mut h, end, end, "019922");
            } else {
                paste_all(&mut h, "+1 (415) 555-019922");
            }
            assert_eq!(
                field(&h).0,
                "4155 5501 9922",
                "must not leak literal `1` from `+1` prefix (raw={raw} mode={mode})"
            );
        }
    }

    // Non-overflow `value` echo across pattern switch also must not leak `+1` in wave 1.
    let mut h = UiHarness::new(|| {
        let model = LocalSignal::new("+1 (415) 555".to_owned());
        let pattern = LocalSignal::new(MaskPattern::parse(r"\+1 (999) 999-9999"));
        let wide = MaskPattern::parse("9999 9999 9999");
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .value(model)
                    .on_change(move |text: String| {
                        if text.chars().filter(char::is_ascii_digit).count() >= 10 {
                            pattern.set(wide.clone());
                        }
                        model.set(text);
                    })
                    .build(),
            ))
            .build()
    });
    let end = field(&h).0.len();
    splice(&mut h, end, end, "0199");
    assert_eq!(field(&h).0, "4155 5501 99");
}

#[test]
fn next_tick_brand_paste_reports_tick_one_incomplete_when_tick_two_is_not_accepted() {
    for raw in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new("37".to_owned());
            let candidate = LocalSignal::new(String::new());
            slot.set(Some((model, candidate)));
            let pattern = Prop::Derived(Box::new(move || {
                let digits: String = model.get().chars().filter(char::is_ascii_digit).collect();
                if digits.starts_with("37") {
                    amex()
                } else {
                    visa()
                }
            }));
            let v_log = Rc::clone(&log);
            let c_log = Rc::clone(&log);
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(pattern)
                .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c_log.borrow_mut().push(Complete(t)));
            let input = if raw {
                mask.raw_value(model)
                    .on_raw_change(move |t: String| candidate.set(t))
                    .build()
            } else {
                mask.value(model)
                    .on_change(move |t: String| candidate.set(t))
                    .build()
            };
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        let (model, candidate) = out.get().expect("mounted");
        paste_all(&mut h, "4242424242424242");
        assert!(reports.borrow().is_empty());
        // Accept tick 1 (15 digits) WITHOUT accepting tick 2 (16 digits).
        h.surface.in_root_scope(|| model.set(candidate.get()));
        h.render();
        assert_eq!(field(&h).0, "4242 4242 4242 424", "raw={raw}");
        assert_eq!(
            *reports.borrow(),
            [Validation(MaskValidationState::Incomplete {
                filled: 15,
                total: 16
            })],
            "raw={raw}"
        );
    }
}

#[test]
fn evicted_incomplete_answer_updates_validation_so_later_complete_reply_fires() {
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "1234", false);
    h.change_text_with_selection("m", "100", TextSelection::collapsed(3));
    for n in 2001..=2016 {
        let s = n.to_string();
        h.change_text_with_selection("m", &s, TextSelection::collapsed(4));
    }
    h.surface.in_root_scope(|| model.set("100".into()));
    h.render();
    assert_eq!(field(&h).0, "100");
    assert!(reports.borrow().is_empty());

    h.surface.in_root_scope(|| model.set("2016".into()));
    h.render();
    assert_eq!(field(&h).0, "2016");
    assert_eq!(*reports.borrow(), [DONE, Complete("2016".into())]);

    // Evicted Incomplete followed by accepted Incomplete also reconciles callbacks.
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "1234", false);
    h.change_text_with_selection("m", "100", TextSelection::collapsed(3));
    for n in 2001..=2015 {
        let s = n.to_string();
        h.change_text_with_selection("m", &s, TextSelection::collapsed(4));
    }
    h.change_text_with_selection("m", "101", TextSelection::collapsed(3));
    h.surface.in_root_scope(|| model.set("100".into()));
    h.render();
    assert!(reports.borrow().is_empty());
    h.surface.in_root_scope(|| model.set("101".into()));
    h.render();
    assert_eq!(*reports.borrow(), [THREE]);
}

#[test]
fn programmatic_empty_clear_while_proposal_is_pending_is_not_a_prefix_match() {
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "12", false);
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    assert!(reports.borrow().is_empty());

    // Programmatic clear `""` must be Answer::Miss (not a prefix of `"1234"`).
    h.surface.in_root_scope(|| model.set(String::new()));
    h.render();
    assert_eq!(field(&h).0, "");
    assert!(
        reports.borrow().is_empty(),
        "empty string must not prefix-match pending `1234`: {:?}",
        reports.borrow()
    );

    // Because `forget_user()` ran on Miss, a later `"1234"` must also stay silent.
    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    assert_eq!(field(&h).0, "1234");
    assert!(reports.borrow().is_empty());

    // Exact empty proposal (user deletes all characters) still matches `""`.
    h.change_text_with_selection("m", "", TextSelection::collapsed(0));
    h.surface.in_root_scope(|| model.set(String::new()));
    h.render();
    assert_eq!(*reports.borrow(), [Validation(MaskValidationState::Empty)]);
}
