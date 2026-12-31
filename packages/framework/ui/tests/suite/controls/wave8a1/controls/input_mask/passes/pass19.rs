//! Pass 18 adversarial review fixes (2 P1, 4 P2): projected-raw replay matching,
//! next-pattern answer matching, Custom slot output-alphabet projection without double
//! transform, Show unmount inside on_complete/on_validation_change cancelling deferred
//! blur/submit, single-pass fallback literal split caret, and handle editor_snapshot tracking.
use super::*;
use nativeview_reactive::create_effect;
use nativeview_view::{Prop, Show, View, component};

fn pat_tokens(tokens: Vec<MaskToken>) -> MaskPattern {
    MaskPattern::custom(tokens)
}

fn upper_pat(n_upper: usize, sep: Option<char>, n_digit: usize) -> MaskPattern {
    let mut t = vec![MaskToken::Slot(MaskSlotKind::AsciiUppercase); n_upper];
    if let Some(c) = sep {
        t.push(MaskToken::Literal(c));
    }
    t.extend(std::iter::repeat_n(
        MaskToken::Slot(MaskSlotKind::Digit),
        n_digit,
    ));
    pat_tokens(t)
}

fn lower_pat(n_lower: usize, sep: Option<char>, n_digit: usize) -> MaskPattern {
    let mut t = vec![MaskToken::Slot(MaskSlotKind::AsciiLowercase); n_lower];
    if let Some(c) = sep {
        t.push(MaskToken::Literal(c));
    }
    t.extend(std::iter::repeat_n(
        MaskToken::Slot(MaskSlotKind::Digit),
        n_digit,
    ));
    pat_tokens(t)
}

fn mount_switch(
    initial: &'static str,
    start: MaskPattern,
    next: MaskPattern,
    trigger: impl Fn(&str) -> bool + 'static,
) -> (UiHarness, LocalSignal<String>) {
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let h = UiHarness::new(move || {
        let model = LocalSignal::new(initial.to_owned());
        let pattern = LocalSignal::new(start.clone());
        slot.set(Some(model));
        let next_pat = next.clone();
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .raw_value(model)
                    .on_raw_change(move |t: String| {
                        if trigger(&t) {
                            pattern.set(next_pat.clone());
                        }
                        model.set(t);
                    })
                    .build(),
            ))
            .build()
    });
    (h, out.get().expect("mounted"))
}

#[test]
fn p1_1_try_replay_matches_projected_raw_across_narrowing_slot_change_and_case_transforms() {
    // 1. a999 -> 9999 mid-insert
    let (mut h, model) = mount_switch(
        "a123",
        MaskPattern::parse("a999"),
        MaskPattern::parse("9999"),
        |t| t.contains('9'),
    );
    select(&mut h, 1, 1);
    splice(&mut h, 1, 1, "9");
    check_edit(&h, "9123", 1);
    assert_eq!(h.surface.in_root_scope(|| model.get()), "9123");

    // 2. aa-999 -> AAA-999 start-insert
    let (mut h, model) = mount_switch(
        "ab123",
        MaskPattern::parse("aa-999"),
        upper_pat(3, Some('-'), 3),
        |t| t.starts_with('z'),
    );
    select(&mut h, 0, 0);
    splice(&mut h, 0, 0, "z");
    check_edit(&h, "ZAB-123", 1);
    assert_eq!(h.surface.in_root_scope(|| model.get()), "ZAB123");

    // 3. **** -> A9999 start-insert
    let (mut h, model) = mount_switch(
        "1234",
        MaskPattern::parse("****"),
        upper_pat(1, None, 4),
        |t| t.starts_with('a'),
    );
    select(&mut h, 0, 0);
    splice(&mut h, 0, 0, "a");
    check_edit(&h, "A1234", 1);
    assert_eq!(h.surface.in_root_scope(|| model.get()), "A1234");

    // 4a. a9999 -> 99999 replace '1' with '9'
    let (mut h, model) = mount_switch(
        "a1234",
        MaskPattern::parse("a9999"),
        MaskPattern::parse("99999"),
        |t| t.contains('9'),
    );
    select(&mut h, 1, 2);
    splice(&mut h, 1, 2, "9");
    check_edit(&h, "9234", 1);
    assert_eq!(h.surface.in_root_scope(|| model.get()), "9234");

    // 4b. a999-9999 -> 99-99999 replace '3' with '9'
    let (mut h, model) = mount_switch(
        "a1234567",
        MaskPattern::parse("a999-9999"),
        MaskPattern::parse("99-99999"),
        |t| t.contains('9'),
    );
    select(&mut h, 3, 4);
    splice(&mut h, 3, 4, "9");
    check_edit(&h, "12-94567", 4);
    assert_eq!(h.surface.in_root_scope(|| model.get()), "1294567");

    // 5. ***** -> 99999 rejected insert over selection restores "12345" and syncs model
    let (mut h, model) = mount_switch(
        "12345",
        MaskPattern::parse("*****"),
        MaskPattern::parse("99999"),
        |t| t.contains('a'),
    );
    select(&mut h, 1, 3);
    splice(&mut h, 1, 3, "a");
    assert_eq!(field(&h).0, "12345");
    assert_eq!(h.surface.in_root_scope(|| model.get()), "12345");

    // 6a. Narrowing Visa 16 -> Amex 15 syncs model to 15 digits
    let (mut h, model) = mount_switch(
        "4782822463100059",
        MaskPattern::parse("9999 9999 9999 9999"),
        MaskPattern::parse("9999 999999 99999"),
        |t| t.starts_with("37"),
    );
    select(&mut h, 0, 1);
    splice(&mut h, 0, 1, "3");
    assert_eq!(field(&h).0, "3782 822463 10005");
    assert_eq!(h.surface.in_root_scope(|| model.get()), "378282246310005");

    // 6b. AA-999 -> aa-999 syncs model to lowercased raw
    let (mut h, model) = mount_switch(
        "AB123",
        upper_pat(2, Some('-'), 3),
        lower_pat(2, Some('-'), 3),
        |t| t.starts_with('Z'),
    );
    select(&mut h, 0, 1);
    splice(&mut h, 0, 1, "z");
    assert_eq!(field(&h).0, "zb-123");
    assert_eq!(h.surface.in_root_scope(|| model.get()), "zb123");
}

#[test]
fn p1_2_answer_matches_normalizes_prev_pattern_proposals_under_next_pattern() {
    // 1. Derived NextTick a9999 -> A9999
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new(String::new());
        let candidate = LocalSignal::new(String::new());
        slot.set(Some((model, candidate)));
        let pattern = Prop::Derived(Box::new(move || {
            if model.get().is_empty() {
                MaskPattern::parse("a9999")
            } else {
                upper_pat(1, None, 4)
            }
        }));
        let v_log = Rc::clone(&log);
        let c_log = Rc::clone(&log);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(pattern)
                    .raw_value(model)
                    .on_raw_change(move |t: String| candidate.set(t))
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .build(),
            ))
            .build()
    });
    let (model, candidate) = out.get().expect("mounted");
    splice(&mut h, 0, 0, "a1234");
    assert!(reports.borrow().is_empty());
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert_eq!(field(&h).0, "A1234");
    assert_eq!(*reports.borrow(), [DONE, Complete("A1234".into())]);

    // 2. Same-tick NextTick model.set + pattern.set in BOTH orders (a9999 -> A9999)
    for pattern_first in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new(String::new());
            let candidate = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(MaskPattern::parse("a9999"));
            slot.set(Some((model, candidate, pattern)));
            let v_log = Rc::clone(&log);
            let c_log = Rc::clone(&log);
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    InputMask::builder()
                        .test_id("m")
                        .pattern(Prop::Derived(Box::new(move || pattern.get())))
                        .raw_value(model)
                        .on_raw_change(move |t: String| candidate.set(t))
                        .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                        .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                        .build(),
                ))
                .build()
        });
        let (model, candidate, pattern) = out.get().expect("mounted");
        splice(&mut h, 0, 0, "a1234");
        h.surface.in_root_scope(|| {
            if pattern_first {
                pattern.set(upper_pat(1, None, 4));
                model.set(candidate.get());
            } else {
                model.set(candidate.get());
                pattern.set(upper_pat(1, None, 4));
            }
        });
        h.render();
        assert_eq!(field(&h).0, "A1234", "pattern_first={pattern_first}");
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("A1234".into())],
            "pattern_first={pattern_first}"
        );
    }

    // 3. Sync pattern.set("999999") in on_raw_change with NextTick model ("a1234" -> "567890")
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new("a1234".to_owned());
        let candidate = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(MaskPattern::parse("a9999"));
        slot.set(Some((model, candidate)));
        let v_log = Rc::clone(&log);
        let c_log = Rc::clone(&log);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .raw_value(model)
                    .on_raw_change(move |t: String| {
                        pattern.set(MaskPattern::parse("999999"));
                        candidate.set(t);
                    })
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .build(),
            ))
            .build()
    });
    let (model, candidate) = out.get().expect("mounted");
    select(&mut h, 1, 5);
    splice(&mut h, 1, 5, "567890");
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert_eq!(field(&h).0, "567890");
    assert_eq!(reports.borrow().last(), Some(&Complete("567890".into())));
}

#[test]
fn p2_1_replay_preserves_custom_output_alphabet_without_double_transform() {
    fn upper_only(c: char) -> Option<char> {
        c.is_ascii_lowercase().then(|| c.to_ascii_uppercase())
    }
    fn shift(c: char) -> Option<char> {
        match c {
            'a' => Some('b'),
            'b' => Some('c'),
            _ => None,
        }
    }

    // 1. [Digit, Alpha, Alpha] -> [Digit, Custom(upper_only), Custom(upper_only)]
    let start = pat_tokens(vec![
        MaskToken::Slot(MaskSlotKind::Digit),
        MaskToken::Slot(MaskSlotKind::Alpha),
        MaskToken::Slot(MaskSlotKind::Alpha),
    ]);
    let next = pat_tokens(vec![
        MaskToken::Slot(MaskSlotKind::Digit),
        MaskToken::Slot(MaskSlotKind::Custom(upper_only)),
        MaskToken::Slot(MaskSlotKind::Custom(upper_only)),
    ]);
    let (mut h, model) = mount_switch("1AB", start, next, |t| t.starts_with('2'));
    assert_eq!(field(&h).0, "1AB");
    select(&mut h, 0, 1);
    splice(&mut h, 0, 1, "2");
    assert_eq!(field(&h).0, "2AB");
    assert_eq!(h.surface.in_root_scope(|| model.get()), "2AB");

    // 2. [Custom(shift), Digit, Digit] -> [Custom(shift), Custom(shift), Digit, Digit]
    //    inserting '3' at slot 2 must NOT double-shift 'b' -> 'c' (edit-span & fallback).
    for use_fallback in [false, true] {
        let start = pat_tokens(vec![
            MaskToken::Slot(MaskSlotKind::Custom(shift)),
            MaskToken::Slot(MaskSlotKind::Digit),
            MaskToken::Slot(MaskSlotKind::Digit),
        ]);
        let next = pat_tokens(vec![
            MaskToken::Slot(MaskSlotKind::Custom(shift)),
            MaskToken::Slot(MaskSlotKind::Custom(shift)),
            MaskToken::Slot(MaskSlotKind::Digit),
            MaskToken::Slot(MaskSlotKind::Digit),
        ]);
        let (mut h, _) = mount_switch("b12", start, next, |t| t.contains('3'));
        assert_eq!(field(&h).0, "b12");
        if use_fallback {
            // Selection stays at 3..3; send text changed at index 2 so edit_span returns None.
            h.change_text_with_selection("m", "b132", TextSelection::collapsed(3));
        } else {
            select(&mut h, 2, 2);
            splice(&mut h, 2, 2, "3");
        }
        assert!(
            field(&h).0.starts_with('b'),
            "must not double-shift 'b' -> 'c' (fallback={use_fallback}): got {:?}",
            field(&h).0
        );
    }
}

#[test]
fn p2_2_show_unmount_in_on_complete_or_validation_change_cancels_deferred_submit_and_blur() {
    for hide_in_complete in [true, false] {
        for terminal in ["blur", "submit", "ime_blur", "ime_submit"] {
            let reports = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::clone(&reports);
            let out = Rc::new(Cell::new(None::<LocalSignal<String>>));
            let slot = Rc::clone(&out);
            let mut h = UiHarness::new(move || {
                let show = LocalSignal::new(true);
                let model = LocalSignal::new("123".to_owned());
                slot.set(Some(model));
                let mask_log = Rc::clone(&log);
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(Show::new(
                        move || show.get(),
                        move || {
                            let b_log = Rc::clone(&mask_log);
                            let s_log = Rc::clone(&mask_log);
                            let is_ime = terminal == "ime_blur" || terminal == "ime_submit";
                            InputMask::builder()
                                .test_id("m")
                                .pattern(MaskPattern::parse("9999"))
                                .raw_value(model)
                                .on_raw_change(move |t: String| {
                                    if !is_ime {
                                        model.set(t);
                                    }
                                })
                                .on_validation_change(move |status: MaskValidationState| {
                                    if !hide_in_complete && status.is_complete() {
                                        show.set(false);
                                    }
                                })
                                .on_complete(move |_| {
                                    if hide_in_complete {
                                        show.set(false);
                                    }
                                })
                                .on_blur(move |()| b_log.borrow_mut().push(Blur))
                                .on_submit(move |t| s_log.borrow_mut().push(Submit(t)))
                                .build()
                        },
                    )))
                    .build()
            });
            let id = h.find("m");
            if terminal == "ime_blur" || terminal == "ime_submit" {
                let model = out.get().expect("model");
                h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
                send(&mut h, |events, [start]| {
                    events.push_composition(
                        SurfaceId::ROOT,
                        id,
                        start,
                        TextInputEvent::CompositionStart,
                        "",
                    );
                });
                h.surface.in_root_scope(|| model.set("1234".into()));
                h.render();
                send(&mut h, |events, [end, next]| {
                    events.push_composition(
                        SurfaceId::ROOT,
                        id,
                        end,
                        TextInputEvent::CompositionEnd,
                        "",
                    );
                    if terminal == "ime_blur" {
                        events.push_blur(SurfaceId::ROOT, id, next);
                    } else {
                        events.push_submit(SurfaceId::ROOT, id, next, "1234");
                    }
                });
            } else {
                send(&mut h, |events, [edit, end]| {
                    events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
                    if terminal == "blur" {
                        events.push_blur(SurfaceId::ROOT, id, end);
                    } else {
                        events.push_submit(SurfaceId::ROOT, id, end, "1234");
                    }
                });
            }
            assert!(
                h.maybe_find("m").is_none(),
                "hide_in_complete={hide_in_complete} terminal={terminal}"
            );
            assert!(
                reports.borrow().is_empty(),
                "Show unmount must cancel {terminal} (hide_in_complete={hide_in_complete}): {:?}",
                reports.borrow()
            );
        }
    }
}

#[test]
fn p2_3_replay_fallback_caret_preserves_split_literal_context() {
    // 1. "9999-00" -> "9999-9999", fallback caret splits trailing "-00" ("5678-0|099" -> caret 5)
    let (mut h, _) = mount_switch(
        "1234",
        MaskPattern::parse("9999-00"),
        MaskPattern::parse("9999-9999"),
        |t| t.starts_with('5'),
    );
    assert_eq!(field(&h).0, "1234");
    // Selection stays at 4..4 so replacing whole text hits fallback with caret at byte 6.
    h.change_text_with_selection("m", "5678-0099", TextSelection::collapsed(6));
    check_edit(&h, "5678-99", 5);

    // 2. "2099-99-99" -> "9999-99-99", fallback caret inside "202|6-12-31" -> caret 1
    let (mut h2, _) = mount_switch(
        "250101",
        MaskPattern::parse("2099-99-99"),
        MaskPattern::parse("9999-99-99"),
        |t| t.starts_with("26"),
    );
    assert_eq!(field(&h2).0, "2025-01-01");
    h2.change_text_with_selection("m", "2026-12-31", TextSelection::collapsed(3));
    check_edit(&h2, "2612-31", 1);
}

#[component]
fn HandleFillOnAmex(pattern: LocalSignal<MaskPattern>, handle: InputMaskHandle) -> impl View {
    create_effect(move || {
        if pattern.get() == MaskPattern::parse("9999 999999 99999") {
            let _ = handle.set_value("378282246310005");
        }
    });
    AnyView::empty()
}

#[test]
fn p2_4_sibling_handle_set_value_in_same_wave_as_apply_pattern_stays_silent() {
    for sibling_before in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let pat_slot = Rc::new(Cell::new(None::<LocalSignal<MaskPattern>>));
        let out = Rc::clone(&pat_slot);
        let mut h = UiHarness::new(move || {
            let visa = MaskPattern::parse("9999 9999 9999 9999");
            let pattern = LocalSignal::new(visa.clone());
            let handle = InputMaskHandle::new(visa);
            out.set(Some(pattern));
            let v_log = Rc::clone(&log);
            let c_log = Rc::clone(&log);
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pattern.get())))
                .handle(Some(handle))
                .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                .build();
            let sibling = HandleFillOnAmex::new(pattern, handle);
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
        splice(&mut h, 0, 0, "1");
        assert_eq!(field(&h).0, "1");
        reports.borrow_mut().clear();

        h.surface
            .in_root_scope(|| pattern.set(MaskPattern::parse("9999 999999 99999")));
        h.render();
        assert_eq!(
            field(&h).0,
            "3782 822463 10005",
            "sibling_before={sibling_before}"
        );
        assert!(
            reports.borrow().is_empty(),
            "same-wave sibling handle.set_value must stay silent (sibling_before={sibling_before}): {:?}",
            reports.borrow()
        );
    }
}
