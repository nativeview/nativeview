//! Pass 17 adversarial review fixes (4 P1, 4 P2, 1 P3): raw-space replay splicing, live handle
//! selection & exact caret preservation, NextTick settled replay clearing, sibling-effect
//! programmatic fill silence, trailing literal stripping, literal-only Show unmount cancellation,
//! IME-held Submit ordering, sync pattern switch in NextTick on_raw_change, and blur edit epoch.
use super::*;
use nativeview_reactive::create_effect;
use nativeview_view::{Prop, Show, View, component};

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

#[component]
fn FillOnAmex(
    pattern: LocalSignal<MaskPattern>,
    model: LocalSignal<String>,
    fill: String,
) -> impl View {
    create_effect(move || {
        if pattern.get() == amex() {
            model.set(fill.clone());
        }
    });
    AnyView::empty()
}

#[test]
fn p1_1_replay_splices_prev_raw_before_applying_narrower_or_incompatible_pattern() {
    // 1. Narrower pattern (Visa 16 -> Amex 15): deleting leading digit must preserve trailing '5'.
    let mut h = UiHarness::new(|| {
        let model = LocalSignal::new("5378282246310005".to_owned());
        let pattern = Prop::Derived(Box::new(move || {
            if model.get().starts_with("37") {
                amex()
            } else {
                visa()
            }
        }));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(pattern)
                    .raw_value(model)
                    .on_raw_change(move |t: String| model.set(t))
                    .build(),
            ))
            .build()
    });
    assert_eq!(field(&h).0, "5378 2822 4631 0005");
    select(&mut h, 0, 1);
    splice(&mut h, 0, 1, "4");
    assert_eq!(field(&h).0, "4378 2822 4631 0005");
    select(&mut h, 1, 1);
    splice(&mut h, 0, 1, "");
    assert_eq!(
        field(&h).0,
        "3782 822463 10005",
        "narrowing Visa -> Amex must keep the 15th digit '5'"
    );

    // 2. Incompatible slot kinds (a9999 -> 99999): deleting leading alpha must keep '1234'.
    let mut h2 = UiHarness::new(|| {
        let model = LocalSignal::new("a1234".to_owned());
        let pattern = Prop::Derived(Box::new(move || {
            let v = model.get();
            if v.starts_with(|c: char| c.is_ascii_alphabetic()) {
                MaskPattern::parse("a9999")
            } else {
                MaskPattern::parse("99999")
            }
        }));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(pattern)
                    .raw_value(model)
                    .on_raw_change(move |t: String| model.set(t))
                    .build(),
            ))
            .build()
    });
    assert_eq!(field(&h2).0, "a1234");
    select(&mut h2, 0, 1);
    splice(&mut h2, 0, 1, "x");
    assert_eq!(field(&h2).0, "x1234");
    select(&mut h2, 1, 1);
    splice(&mut h2, 0, 1, "");
    assert_eq!(
        field(&h2).0,
        "1234",
        "switching a9999 -> 99999 on Backspace must keep '1234', not drop '1'"
    );
}

#[test]
fn p1_2_replay_uses_live_handle_selection_and_preserves_caret_across_pattern_switch() {
    for send_select in [true, false] {
        let mut h = UiHarness::new(|| {
            let model = LocalSignal::new("378282246310005".to_owned());
            let pattern = Prop::Derived(Box::new(move || {
                if model.get().starts_with("37") {
                    amex()
                } else {
                    visa()
                }
            }));
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    InputMask::builder()
                        .test_id("m")
                        .pattern(pattern)
                        .raw_value(model)
                        .on_raw_change(move |t: String| model.set(t))
                        .build(),
                ))
                .build()
        });
        assert_eq!(field(&h).0, "3782 822463 10005");
        if send_select {
            // Updates InputMaskHandle's non-reactive selection (not InputMaskState::selection).
            select(&mut h, 0, 0);
        }
        // Insert '4' at 0..0 -> switches Amex -> Visa and keeps all 16 digits with caret 1..1.
        splice(&mut h, 0, 0, "4");
        check_edit(&h, "4378 2822 4631 0005", 1);
        let row = h
            .surface
            .store()
            .try_row::<TextInputTable>(h.find("m"))
            .expect("field");
        assert_eq!(
            (row.selection_start(), row.selection_end()),
            (1, 1),
            "caret must stay at 1..1 after prefix insert (send_select={send_select})"
        );
    }
}

#[test]
fn p1_3_next_tick_settled_edit_under_same_pattern_clears_stale_replay() {
    for raw in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let change_count = Rc::new(Cell::new(0usize));
        let changes = Rc::clone(&change_count);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new(String::new());
            let candidate = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(amex());
            slot.set(Some((model, candidate, pattern)));
            let v_log = Rc::clone(&log);
            let c_log = Rc::clone(&log);
            let ch = Rc::clone(&changes);
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pattern.get())))
                .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c_log.borrow_mut().push(Complete(t)));
            let input = if raw {
                mask.raw_value(model)
                    .on_raw_change(move |t: String| {
                        ch.set(ch.get() + 1);
                        candidate.set(t);
                    })
                    .build()
            } else {
                mask.value(model)
                    .on_change(move |t: String| {
                        ch.set(ch.get() + 1);
                        candidate.set(t);
                    })
                    .build()
            };
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        let (model, candidate, pattern) = out.get().expect("mounted");

        // Tick 1: paste 16 digits under Amex (drops trailing '9').
        paste_all(&mut h, "3782822463100059");
        assert!(reports.borrow().is_empty());

        // Tick 2: parent accepts the 15-digit Amex value under the same pattern.
        h.surface.in_root_scope(|| model.set(candidate.get()));
        h.render();
        assert_eq!(field(&h).0, "3782 822463 10005", "raw={raw}");
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("3782 822463 10005".into())],
            "raw={raw}"
        );
        reports.borrow_mut().clear();
        change_count.set(0);

        // Tick 3: later pattern switch to Visa must NOT resurrect '9' or emit changes.
        h.surface.in_root_scope(|| pattern.set(visa()));
        h.render();
        assert_eq!(
            field(&h).0,
            "3782 8224 6310 005",
            "NextTick settled edit must not resurrect '9' (raw={raw})"
        );
        assert_eq!(change_count.get(), 0, "zero change emissions (raw={raw})");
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
fn p1_4_sibling_effect_programmatic_model_write_on_pattern_switch_stays_silent() {
    for raw in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let pat_slot = Rc::new(Cell::new(None::<LocalSignal<MaskPattern>>));
        let out = Rc::clone(&pat_slot);
        let fill = if raw {
            "378282246310005".to_owned()
        } else {
            "3782 822463 10005".to_owned()
        };
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(visa());
            out.set(Some(pattern));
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
                .children(AnyView::new((
                    input,
                    FillOnAmex::new(pattern, model, fill.clone()),
                )))
                .build()
        });
        let pattern = pat_slot.get().expect("pattern");
        splice(&mut h, 0, 0, "1");
        assert_eq!(field(&h).0, "1");
        reports.borrow_mut().clear();

        // Wave 1 pattern effect runs before sibling; Wave 2 sibling programmatic write must
        // cancel the premature pattern acceptance and stay silent.
        h.surface.in_root_scope(|| pattern.set(amex()));
        h.render();
        assert_eq!(field(&h).0, "3782 822463 10005", "raw={raw}");
        assert!(
            reports.borrow().is_empty(),
            "sibling programmatic fill must stay silent (raw={raw}): {:?}",
            reports.borrow()
        );
    }
}

#[test]
fn p2_1_replay_strips_trailing_literals_of_previous_pattern() {
    for (prev_spec, next_spec, pasted, expected) in [
        ("9999-00", "9999-9999", "5678-00", "5678"),
        ("9999 USD", "**** ****", "5678 USD", "5678"),
    ] {
        for raw in [true, false] {
            let mut h = UiHarness::new(move || {
                let model = LocalSignal::new("1234".to_owned());
                let pattern = LocalSignal::new(MaskPattern::parse(prev_spec));
                let next_pat = MaskPattern::parse(next_spec);
                let mask = InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())));
                let input = if raw {
                    mask.raw_value(model)
                        .on_raw_change(move |t: String| {
                            if t.starts_with('5') {
                                pattern.set(next_pat.clone());
                            }
                            model.set(t);
                        })
                        .build()
                } else {
                    mask.value(model)
                        .on_change(move |t: String| {
                            if t.starts_with('5') {
                                pattern.set(next_pat.clone());
                            }
                            model.set(t);
                        })
                        .build()
                };
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(input))
                    .build()
            });
            paste_all(&mut h, pasted);
            assert_eq!(
                field(&h).0,
                expected,
                "trailing literals of `{prev_spec}` must not leak into `{next_spec}` (raw={raw})"
            );
        }
    }
}

#[test]
fn p2_2_show_unmount_in_literal_only_on_change_cancels_same_batch_blur_and_submit() {
    for terminal in ["blur", "submit"] {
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
                        let b_log = Rc::clone(&mask_log);
                        let s_log = Rc::clone(&mask_log);
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::us_phone())
                            .on_change(move |_: String| show.set(false))
                            .on_blur(move |()| b_log.borrow_mut().push(Blur))
                            .on_submit(move |t| s_log.borrow_mut().push(Submit(t)))
                            .build()
                    },
                )))
                .build()
        });
        let id = h.find("m");
        send(&mut h, |events, [edit, end]| {
            events.push_text_change(SurfaceId::ROOT, id, edit, "(");
            if terminal == "blur" {
                events.push_blur(SurfaceId::ROOT, id, end);
            } else {
                events.push_submit(SurfaceId::ROOT, id, end, "(");
            }
        });
        assert!(h.maybe_find("m").is_none(), "terminal={terminal}");
        assert!(
            reports.borrow().is_empty(),
            "literal-only Show unmount must cancel {terminal}: {:?}",
            reports.borrow()
        );
    }
}

#[test]
fn p2_3_on_submit_waits_for_ime_held_pending_answer_before_firing() {
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "123", false);
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    assert!(reports.borrow().is_empty());

    let id = h.find("m");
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
    assert_eq!(field(&h).0, "123");
    assert!(reports.borrow().is_empty());

    send(&mut h, |events, [end, submit]| {
        events.push_composition(
            SurfaceId::ROOT,
            id,
            end,
            TextInputEvent::CompositionEnd,
            "",
        );
        events.push_submit(SurfaceId::ROOT, id, submit, "1234");
    });
    assert_eq!(field(&h).0, "1234");
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into()), Submit("1234".into())]
    );
}

#[test]
fn p2_4_sync_pattern_switch_in_on_raw_change_with_next_tick_model_still_proposes_and_replays() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new("37".to_owned());
        let candidate = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(amex());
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
                        pattern.set(if t.starts_with("37") { amex() } else { visa() });
                        candidate.set(t);
                    })
                    .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .build(),
            ))
            .build()
    });
    let (model, candidate) = out.get().expect("mounted");

    // Tick 1: synchronous pattern.set(visa()) inside on_raw_change while model stays "37".
    paste_all(&mut h, "4242424242424242");
    assert_eq!(field(&h).0, "37");
    assert!(reports.borrow().is_empty(), "{:?}", reports.borrow());

    // Tick 2: parent accepts first emission (15 digits) -> replays 16th digit into candidate.
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert_eq!(field(&h).0, "4242 4242 4242 424");
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete {
            filled: 15,
            total: 16
        })]
    );

    // Tick 3: parent accepts replayed 16 digits -> completes cleanly.
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert_eq!(field(&h).0, "4242 4242 4242 4242");
    assert_eq!(
        *reports.borrow(),
        [
            Validation(MaskValidationState::Incomplete {
                filled: 15,
                total: 16
            }),
            DONE,
            Complete("4242 4242 4242 4242".into()),
        ]
    );
}

#[test]
fn p3_1_same_batch_change_blur_focus_change_preserves_second_edit_proposal() {
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "", false);
    let id = h.find("m");
    send(&mut h, |events, [edit1, blur, focus, edit2]| {
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            edit1,
            "12",
            TextSelection::collapsed(2),
        );
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_focus(SurfaceId::ROOT, id, focus);
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            edit2,
            "1234",
            TextSelection::collapsed(4),
        );
    });
    assert_eq!(*reports.borrow(), [Blur]);
    reports.borrow_mut().clear();

    // Deferred blur from Edit 1 must NOT wipe Edit 2's pending proposal "1234".
    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    assert_eq!(field(&h).0, "1234");
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())]);
}
