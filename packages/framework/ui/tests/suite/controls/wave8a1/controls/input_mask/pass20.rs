//! Pass 19 adversarial review fixes (3 P1, 2 P2, 1 P3): pre-sanitized parent refusal and
//! proposal classification, NextTick replay re-emission sync, formatted `value(model)` replay
//! sync, zero-alloc monotonic handle write_epoch detection, and same-batch Press+Blur ordering.
use super::*;
use nativeview_reactive::create_effect;
use nativeview_view::{Node, Prop, Show, View, component};

fn amex() -> MaskPattern {
    MaskPattern::parse("9999 999999 99999")
}

fn visa() -> MaskPattern {
    MaskPattern::parse("9999 9999 9999 9999")
}

fn case_pat(upper: bool, n_alpha: usize, sep: Option<char>, n_digit: usize) -> MaskPattern {
    let slot = if upper {
        MaskSlotKind::AsciiUppercase
    } else {
        MaskSlotKind::AsciiLowercase
    };
    let mut t = vec![MaskToken::Slot(slot); n_alpha];
    if let Some(c) = sep {
        t.push(MaskToken::Literal(c));
    }
    t.extend(std::iter::repeat_n(
        MaskToken::Slot(MaskSlotKind::Digit),
        n_digit,
    ));
    MaskPattern::custom(t)
}

fn paste_all(h: &mut UiHarness, text: &str) {
    let end = field(h).0.len() as u32;
    select(h, 0, end);
    splice(h, 0, end as usize, text);
}

struct NextTickHarness {
    h: UiHarness,
    reports: Rc<RefCell<Vec<Report>>>,
    model: LocalSignal<String>,
    candidate: LocalSignal<String>,
    pattern: LocalSignal<MaskPattern>,
}

fn mount_next_tick(
    raw: bool,
    initial: &'static str,
    start: MaskPattern,
    derived_from_model: Option<(&'static str, MaskPattern)>,
) -> NextTickHarness {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let h = UiHarness::new(move || {
        let model = LocalSignal::new(initial.to_owned());
        let candidate = LocalSignal::new(String::new());
        let explicit_pat = LocalSignal::new(start.clone());
        slot.set(Some((model, candidate, explicit_pat)));
        let start_copy = start.clone();
        let pattern = match derived_from_model.clone() {
            Some((orig, next_pat)) => Prop::Derived(Box::new(move || {
                if model.get() != orig {
                    next_pat.clone()
                } else {
                    start_copy.clone()
                }
            })),
            None => Prop::Derived(Box::new(move || explicit_pat.get())),
        };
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
    let (model, candidate, pattern) = out.get().expect("mounted");
    NextTickHarness {
        h,
        reports,
        model,
        candidate,
        pattern,
    }
}

#[test]
fn p1_1a_refused_edit_with_sync_pattern_switch_proposes_instead_of_accepting_or_replaying() {
    #[derive(Clone, Copy)]
    enum Op {
        Paste(&'static str),
        Append(&'static str),
        BackspaceEnd,
        Clear,
    }
    let cases = [
        ("999a->9999 paste", MaskPattern::parse("999a"), MaskPattern::parse("9999"), "123a", Op::Paste("1234"), "123", false),
        ("999a->9999 paste reassert", MaskPattern::parse("999a"), MaskPattern::parse("9999"), "123a", Op::Paste("1234"), "123", true),
        ("a999->A9999 paste", MaskPattern::parse("a999"), case_pat(true, 1, None, 4), "a123", Op::Paste("A1234"), "A123", false),
        ("aaa->999 append", MaskPattern::parse("aaa"), MaskPattern::parse("999"), "ab", Op::Append("c"), "", false),
        ("999a->9999 backspace", MaskPattern::parse("999a"), MaskPattern::parse("9999"), "123a", Op::BackspaceEnd, "123", false),
        ("aaa->999 clear", MaskPattern::parse("aaa"), MaskPattern::parse("999"), "ab", Op::Clear, "", false),
    ];

    for (label, start, next, initial, op, expected, reassert) in cases {
        for raw in [true, false] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let emissions = Rc::new(Cell::new(0usize));
            let log = Rc::clone(&reports);
            let count = Rc::clone(&emissions);
            let (start_pat, next_pat) = (start.clone(), next.clone());
            let mut h = UiHarness::new(move || {
                let model = LocalSignal::new(initial.to_owned());
                let pattern = LocalSignal::new(start_pat.clone());
                let next_p = next_pat.clone();
                let (v_log, c_log, em) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&count));
                let on_edit = move |_t: String| {
                    em.set(em.get() + 1);
                    pattern.set(next_p.clone());
                    if reassert {
                        model.set(initial.to_owned());
                    }
                };
                let mask = InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)));
                let input = if raw {
                    mask.raw_value(model).on_raw_change(on_edit).build()
                } else {
                    mask.value(model).on_change(on_edit).build()
                };
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(input))
                    .build()
            });
            match op {
                Op::Paste(text) => paste_all(&mut h, text),
                Op::Append(text) => {
                    let end = field(&h).0.len();
                    select(&mut h, end as u32, end as u32);
                    splice(&mut h, end, end, text);
                }
                Op::BackspaceEnd => {
                    let end = field(&h).0.len();
                    select(&mut h, end as u32, end as u32);
                    splice(&mut h, end - 1, end, "");
                }
                Op::Clear => paste_all(&mut h, ""),
            }
            assert_eq!(field(&h).0, expected, "{label} raw={raw}");
            assert_eq!(
                emissions.get(),
                1,
                "refused edit must not replay or emit twice ({label} raw={raw})"
            );
            assert!(
                reports.borrow().is_empty(),
                "refused edit must stay silent ({label} raw={raw}): {:?}",
                reports.borrow()
            );
        }
    }
}

#[test]
fn p1_1b_next_tick_narrowing_and_case_transform_tick3_sync_preserves_user_owned() {
    // 1. Visa 16 -> Amex 15 -> Tick 3 model sync -> Tick 4 Visa 16 reports Incomplete { 15, 16 }.
    let NextTickHarness {
        mut h,
        reports,
        model,
        candidate,
        pattern,
    } = mount_next_tick(true, "47828224631000", visa(), None);
    paste_all(&mut h, "3782822463100059");
    assert_eq!(
        h.surface.in_root_scope(|| candidate.get()),
        "3782822463100059"
    );
    h.surface.in_root_scope(|| {
        pattern.set(amex());
        model.set(candidate.get());
    });
    h.render();
    assert_eq!(field(&h).0, "3782 822463 10005");
    assert_eq!(
        h.surface.in_root_scope(|| candidate.get()),
        "378282246310005"
    );
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("3782 822463 10005".into())]
    );
    reports.borrow_mut().clear();

    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert!(reports.borrow().is_empty(), "{:?}", reports.borrow());

    h.surface.in_root_scope(|| pattern.set(visa()));
    h.render();
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete {
            filled: 15,
            total: 16
        })],
        "Tick-3 sync must preserve user_owned across Tick-4 pattern switch"
    );

    // 2. AA-999 -> aa-999 -> Tick 3 sync -> Tick 4 aa-9999 reports Incomplete { 5, 6 }.
    let NextTickHarness {
        mut h,
        reports,
        model,
        candidate,
        pattern,
    } = mount_next_tick(true, "AB123", case_pat(true, 2, Some('-'), 3), None);
    select(&mut h, 0, 1);
    splice(&mut h, 0, 1, "z");
    h.surface.in_root_scope(|| {
        pattern.set(case_pat(false, 2, Some('-'), 3));
        model.set(candidate.get());
    });
    h.render();
    assert_eq!(h.surface.in_root_scope(|| candidate.get()), "zb123");
    reports.borrow_mut().clear();

    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert!(reports.borrow().is_empty());

    h.surface
        .in_root_scope(|| pattern.set(case_pat(false, 2, Some('-'), 4)));
    h.render();
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete {
            filled: 5,
            total: 6
        })]
    );
}

#[test]
fn p1_2_next_tick_disjoint_pattern_switch_matches_pre_sanitized_proposal_and_rejects_clear() {
    for raw in [true, false] {
        for derived in [false, true] {
            let NextTickHarness {
                mut h,
                reports,
                model,
                candidate,
                pattern,
            } = mount_next_tick(
                raw,
                "xyz",
                MaskPattern::parse("aaaa"),
                derived.then(|| ("xyz", MaskPattern::parse("9999"))),
            );
            select(&mut h, 0, 3);
            splice(&mut h, 0, 3, "abc1234");
            assert_eq!(h.surface.in_root_scope(|| candidate.get()), "abc");

            h.surface.in_root_scope(|| {
                if !derived {
                    pattern.set(MaskPattern::parse("9999"));
                }
                model.set(candidate.get());
            });
            h.render();
            assert_eq!(
                h.surface.in_root_scope(|| candidate.get()),
                "1234",
                "raw={raw} derived={derived}: pre-sanitized 'abc' must match and replay '1234'"
            );

            h.surface.in_root_scope(|| model.set(candidate.get()));
            h.render();
            assert_eq!(field(&h).0, "1234", "raw={raw} derived={derived}");
            assert_eq!(
                reports.borrow().last(),
                Some(&Complete("1234".into())),
                "raw={raw} derived={derived}: {:?}",
                reports.borrow()
            );
        }

        // Programmatic clear `model.set("")` while "abc" is pending must still Miss and wipe replay.
        let NextTickHarness {
            mut h,
            reports,
            model,
            candidate,
            pattern,
        } = mount_next_tick(raw, "xyz", MaskPattern::parse("aaaa"), None);
        select(&mut h, 0, 3);
        splice(&mut h, 0, 3, "abc1234");
        h.surface.in_root_scope(|| {
            pattern.set(MaskPattern::parse("9999"));
            model.set(String::new());
        });
        h.render();
        assert_eq!(field(&h).0, "", "raw={raw}");
        assert_eq!(
            h.surface.in_root_scope(|| candidate.get()),
            "abc",
            "programmatic clear must NOT replay '1234' (raw={raw})"
        );
        assert!(reports.borrow().is_empty(), "raw={raw}: {:?}", reports.borrow());
    }
}

#[test]
fn p1_3_try_replay_reemits_formatted_value_when_raw_unchanged_preventing_literal_leak() {
    // 1. Immediate value(model): appending "0199" switches "+1 (999) 999-9999" -> "9999 9999 9999"
    //    and MUST sync `model` to "4155 5501 99" so a refused Tick-2 edit cannot leak '+1'.
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new("+1 (415) 555".to_owned());
        let pattern = LocalSignal::new(MaskPattern::parse(r"\+1 (999) 999-9999"));
        let refuse = LocalSignal::new(false);
        slot.set(Some((model, refuse)));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .value(model)
                    .on_change(move |t: String| {
                        if refuse.get() {
                            return;
                        }
                        if t.contains("0199") {
                            pattern.set(MaskPattern::parse("9999 9999 9999"));
                        }
                        model.set(t);
                    })
                    .build(),
            ))
            .build()
    });
    let (model, refuse) = out.get().expect("mounted");
    let end = field(&h).0.len();
    select(&mut h, end as u32, end as u32);
    splice(&mut h, end, end, "0199");
    assert_eq!(field(&h).0, "4155 5501 99");
    assert_eq!(
        h.surface.in_root_scope(|| model.get()),
        "4155 5501 99",
        "value(model) must be synced to the replayed formatted string"
    );

    h.surface.in_root_scope(|| refuse.set(true));
    let end2 = field(&h).0.len();
    select(&mut h, end2 as u32, end2 as u32);
    splice(&mut h, end2, end2, "2");
    assert_eq!(
        field(&h).0,
        "4155 5501 99",
        "refused edit must NOT re-parse stale '+1 (415) 555-0199' and leak '1'"
    );

    // 2. NextTick value(model): Tick 3 sync of replayed formatted display preserves user_owned.
    let NextTickHarness {
        mut h,
        reports,
        model,
        candidate,
        pattern,
    } = mount_next_tick(
        false,
        "+1 (415) 555",
        MaskPattern::parse(r"\+1 (999) 999-9999"),
        None,
    );
    let end = field(&h).0.len();
    select(&mut h, end as u32, end as u32);
    splice(&mut h, end, end, "0199");
    h.surface.in_root_scope(|| {
        pattern.set(MaskPattern::parse("9999 9999 9999"));
        model.set(candidate.get());
    });
    h.render();
    assert_eq!(h.surface.in_root_scope(|| candidate.get()), "4155 5501 99");
    reports.borrow_mut().clear();

    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert!(reports.borrow().is_empty());

    h.surface
        .in_root_scope(|| pattern.set(MaskPattern::parse("9999 9999 9999 99")));
    h.render();
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete {
            filled: 10,
            total: 14
        })]
    );
}

#[component]
fn SameValueHandleOnAmex(
    pattern: LocalSignal<MaskPattern>,
    handle: InputMaskHandle,
    set_pattern_mode: bool,
) -> impl View {
    create_effect(move || {
        if pattern.get() == amex() {
            if set_pattern_mode {
                let _ = handle.write(|s| s.set_pattern(amex()));
            } else {
                let _ = handle.set_value("378282246310005");
            }
        }
    });
    AnyView::empty()
}

#[test]
fn p2_1_same_wave_same_value_and_same_pattern_handle_writes_stay_silent() {
    for sibling_before in [false, true] {
        for set_pattern_mode in [false, true] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let pat_slot = Rc::new(Cell::new(None::<LocalSignal<MaskPattern>>));
            let out = Rc::clone(&pat_slot);
            let mut h = UiHarness::new(move || {
                let pattern = LocalSignal::new(visa());
                let handle = InputMaskHandle::new(visa());
                out.set(Some(pattern));
                let (v_log, c_log) = (Rc::clone(&log), Rc::clone(&log));
                let mask = InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .handle(Some(handle))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .build();
                let sibling = SameValueHandleOnAmex::new(pattern, handle, set_pattern_mode);
                let children = if sibling_before {
                    AnyView::new((sibling, mask))
                } else {
                    AnyView::new((mask, sibling))
                };
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(children)
                    .build()
            });
            let pattern = pat_slot.get().expect("pattern");
            paste_all(&mut h, "378282246310005");
            assert_eq!(field(&h).0, "3782 8224 6310 005");
            reports.borrow_mut().clear();

            h.surface.in_root_scope(|| pattern.set(amex()));
            h.render();
            assert_eq!(field(&h).0, "3782 822463 10005");
            assert!(
                reports.borrow().is_empty(),
                "sibling_before={sibling_before} set_pattern_mode={set_pattern_mode}: {:?}",
                reports.borrow()
            );
        }
    }
}

#[test]
fn p2_2_same_batch_press_accept_or_unmount_before_blur_reconciles_first() {
    for terminal in ["blur", "submit"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new("123".to_owned());
            let candidate = LocalSignal::new(String::new());
            let (v_log, c_log, b_log, s_log) = (
                Rc::clone(&log),
                Rc::clone(&log),
                Rc::clone(&log),
                Rc::clone(&log),
            );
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
                        .on_submit(move |t| s_log.borrow_mut().push(Submit(t)))
                        .build(),
                    Node::new()
                        .test_id("accept")
                        .on_press(move |_| model.set(candidate.get())),
                )))
                .build()
        });
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(reports.borrow().is_empty());

        let (id, accept) = (h.find("m"), h.find("accept"));
        send(&mut h, |events, [press, end]| {
            events.push_press(SurfaceId::ROOT, accept, press, 4.0, 4.0);
            if terminal == "blur" {
                events.push_blur(SurfaceId::ROOT, id, end);
            } else {
                events.push_submit(SurfaceId::ROOT, id, end, "1234");
            }
        });
        let expected_end = if terminal == "blur" {
            Blur
        } else {
            Submit("1234".into())
        };
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("1234".into()), expected_end],
            "terminal={terminal}: {:?}",
            reports.borrow()
        );
    }

    // Same-batch [Press(unmount -> show.set(false)), Blur] cancels Blur even with no pending edits.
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
                    .test_id("unmount")
                    .on_press(move |_| show.set(false)),
            )))
            .build()
    });
    let (id, btn) = (h.find("m"), h.find("unmount"));
    send(&mut h, |events, [press, blur]| {
        events.push_press(SurfaceId::ROOT, btn, press, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, blur);
    });
    assert!(h.maybe_find("m").is_none());
    assert!(reports.borrow().is_empty(), "{:?}", reports.borrow());

    // Repeated [Focus, Blur] without typing still fires on_blur every time.
    let blurs = Rc::new(Cell::new(0usize));
    let count = Rc::clone(&blurs);
    let mut h3 = UiHarness::new(move || {
        let c = Rc::clone(&count);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .on_blur(move |()| c.set(c.get() + 1))
                    .build(),
            ))
            .build()
    });
    let id = h3.find("m");
    for _ in 0..2 {
        send(&mut h3, |events, [focus, blur]| {
            events.push_focus(SurfaceId::ROOT, id, focus);
            events.push_blur(SurfaceId::ROOT, id, blur);
        });
    }
    assert_eq!(blurs.get(), 2);
}
