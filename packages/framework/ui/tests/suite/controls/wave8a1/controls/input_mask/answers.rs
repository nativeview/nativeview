//! Distinguish replies to user edits from unrelated model writes.
use super::*;
use nativeview_view::Prop;

const TWO: Report = Validation(MaskValidationState::Incomplete {
    filled: 2,
    total: 4,
});

impl Field {
    fn answer(&mut self, value: &str) {
        self.h
            .surface
            .in_root_scope(|| self.model.set(value.to_owned()));
        self.h.render();
        assert_eq!(field(&self.h).0, value);
    }

    fn input(&mut self, value: &str) {
        self.h
            .change_text_with_selection("m", value, TextSelection::collapsed(value.len() as u32));
    }

    fn compose(&mut self, event: TextInputEvent) {
        let id = self.h.find("m");
        send(&mut self.h, |events, [at]| {
            events.push_composition(SurfaceId::ROOT, id, at, event, "");
        });
    }
}

#[test]
fn silent_refusal_and_programmatic_fills_do_not_complete_the_edit() {
    for case in ["fill", "refuse", "truncate", "rewrite", "blur", "consume"] {
        let accept = match case {
            "truncate" => Acceptance::Truncate,
            "consume" => Acceptance::Consume,
            _ => Acceptance::NextTick,
        };
        let mut f = mount(accept, if case == "consume" { "" } else { "123" }, false);
        if case != "fill" {
            f.input("1234");
        }
        if case == "rewrite" {
            f.answer("123");
        }
        if case == "blur" {
            let id = f.h.find("m");
            send(&mut f.h, |events, [at]| {
                events.push_blur(SurfaceId::ROOT, id, at);
            });
            assert_eq!(*f.reports.borrow(), [Blur]);
            f.reports.borrow_mut().clear();
        }
        f.answer(if case == "consume" { "5678" } else { "9999" });
        assert!(
            f.reports.borrow().is_empty(),
            "{case}: {:?}",
            f.reports.borrow()
        );
    }
}

#[test]
fn blur_reset_or_explicit_refusal_consumes_even_a_matching_target() {
    for case in ["blur", "reset", "truncate", "rewrite", "consume"] {
        let accept = match case {
            "truncate" => Acceptance::Truncate,
            "consume" => Acceptance::Consume,
            _ => Acceptance::NextTick,
        };
        let mut f = mount(
            accept,
            if matches!(case, "truncate" | "rewrite") {
                "123"
            } else {
                ""
            },
            false,
        );
        f.input("1234");
        match case {
            "blur" => {
                let id = f.h.find("m");
                send(&mut f.h, |events, [at]| {
                    events.push_blur(SurfaceId::ROOT, id, at);
                });
                f.reports.borrow_mut().clear();
            }
            "reset" => {
                f.h.surface.in_root_scope(|| {
                    let _ = f.handle.set_value("");
                });
                f.h.render();
            }
            "rewrite" => f.answer("123"),
            _ => {}
        }
        f.answer("1234");
        assert!(
            f.reports.borrow().is_empty(),
            "{case}: {:?}",
            f.reports.borrow()
        );
    }
}

#[test]
fn successive_answers_preserve_every_pending_transition() {
    for (first, second, expected) in [
        ("123", "1234", vec![THREE, DONE, Complete("1234".into())]),
        ("12", "1234", vec![TWO, DONE, Complete("1234".into())]),
        ("1234", "12", vec![DONE, Complete("1234".into()), TWO]),
    ] {
        let mut f = mount(Acceptance::NextTick, "", false);
        f.input(first);
        f.input(second);
        assert!(f.reports.borrow().is_empty());
        f.answer(first);
        f.answer(second);
        assert_eq!(*f.reports.borrow(), expected, "{first} -> {second}");
    }
}

#[test]
fn no_op_edits_and_cancelled_composition_preserve_a_pending_answer() {
    for case in ["invalid", "echo", "cancel", "during", "blur"] {
        let mut f = mount(Acceptance::NextTick, "123", false);
        f.input("1234");
        match case {
            "invalid" => f.input("123x"),
            "echo" => f.input("123"),
            _ => {
                f.compose(TextInputEvent::CompositionStart);
                if case == "cancel" {
                    f.input("123あ");
                    f.input("123");
                }
                if matches!(case, "during" | "blur") {
                    f.h.surface.in_root_scope(|| f.model.set("1234".into()));
                    f.h.render();
                    assert_eq!(field(&f.h).0, "123");
                    assert!(f.reports.borrow().is_empty());
                }
                if case == "blur" {
                    let id = f.h.find("m");
                    send(&mut f.h, |events, [at]| {
                        events.push_blur(SurfaceId::ROOT, id, at)
                    });
                    assert_eq!(*f.reports.borrow(), [DONE, Complete("1234".into()), Blur]);
                    assert_eq!(field(&f.h).0, "1234");
                    continue;
                }
                f.compose(TextInputEvent::CompositionEnd);
            }
        }
        if case != "during" {
            f.answer("1234");
        }
        assert_eq!(field(&f.h).0, "1234", "{case}");
        assert_eq!(
            *f.reports.borrow(),
            [DONE, Complete("1234".into())],
            "{case}"
        );
    }
}

#[test]
fn otp_consumption_survives_the_parent_echo_in_every_terminal_batch() {
    for validation in [true, false] {
        for terminal in ["change", "submit", "blur", "ime"] {
            let mut f = mount(
                if validation {
                    Acceptance::Immediate
                } else {
                    Acceptance::ClearOnComplete
                },
                "",
                validation,
            );
            let id = f.h.find("m");
            send(&mut f.h, |events, [start, edit, end, last]| {
                if terminal == "ime" {
                    events.push_composition(
                        SurfaceId::ROOT,
                        id,
                        start,
                        TextInputEvent::CompositionStart,
                        "1234",
                    );
                }
                events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
                if terminal == "ime" {
                    events.push_composition(
                        SurfaceId::ROOT,
                        id,
                        end,
                        TextInputEvent::CompositionEnd,
                        "1234",
                    );
                }
                match terminal {
                    "submit" => {
                        events.push_submit(SurfaceId::ROOT, id, last, "1234");
                    }
                    "blur" | "ime" => {
                        events.push_blur(SurfaceId::ROOT, id, last);
                    }
                    _ => {}
                }
            });
            let mut expected = vec![DONE, Complete("1234".into())];
            match terminal {
                "submit" => expected.push(Submit("1234".into())),
                "blur" | "ime" => expected.push(Blur),
                _ => {}
            }
            assert_eq!(*f.reports.borrow(), expected, "{terminal}");
            assert_eq!(field(&f.h).0, "", "{terminal} validation={validation}");
            assert_eq!(f.h.surface.in_root_scope(|| f.handle.formatted()), "");
        }
    }
}

#[component]
fn ReplaceLater(candidate: LocalSignal<String>, model: LocalSignal<String>) -> impl View {
    create_effect(move || {
        if !candidate.get().is_empty() {
            model.set("9876".into());
        }
    });
    AnyView::empty()
}

#[test]
fn a_sibling_can_replace_the_edit_in_the_same_flush() {
    for echo in [false, true] {
        let log = Rc::new(RefCell::new(Vec::new()));
        let out = Rc::clone(&log);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new(String::new());
            let candidate = LocalSignal::new(String::new());
            let done = Rc::clone(&out);
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(model)
                .on_raw_change(move |s: String| {
                    if echo {
                        model.set(s.clone());
                    }
                    candidate.set(s)
                })
                .on_validation_change(move |state| out.borrow_mut().push(Validation(state)))
                .on_complete(move |s| done.borrow_mut().push(Complete(s)))
                .build();
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new((mask, ReplaceLater::new(candidate, model))))
                .build()
        });
        splice(&mut h, 0, 0, "1234");
        assert_eq!(*log.borrow(), [DONE, Complete("9876".into())]);
    }
}

#[test]
fn credit_card_acceptance_uses_the_answered_pattern() {
    for (digits, formatted) in [
        ("4242424242424242", "4242 4242 4242 4242"),
        ("378282246310005", "3782 822463 10005"),
    ] {
        for raw in [true, false] {
            for accept in [
                Acceptance::Immediate,
                Acceptance::Sibling,
                Acceptance::NextTick,
            ] {
                let out = Rc::new(Cell::new(None));
                let signals = Rc::clone(&out);
                let reports = Rc::new(RefCell::new(Vec::new()));
                let log = Rc::clone(&reports);
                let mut h = UiHarness::new(move || {
                    let model = LocalSignal::new(String::new());
                    let candidate = LocalSignal::new(String::new());
                    signals.set(Some((model, candidate)));
                    let pattern = Prop::Derived(Box::new(move || {
                        MaskPattern::parse(if model.get().starts_with('3') {
                            "9999 999999 99999"
                        } else {
                            "9999 9999 9999 9999"
                        })
                    }));
                    let set = move |s: String| match accept {
                        Acceptance::Immediate => model.set(s),
                        _ => candidate.set(s),
                    };
                    let done = Rc::clone(&log);
                    let mask = InputMask::builder()
                        .test_id("m")
                        .pattern(pattern)
                        .on_validation_change(move |state| log.borrow_mut().push(Validation(state)))
                        .on_complete(move |s| done.borrow_mut().push(Complete(s)));
                    let input = if raw {
                        mask.raw_value(model).on_raw_change(set).build()
                    } else {
                        mask.value(model).on_change(set).build()
                    };
                    let sibling =
                        (accept == Acceptance::Sibling).then(|| AcceptLater::new(candidate, model));
                    ThemeProvider::builder()
                        .theme(Theme::LIGHT)
                        .children(AnyView::new((input, sibling)))
                        .build()
                });
                splice(&mut h, 0, 0, digits);
                if accept == Acceptance::NextTick {
                    let (model, candidate) = out.get().expect("mounted");
                    assert!(reports.borrow().is_empty());
                    h.surface.in_root_scope(|| model.set(candidate.get()));
                    h.render();
                }
                assert_eq!(field(&h).0, formatted);
                assert_eq!(
                    *reports.borrow(),
                    [DONE, Complete(formatted.into())],
                    "{digits} raw={raw}"
                );
            }
        }
    }
}

#[test]
fn old_unanswered_edits_are_evicted_without_affecting_recent_replies() {
    for (answer, accepted) in [("1000", false), ("1001", true), ("1016", true)] {
        let mut f = mount(Acceptance::NextTick, "", false);
        for n in 1000..=1016 {
            f.input(&n.to_string());
        }
        f.answer(answer);
        if accepted {
            assert_eq!(*f.reports.borrow(), [DONE, Complete(answer.into())]);
        } else {
            assert!(f.reports.borrow().is_empty());
        }
    }
}
