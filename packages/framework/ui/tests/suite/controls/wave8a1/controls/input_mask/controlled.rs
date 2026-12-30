//! Parent verdicts and caret projection at the InputMask component boundary.
use super::*;
use nativeview_reactive::{SharedAtom, SharedSignal, use_shared_atom};
use nativeview_view::Prop;

#[derive(Clone, Copy, Debug)]
struct Binding {
    raw: bool,
    derived: bool,
}

fn bindings() -> impl Iterator<Item = Binding> {
    [true, false].into_iter().flat_map(|derived| {
        [true, false]
            .into_iter()
            .map(move |raw| Binding { raw, derived })
    })
}

fn controlled(
    binding: Binding,
    pattern: &'static str,
    initial: &'static str,
    answer: impl Fn(String) -> Option<String> + 'static,
) -> (UiHarness, LocalSignal<String>) {
    let output = Rc::new(Cell::new(None));
    let out = Rc::clone(&output);
    let h = UiHarness::new(move || {
        let model = LocalSignal::new(initial.to_owned());
        out.set(Some(model));
        let prop = if binding.derived {
            TextProp::Derived(Box::new(move || std::borrow::Cow::Owned(model.get())))
        } else {
            TextProp::SignalString(model.read_only())
        };
        let pattern = Prop::Derived(Box::new(move || {
            if pattern == "card" {
                MaskPattern::parse(if model.get().starts_with('3') {
                    "9999 999999 99999"
                } else {
                    "9999 9999 9999 9999"
                })
            } else {
                MaskPattern::parse(pattern)
            }
        }));
        let set = move |next: String| {
            if let Some(next) = answer(next) {
                model.set(next);
            }
        };
        let mask = InputMask::builder().test_id("m").pattern(pattern);
        let input = if binding.raw {
            mask.raw_value(prop).on_raw_change(set).build()
        } else {
            mask.value(prop).on_change(set).build()
        };
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(input))
            .build()
    });
    (h, output.get().expect("mounted model"))
}

fn reject(
    pattern: &'static str,
    initial: &'static str,
    inserted: &str,
    answer: fn(String) -> Option<String>,
) {
    for binding in bindings() {
        let (mut h, model) = controlled(binding, pattern, initial, answer);
        let end = initial.len();
        select(&mut h, end as u32, end as u32);
        splice(&mut h, end, end, inserted);
        assert_eq!(h.surface.in_root_scope(|| model.get()), initial);
        assert_eq!(field(&h).0, initial, "{binding:?}");
        check_edit(&h, initial, end as u32);
    }
}

#[test]
fn parent_reasserting_the_old_value_rejects_the_fourth_digit() {
    reject("99999", "123", "4", |_| Some("123".into()));
}

#[test]
fn parent_truncating_the_paste_to_its_old_length_is_authoritative() {
    reject("99999", "123", "45", |mut next| {
        next.truncate(3);
        Some(next)
    });
}

#[test]
fn refused_phone_prefix_does_not_survive_the_callback() {
    for number in ["1415555019", "0415555019"] {
        reject("(999) 999-9999", "", number, |next| {
            let digits = next.trim_start_matches('(');
            (!digits.starts_with(['0', '1'])).then_some(next)
        });
    }
}

#[test]
fn a_one_shot_code_can_be_consumed_without_writing_the_model() {
    reject("9999", "", "1234", |_| None);
}

#[test]
fn formatted_parent_can_refuse_a_literal_without_a_raw_edit() {
    for derived in [true, false] {
        let binding = Binding {
            raw: false,
            derived,
        };
        let (mut h, _) = controlled(binding, "(999) 999-9999", "", |_| None);
        type_at_end(&mut h, "(");
        check_edit(&h, "", 0);
    }
}

#[test]
fn parent_uppercase_keeps_mid_text_insertions_together() {
    for binding in bindings() {
        let (mut h, _) = controlled(binding, "aaaaaa", "ABCD", |v| Some(v.to_ascii_uppercase()));
        select(&mut h, 1, 1);
        splice(&mut h, 1, 1, "x");
        let caret = field(&h).1 as usize;
        splice(&mut h, caret, caret, "y");
        assert_eq!(field(&h).0, "AXYBCD", "{binding:?}");
        check_edit(&h, "AXYBCD", 3);
    }
}

#[test]
fn plate_replacement_keeps_the_caret_at_the_replaced_slot() {
    for binding in bindings() {
        let (mut h, _) = controlled(binding, "aaa-999", "ABC123", |v| {
            Some(v.to_ascii_uppercase())
        });
        select(&mut h, 0, 1);
        splice(&mut h, 0, 1, "x");
        check_edit(&h, "XBC-123", 1);
        select(&mut h, 1, 2);
        splice(&mut h, 1, 2, "y");
        check_edit(&h, "XYC-123", 2);
    }
}

#[test]
fn changing_the_card_grouping_keeps_the_caret_after_the_first_digit() {
    for binding in bindings() {
        let (mut h, _) = controlled(binding, "card", "4242424242424242", Some);
        select(&mut h, 0, 1);
        splice(&mut h, 0, 1, "3");
        check_edit(&h, "3242 424242 42424", 1);
        select(&mut h, 1, 2);
        splice(&mut h, 1, 2, "7");
        check_edit(&h, "3742 424242 42424", 2);
    }
}

#[test]
fn shared_signal_and_atom_writes_clear_a_standalone_literal() {
    static PHONE: SharedAtom<String> = SharedAtom::new(String::new);
    for (atom, raw) in [(false, true), (true, true), (false, false), (true, false)] {
        for (pattern, literal) in [
            (MaskPattern::us_phone(), "("),
            (MaskPattern::parse(r"\+1 (999) 999-9999"), "+"),
        ] {
            let reset = Rc::new(RefCell::new(None::<Box<dyn Fn()>>));
            let out = Rc::clone(&reset);
            let mut h = UiHarness::new(move || {
                let input = InputMask::builder().test_id("m").pattern(pattern);
                let input = if atom {
                    let signal = use_shared_atom(&PHONE);
                    *out.borrow_mut() = Some(Box::new(move || {
                        signal.set(String::new());
                    }));
                    if raw {
                        input.raw_value(signal).build()
                    } else {
                        input.value(signal).build()
                    }
                } else {
                    let signal = SharedSignal::new(String::new()).subscribe();
                    let writer = signal.clone();
                    *out.borrow_mut() = Some(Box::new(move || {
                        writer.set(String::new());
                    }));
                    if raw {
                        input.raw_value(signal).build()
                    } else {
                        input.value(signal).build()
                    }
                };
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(input))
                    .build()
            });
            type_at_end(&mut h, literal);
            check_edit(&h, literal, 1);
            h.surface
                .in_root_scope(|| reset.borrow().as_ref().expect("mounted writer")());
            h.render();
            check_edit(&h, "", 0);
        }
    }
}

#[test]
fn parent_case_conversion_preserves_the_utf8_caret_past_a_separator() {
    for binding in bindings() {
        let (mut h, _) = controlled(binding, "aa—aa", "ABCD", |v| Some(v.to_uppercase()));
        select(&mut h, 1, 2);
        splice(&mut h, 1, 2, "ä");
        check_edit(&h, "AÄ—CD", "AÄ—".len() as u32);
    }
}

#[test]
fn external_writes_preserve_separator_affinity_and_clamp_shorter_values() {
    for (position, projected) in [(2, 2), (3, 4)] {
        let mut state = InputMaskState::with_initial(MaskPattern::parse("aa-aa"), "ABCD");
        state.set_selection_chars(position, position);
        let regrouped = state.set_pattern(MaskPattern::parse("aa /aa"));
        assert_eq!(
            (regrouped.raw.as_str(), regrouped.caret_char),
            ("ABCD", projected)
        );
        assert_eq!(state.set_value("AB /EF").caret_char, projected);
        assert_eq!(state.set_raw("ABGH").caret_char, projected);
        assert_eq!(state.set_value("H").caret_char, 1);
        assert_eq!(state.set_raw("").caret_char, 0);
    }
}

fn captioned_phone(spec: &'static str, typed: &str, expected: &str, display: &str) {
    for derived in [false, true] {
        let output = Rc::new(Cell::new(None));
        let out = Rc::clone(&output);
        let mut h = UiHarness::new(move || {
            let digits = LocalSignal::new(String::new());
            let caption = LocalSignal::new(String::new());
            out.set(Some((digits, caption)));
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse(spec))
                .on_raw_change(move |text: String| digits.set(text))
                .on_change(move |text: String| caption.set(text));
            let input = if derived {
                mask.value(move || digits.get()).build()
            } else {
                mask.value(digits).build()
            };
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        let (digits, caption) = output.get().expect("mounted phone");
        type_at_end(&mut h, typed);
        assert_eq!(
            h.surface.in_root_scope(|| digits.get()),
            expected,
            "derived={derived}"
        );
        assert_eq!(h.surface.in_root_scope(|| caption.get()), display);
        check_edit(&h, display, display.len() as u32);
    }
}

#[test]
fn us_country_code_stays_literal_with_both_callbacks() {
    captioned_phone(
        r"\+1 (999) 999-9999",
        "+14155550199",
        "4155550199",
        "+1 (415) 555-0199",
    );
}

#[test]
fn german_country_code_stays_literal_with_both_callbacks() {
    captioned_phone(r"\+4\9 999 9999", "+49 151 2345", "1512345", "+49 151 2345");
}

fn check_validation(answer: fn(String) -> Option<String>, expected: &'static str) {
    for binding in bindings() {
        let validations = Rc::new(RefCell::new(Vec::new()));
        let completions = Rc::new(RefCell::new(Vec::new()));
        let validation = Rc::clone(&validations);
        let complete = Rc::clone(&completions);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new(String::new());
            let prop = if binding.derived {
                TextProp::Derived(Box::new(move || std::borrow::Cow::Owned(model.get())))
            } else {
                TextProp::SignalString(model.read_only())
            };
            let commit = move |text: String| {
                if text.len() < 4 {
                    model.set(text);
                } else if let Some(value) = answer(text) {
                    model.set(value);
                }
            };
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_validation_change(move |v| validation.borrow_mut().push(v))
                .on_complete(move |value: String| complete.borrow_mut().push(value));
            let input = if binding.raw {
                mask.raw_value(prop).on_raw_change(commit).build()
            } else {
                mask.value(prop).on_change(commit).build()
            };
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        type_at_end(&mut h, "1234");
        check_edit(&h, expected, expected.len() as u32);
        let mut states: Vec<_> = (1..=3)
            .map(|filled| MaskValidationState::Incomplete { filled, total: 4 })
            .collect();
        if expected.len() == 4 {
            states.push(MaskValidationState::Complete);
            assert_eq!(*completions.borrow(), [expected], "{binding:?}");
        } else {
            assert!(
                completions.borrow().is_empty(),
                "{binding:?}: {:?}",
                completions.borrow()
            );
            if expected.len() < 3 {
                states.push(MaskValidationState::Incomplete {
                    filled: expected.len(),
                    total: 4,
                });
            }
        }
        assert_eq!(*validations.borrow(), states, "{binding:?}");
    }
}

#[test]
fn validation_ignores_a_refused_final_digit() {
    check_validation(|_| None, "123");
}

#[test]
fn validation_follows_a_truncating_parent() {
    check_validation(|_| Some("123".into()), "123");
    check_validation(|_| Some("12".into()), "12");
}

#[test]
fn completion_reports_the_accepted_text_once() {
    check_validation(Some, "1234");
    check_validation(|_| Some("9876".into()), "9876");
}

#[cfg(feature = "origins")]
#[test]
fn mask_registry_exposes_both_public_value_props_and_accepts_text_literals() {
    use nativeview_view::{__macro_support::LiveExpr, origins::lookup_dev_component};
    InputMask::__nv_register_dev_component();
    let entry = lookup_dev_component("InputMask").expect("registered input mask");
    let names: Vec<_> = entry.props.iter().map(|prop| prop.name).collect();
    for name in ["value", "raw_value"] {
        assert!(names.contains(&name), "{names:?}");
        // The text literal must pass validation before the check for the required pattern.
        let error = (entry.check)(&[(name.into(), LiveExpr::Str("123".into()))], false)
            .expect_err("missing pattern");
        assert!(error.contains("missing required prop `pattern`"), "{error}");
    }
    assert!(!names.contains(&"value_source") && !names.contains(&"raw_source"));
}

#[test]
fn view_accepts_literal_signals_shared_handles_and_projected_values() {
    use nativeview_view::{OptTextProp, view};
    static DIGITS: SharedAtom<String> = SharedAtom::new(|| "45".into());
    let h = UiHarness::new(|| {
        let local = LocalSignal::new("12".to_owned());
        let shared = SharedSignal::new("34".to_owned()).subscribe();
        let atom = use_shared_atom(&DIGITS);
        let optional = OptTextProp::Static(Some("56".into()));
        let pattern = || MaskPattern::parse("99");
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    InputMask(test_id: "literal", pattern: pattern(), value: "01")
                    InputMask(test_id: "direct", pattern: pattern(), raw_value: local)
                    InputMask(test_id: "closure", pattern: pattern(), value: move || local.get())
                    InputMask(test_id: "shared", pattern: pattern(), value: shared)
                    InputMask(test_id: "atom", pattern: pattern(), raw_value: atom)
                    InputMask(test_id: "optional", pattern: pattern(), value: optional)
                    InputMask(test_id: "option_fn", pattern: pattern(), value: || Some("67"))
                    InputMask(test_id: "priority", pattern: pattern(), raw_value: "78".to_owned(), value: "89")
                    InputMask(test_id: "unset", pattern: pattern(), raw_value: None, value: TextProp::Static("90".into()))
                }
            }
        }
    });
    for (id, text) in [
        ("literal", "01"),
        ("direct", "12"),
        ("closure", "12"),
        ("shared", "34"),
        ("atom", "45"),
        ("optional", "56"),
        ("option_fn", "67"),
        ("priority", "78"),
        ("unset", "90"),
    ] {
        assert_eq!(h.raw_str(h.find(id), "value"), Some(text), "{id}");
    }
}

#[test]
fn unmount_during_a_controlled_change_cancels_pending_validation() {
    use nativeview_view::Show;
    for (controlled, raw) in [(true, false), (true, true), (false, false), (false, true)] {
        for terminal in ["change", "submit", "blur"] {
            let reports = Rc::new(Cell::new(0));
            let out = Rc::clone(&reports);
            let mut h = UiHarness::new(move || {
                let visible = LocalSignal::new(true);
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(Show::new(
                        move || visible.get(),
                        move || {
                            let digits = LocalSignal::new(String::new());
                            let validation = Rc::clone(&out);
                            let complete = Rc::clone(&out);
                            let unmount = move |text: String| {
                                digits.set(text);
                                visible.set(false);
                            };
                            let mask = InputMask::builder()
                                .test_id("m")
                                .pattern(MaskPattern::parse("9999"))
                                .on_submit(|_: String| {})
                                .on_blur(|()| {})
                                .on_validation_change(move |_| validation.set(validation.get() + 1))
                                .on_complete(move |_| complete.set(complete.get() + 1));
                            AnyView::new(match (controlled, raw) {
                                (true, true) => {
                                    mask.raw_value(digits).on_raw_change(unmount).build()
                                }
                                (true, false) => mask.value(digits).on_change(unmount).build(),
                                (false, true) => mask.on_raw_change(unmount).build(),
                                (false, false) => mask.on_change(unmount).build(),
                            })
                        },
                    )))
                    .build()
            });
            let id = h.find("m");
            send(&mut h, |events, [edit, end]| {
                events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
                match terminal {
                    "submit" => {
                        events.push_submit(SurfaceId::ROOT, id, end, "1234");
                    }
                    "blur" => {
                        events.push_blur(SurfaceId::ROOT, id, end);
                    }
                    _ => {}
                }
            });
            assert!(h.maybe_find("m").is_none());
            assert_eq!(
                reports.get(),
                0,
                "controlled={controlled} raw={raw} terminal={terminal}"
            );
        }
    }
}
