//! Pass 15: pattern ticks, reactive replay, evicted answers, and batched blur order.
use super::*;
use nativeview_reactive::create_effect;
use nativeview_view::{Node, Prop, View, component};

const VISA: &str = "9999 9999 9999 9999";
const AMEX: &str = "9999 999999 99999";
const AMEX_DIGITS: &str = "378282246310005";
const VISA_DIGITS: &str = "4242424242424242";
const AMEX_SHOWN: &str = "3782 822463 10005";
const VISA_SHOWN: &str = "4242 4242 4242 4242";
const FIFTEEN: Report = Validation(MaskValidationState::Incomplete {
    filled: 15,
    total: 16,
});
const AMEX_DONE: Report = Validation(MaskValidationState::Complete);

fn visa() -> MaskPattern {
    MaskPattern::parse(VISA)
}
fn amex() -> MaskPattern {
    MaskPattern::parse(AMEX)
}

fn paste_all(h: &mut UiHarness, text: &str) {
    let end = field(h).0.len() as u32;
    select(h, 0, end);
    splice(h, 0, end as usize, text);
}

fn accept_next(h: &mut UiHarness, model: LocalSignal<String>, candidate: LocalSignal<String>) {
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
}

#[component]
fn DrivePattern(
    pattern: LocalSignal<MaskPattern>,
    model: LocalSignal<String>,
    candidate: LocalSignal<String>,
    order: u8,
) -> impl View {
    create_effect(move || {
        let next = candidate.get();
        if next.is_empty() {
            return;
        }
        let next_pat = if next.starts_with('3') { amex() } else { visa() };
        if order == 1 {
            pattern.set(next_pat);
            model.set(next);
        } else {
            model.set(next);
            pattern.set(next_pat);
        }
    });
    AnyView::empty()
}

struct CardMount {
    h: UiHarness,
    reports: Rc<RefCell<Vec<Report>>>,
    model: LocalSignal<String>,
    candidate: LocalSignal<String>,
    pattern: LocalSignal<MaskPattern>,
}

fn mount_card(raw: bool, initial: &'static str, start: MaskPattern) -> CardMount {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let h = UiHarness::new(move || {
        let model = LocalSignal::new(initial.to_owned());
        let candidate = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(start.clone());
        slot.set(Some((model, candidate, pattern)));
        let states = Rc::clone(&log);
        let done = Rc::clone(&log);
        let mask = InputMask::builder()
            .test_id("m")
            .pattern(Prop::Derived(Box::new(move || pattern.get())))
            .on_validation_change(move |status| states.borrow_mut().push(Validation(status)))
            .on_complete(move |text| done.borrow_mut().push(Complete(text)));
        let input = if raw {
            mask.raw_value(model)
                .on_raw_change(move |text: String| candidate.set(text))
                .build()
        } else {
            mask.value(model)
                .on_change(move |text: String| candidate.set(text))
                .build()
        };
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(input))
            .build()
    });
    let (model, candidate, pattern) = out.get().expect("mounted card");
    CardMount {
        h,
        reports,
        model,
        candidate,
        pattern,
    }
}

#[test]
fn value_tick_then_pattern_tick_delivers_complete_and_expand() {
    for raw in [true, false] {
        let CardMount {
            mut h,
            reports,
            model,
            candidate,
            pattern,
        } = mount_card(raw, "", visa());
        paste_all(&mut h, AMEX_DIGITS);
        accept_next(&mut h, model, candidate);
        assert_eq!(*reports.borrow(), [FIFTEEN], "raw={raw}");
        reports.borrow_mut().clear();
        h.surface.in_root_scope(|| pattern.set(amex()));
        h.render();
        assert_eq!(field(&h).0, AMEX_SHOWN, "raw={raw}");
        assert_eq!(
            *reports.borrow(),
            [AMEX_DONE, Complete(AMEX_SHOWN.into())],
            "raw={raw}"
        );

        let CardMount {
            mut h,
            reports,
            model,
            candidate,
            pattern,
        } = mount_card(raw, "", amex());
        paste_all(&mut h, AMEX_DIGITS);
        accept_next(&mut h, model, candidate);
        assert_eq!(
            *reports.borrow(),
            [AMEX_DONE, Complete(AMEX_SHOWN.into())],
            "raw={raw}"
        );
        reports.borrow_mut().clear();
        h.surface.in_root_scope(|| pattern.set(visa()));
        h.render();
        assert_eq!(
            *reports.borrow(),
            [FIFTEEN],
            "expand raw={raw}: {:?}",
            reports.borrow()
        );
    }
}

#[test]
fn pattern_tick_then_value_tick_and_same_tick_orders_complete() {
    for raw in [true, false] {
        let CardMount {
            mut h,
            reports,
            model,
            candidate,
            pattern,
        } = mount_card(raw, "", visa());
        paste_all(&mut h, AMEX_DIGITS);
        h.surface.in_root_scope(|| pattern.set(amex()));
        h.render();
        assert!(reports.borrow().is_empty(), "raw={raw}");
        accept_next(&mut h, model, candidate);
        assert_eq!(
            *reports.borrow(),
            [AMEX_DONE, Complete(AMEX_SHOWN.into())],
            "pattern then value raw={raw}"
        );

        for pattern_first in [false, true] {
            let CardMount {
                mut h,
                reports,
                model,
                candidate,
                pattern,
            } = mount_card(raw, "", visa());
            paste_all(&mut h, AMEX_DIGITS);
            h.surface.in_root_scope(|| {
                if pattern_first {
                    pattern.set(amex());
                    model.set(candidate.get());
                } else {
                    model.set(candidate.get());
                    pattern.set(amex());
                }
            });
            h.render();
            assert_eq!(field(&h).0, AMEX_SHOWN, "raw={raw} pattern_first={pattern_first}");
            assert_eq!(
                *reports.borrow(),
                [AMEX_DONE, Complete(AMEX_SHOWN.into())],
                "same tick raw={raw} pattern_first={pattern_first}"
            );
        }
    }
}

#[test]
fn programmatic_fill_then_pattern_switch_stays_silent() {
    for raw in [true, false] {
        let initial = if raw {
            AMEX_DIGITS
        } else {
            "3782 8224 6310 005"
        };
        let CardMount {
            mut h,
            reports,
            pattern,
            ..
        } = mount_card(raw, initial, visa());
        assert_eq!(field(&h).0, "3782 8224 6310 005");
        h.surface.in_root_scope(|| pattern.set(amex()));
        h.render();
        assert_eq!(field(&h).0, AMEX_SHOWN, "raw={raw}");
        assert!(
            reports.borrow().is_empty(),
            "programmatic raw={raw}: {:?}",
            reports.borrow()
        );
    }
}

fn derived_card(raw: &str) -> MaskPattern {
    MaskPattern::parse(if raw.starts_with("37") { AMEX } else { VISA })
}

struct DerivedMount {
    h: UiHarness,
    reports: Rc<RefCell<Vec<Report>>>,
    model: LocalSignal<String>,
    candidate: LocalSignal<String>,
}

fn mount_derived(
    raw: bool,
    accept: Acceptance,
    initial: &'static str,
    refuse: bool,
    truncate: bool,
) -> DerivedMount {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let h = UiHarness::new(move || {
        let model = LocalSignal::new(initial.to_owned());
        let candidate = LocalSignal::new(String::new());
        slot.set(Some((model, candidate)));
        let pattern = Prop::Derived(Box::new(move || {
            let value = model.get();
            derived_card(&value.chars().filter(char::is_ascii_digit).collect::<String>())
        }));
        let set = move |text: String| {
            if refuse {
                return;
            }
            let next = if truncate {
                text.chars().filter(char::is_ascii_digit).take(4).collect()
            } else {
                text
            };
            match accept {
                Acceptance::Immediate => model.set(next),
                _ => candidate.set(next),
            }
        };
        let states = Rc::clone(&log);
        let done = Rc::clone(&log);
        let mask = InputMask::builder()
            .test_id("m")
            .pattern(pattern)
            .on_validation_change(move |status| states.borrow_mut().push(Validation(status)))
            .on_complete(move |text| done.borrow_mut().push(Complete(text)));
        let input = if raw {
            mask.raw_value(model).on_raw_change(set).build()
        } else {
            mask.value(model).on_change(set).build()
        };
        let sibling = (accept == Acceptance::Sibling).then(|| AcceptLater::new(candidate, model));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((input, sibling)))
            .build()
    });
    let (model, candidate) = out.get().expect("mounted derived");
    DerivedMount {
        h,
        reports,
        model,
        candidate,
    }
}

#[test]
fn derived_pattern_replays_visa_paste_after_amex_prefix() {
    for raw in [true, false] {
        for accept in [
            Acceptance::Immediate,
            Acceptance::Sibling,
            Acceptance::NextTick,
        ] {
            for paste in [VISA_DIGITS, VISA_SHOWN, "42424242424242429999"] {
                let DerivedMount {
                    mut h,
                    reports,
                    model,
                    candidate,
                } = mount_derived(raw, accept, "37", false, false);
                paste_all(&mut h, paste);
                if accept == Acceptance::NextTick {
                    accept_next(&mut h, model, candidate);
                    if h.surface.in_root_scope(|| model.get())
                        != h.surface.in_root_scope(|| candidate.get())
                    {
                        accept_next(&mut h, model, candidate);
                    }
                }
                assert_eq!(
                    field(&h).0,
                    VISA_SHOWN,
                    "raw={raw} paste={paste}"
                );
                let expected = if accept == Acceptance::NextTick {
                    vec![FIFTEEN, DONE, Complete(VISA_SHOWN.into())]
                } else {
                    vec![DONE, Complete(VISA_SHOWN.into())]
                };
                assert_eq!(
                    *reports.borrow(),
                    expected,
                    "raw={raw} paste={paste}: {:?}",
                    reports.borrow()
                );
            }
        }
    }
}

#[test]
fn derived_pattern_replay_honors_refusal_truncation_and_fixed_masks() {
    for raw in [true, false] {
        let DerivedMount {
            mut h,
            reports,
            model,
            ..
        } = mount_derived(raw, Acceptance::Immediate, "37", true, false);
        paste_all(&mut h, VISA_DIGITS);
        assert_eq!(h.surface.in_root_scope(|| model.get()), "37", "raw={raw}");
        assert_eq!(field(&h).0, "37", "raw={raw}");
        assert!(reports.borrow().is_empty(), "refuse raw={raw}");

        let DerivedMount { mut h, model, .. } =
            mount_derived(raw, Acceptance::Immediate, "37", false, true);
        paste_all(&mut h, VISA_DIGITS);
        let kept = h.surface.in_root_scope(|| model.get());
        assert_eq!(kept.chars().filter(char::is_ascii_digit).count(), 4, "raw={raw}");
        assert_eq!(
            field(&h).0.chars().filter(char::is_ascii_digit).count(),
            4,
            "truncate raw={raw}"
        );
    }

    let mut h = mask(MaskPattern::parse("9999"), "");
    splice(&mut h, 0, 0, "12345");
    check_edit(&h, "1234", 4);
}

#[test]
fn uncontrolled_reactive_pattern_replays_the_full_visa_paste() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = UiHarness::new(move || {
        let pattern = LocalSignal::new(amex());
        let states = Rc::clone(&log);
        let done = Rc::clone(&log);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(Prop::Derived(Box::new(move || pattern.get())))
                    .default_value("37")
                    .on_raw_change(move |text: String| {
                        pattern.set(if text.starts_with("37") { amex() } else { visa() });
                    })
                    .on_validation_change(move |status| states.borrow_mut().push(Validation(status)))
                    .on_complete(move |text| done.borrow_mut().push(Complete(text)))
                    .build(),
            ))
            .build()
    });
    paste_all(&mut h, VISA_DIGITS);
    assert_eq!(field(&h).0, VISA_SHOWN);
    assert_eq!(*reports.borrow(), [DONE, Complete(VISA_SHOWN.into())]);
}

fn propose(h: &mut UiHarness, value: &str) {
    h.change_text_with_selection("m", value, TextSelection::collapsed(value.len() as u32));
}

fn reply(h: &mut UiHarness, model: LocalSignal<String>, value: &str) {
    h.surface.in_root_scope(|| model.set(value.to_owned()));
    h.render();
    assert_eq!(field(h).0, value);
}

#[test]
fn evicted_answer_does_not_drop_later_outstanding_replies() {
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "", false);
    for n in 1000..=1016 {
        propose(&mut h, &n.to_string());
    }
    reply(&mut h, model, "1000");
    assert!(reports.borrow().is_empty());
    reply(&mut h, model, "1016");
    assert_eq!(*reports.borrow(), [DONE, Complete("1016".into())]);

    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "", false);
    for n in 1000..=1016 {
        propose(&mut h, &n.to_string());
    }
    reply(&mut h, model, "1000");
    reply(&mut h, model, "9999");
    reply(&mut h, model, "1016");
    assert!(
        reports.borrow().is_empty(),
        "foreign overwrite: {:?}",
        reports.borrow()
    );
}

fn mount_save(accept: Acceptance) -> (UiHarness, Rc<RefCell<Vec<Report>>>) {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let h = UiHarness::new(move || {
        let model = LocalSignal::new("123".to_owned());
        let candidate = LocalSignal::new(String::new());
        let states = Rc::clone(&log);
        let done = Rc::clone(&log);
        let submits = Rc::clone(&log);
        let saves = Rc::clone(&log);
        let mask = InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(model)
            .on_raw_change(move |text: String| match accept {
                Acceptance::Immediate => model.set(text),
                Acceptance::Sibling => candidate.set(text),
                _ => {}
            })
            .on_validation_change(move |status| states.borrow_mut().push(Validation(status)))
            .on_complete(move |text| done.borrow_mut().push(Complete(text)))
            .on_submit(move |text| submits.borrow_mut().push(Submit(text)))
            .on_blur(move |()| log.borrow_mut().push(Blur));
        let sibling = (accept == Acceptance::Sibling).then(|| AcceptLater::new(candidate, model));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                mask.build(),
                sibling,
                Node::new()
                    .test_id("save")
                    .on_press(move |_| saves.borrow_mut().push(Submit("save".into()))),
            )))
            .build()
    });
    (h, reports)
}

#[test]
fn change_blur_and_save_deliver_completion_and_blur_after_reconcile() {
    for accept in [Acceptance::Immediate, Acceptance::Sibling] {
        let (mut h, reports) = mount_save(accept);
        let id = h.find("m");
        let save = h.find("save");
        send(&mut h, |events, [edit, blur, press]| {
            events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
            events.push_blur(SurfaceId::ROOT, id, blur);
            events.push_press(SurfaceId::ROOT, save, press, 4.0, 4.0);
        });
        assert_eq!(
            *reports.borrow(),
            [
                Submit("save".into()),
                DONE,
                Complete("1234".into()),
                Blur,
            ],
            "{:?}",
            reports.borrow()
        );
    }
}

#[test]
fn change_submit_and_ime_blur_deliver_completion_ahead_of_submit_and_blur() {
    let (mut h, reports) = mount_save(Acceptance::Immediate);
    let id = h.find("m");
    send(&mut h, |events, [edit, submit]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
        events.push_submit(SurfaceId::ROOT, id, submit, "1234");
    });
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into()), Submit("1234".into())]
    );

    let (mut h, reports) = mount_save(Acceptance::Immediate);
    let id = h.find("m");
    let save = h.find("save");
    send(&mut h, |events, [start, edit, end, blur, press]| {
        events.push_composition(
            SurfaceId::ROOT,
            id,
            start,
            TextInputEvent::CompositionStart,
            "4",
        );
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            edit,
            "1234",
            TextSelection::collapsed(4),
        );
        events.push_composition(
            SurfaceId::ROOT,
            id,
            end,
            TextInputEvent::CompositionEnd,
            "4",
        );
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_press(SurfaceId::ROOT, save, press, 4.0, 4.0);
    });
    assert_eq!(
        *reports.borrow(),
        [
            Submit("save".into()),
            DONE,
            Complete("1234".into()),
            Blur,
        ],
        "{:?}",
        reports.borrow()
    );
}

#[test]
fn sibling_same_tick_pattern_from_candidate_still_completes() {
    for order in [0, 1] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new(String::new());
            let candidate = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(visa());
            let states = Rc::clone(&log);
            let done = Rc::clone(&log);
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pattern.get())))
                .raw_value(model)
                .on_raw_change(move |text: String| candidate.set(text))
                .on_validation_change(move |status| states.borrow_mut().push(Validation(status)))
                .on_complete(move |text| done.borrow_mut().push(Complete(text)))
                .build();
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new((
                    mask,
                    DrivePattern::new(pattern, model, candidate, order),
                )))
                .build()
        });
        paste_all(&mut h, AMEX_DIGITS);
        assert_eq!(field(&h).0, AMEX_SHOWN, "order={order}");
        assert_eq!(
            *reports.borrow(),
            [AMEX_DONE, Complete(AMEX_SHOWN.into())],
            "order={order}: {:?}",
            reports.borrow()
        );
    }
}
