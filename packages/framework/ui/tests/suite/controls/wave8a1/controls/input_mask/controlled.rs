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
