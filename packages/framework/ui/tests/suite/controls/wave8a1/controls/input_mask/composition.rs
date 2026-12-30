//! Controlled writes racing a marked-text session.

use super::*;

#[path = "controlled.rs"]
mod controlled;
#[path = "validation.rs"]
mod validation;

#[test]
fn unrelated_form_writes_during_composition_preserve_the_commit() {
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Form {
        name: String,
        checked: bool,
        changes: usize,
    }

    for (raw, parent) in [(false, "abc"), (false, "a!bc"), (true, "a!bc")] {
        let signal = Rc::new(Cell::new(None));
        let out = Rc::clone(&signal);
        let mut h = UiHarness::new(move || {
            let form = LocalSignal::new(Form {
                name: "abc".into(),
                ..Form::default()
            });
            out.set(Some(form));
            let value =
                TextProp::Derived(Box::new(move || std::borrow::Cow::Owned(form.get().name)));
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("aaaa"))
                .on_change(move |text: String| {
                    form.try_write(|f| {
                        f.name = text;
                        f.changes += 1;
                    })
                    .expect("live form");
                });
            let input = if raw {
                mask.raw_value(value).build()
            } else {
                mask.value(value).build()
            };
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        let form = signal.get().expect("form");
        let id = h.find("m");
        assert_eq!(field(&h).0, "abc");
        send(&mut h, |b, [at]| {
            b.push_composition(
                SurfaceId::ROOT,
                id,
                at,
                TextInputEvent::CompositionStart,
                "e",
            );
        });
        h.surface.in_root_scope(|| {
            form.try_write(|f| {
                f.checked = true;
                parent.clone_into(&mut f.name);
            })
            .expect("live form");
        });
        h.render();
        send(&mut h, |b, [end, edit]| {
            b.push_composition(
                SurfaceId::ROOT,
                id,
                end,
                TextInputEvent::CompositionEnd,
                "é",
            );
            b.push_text_change_with_selection(
                SurfaceId::ROOT,
                id,
                edit,
                "abcé",
                TextSelection::collapsed(5),
            );
        });
        let expected = Form {
            name: "abcé".into(),
            checked: true,
            changes: 1,
        };
        assert_eq!(h.surface.in_root_scope(|| form.get()), expected);
        check_edit(&h, "abcé", 5);
    }
}

#[test]
fn explicit_raw_value_wins_over_the_last_preedit_on_commit_or_blur() {
    for blur in [true, false] {
        let signal = Rc::new(Cell::new(None));
        let out = Rc::clone(&signal);
        let mut h = UiHarness::new(move || {
            let raw = LocalSignal::new("201229".to_owned());
            out.set(Some(raw));
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    InputMask::builder()
                        .test_id("m")
                        .pattern(MaskPattern::parse("2099-99-99"))
                        .raw_value(TextProp::Derived(Box::new(move || {
                            std::borrow::Cow::Owned(raw.get())
                        })))
                        .on_raw_change(move |value: String| raw.set(value))
                        .build(),
                ))
                .build()
        });
        let raw = signal.get().expect("controlled raw value");
        let id = h.find("m");
        assert_eq!(field(&h).0, "2020-12-29");
        select(&mut h, 8, 10);
        send(&mut h, |events, [start, edit]| {
            events.push_composition(
                SurfaceId::ROOT,
                id,
                start,
                TextInputEvent::CompositionStart,
                "",
            );
            events.push_text_change_with_selection(
                SurfaceId::ROOT,
                id,
                edit,
                "2020-12-あ",
                TextSelection::collapsed(11),
            );
        });
        h.surface.in_root_scope(|| raw.set("200101".to_owned()));
        h.render();
        assert_eq!(field(&h).0, "2020-12-あ");
        if blur {
            h.blur("m");
        } else {
            send(&mut h, |events, [end, edit]| {
                events.push_composition(
                    SurfaceId::ROOT,
                    id,
                    end,
                    TextInputEvent::CompositionEnd,
                    "31",
                );
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    edit,
                    "2020-12-31",
                    TextSelection::collapsed(10),
                );
            });
        }
        assert_eq!(field(&h).0, "2020-01-01");
        assert_eq!(h.surface.in_root_scope(|| raw.get()), "200101");
    }
}

fn controlled_mask(
    pattern: MaskPattern,
    initial: &'static str,
) -> (UiHarness, InputMaskHandle, LocalSignal<String>) {
    let signal = Rc::new(Cell::new(None));
    let out = Rc::clone(&signal);
    let h = UiHarness::new(move || {
        let handle = InputMaskHandle::with_initial(pattern.clone(), initial);
        let value = LocalSignal::new(handle.formatted());
        out.set(Some((handle, value)));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .handle(Some(handle))
                    .pattern(pattern)
                    .value(TextProp::Derived(Box::new(move || {
                        std::borrow::Cow::Owned(value.get())
                    })))
                    .on_change(move |text: String| value.set(text))
                    .build(),
            ))
            .build()
    });
    let (handle, value) = signal.get().expect("mounted mask");
    (h, handle, value)
}

fn uppercase_pattern() -> MaskPattern {
    fn upper(c: char) -> Option<char> {
        c.is_ascii_lowercase().then(|| c.to_ascii_uppercase())
    }
    let slot = MaskToken::Slot(MaskSlotKind::Custom(upper));
    MaskPattern::custom(vec![slot, slot, MaskToken::Literal('-'), slot, slot])
}

#[test]
fn transformed_parent_writes_update_the_controlled_display_and_slot_data() {
    let (mut h, handle, value) = controlled_mask(uppercase_pattern(), "abcd");
    assert_eq!(field(&h).0, "AB-CD");
    for (input, display, raw) in [
        ("AB-C", "AB-C", "ABC"),
        ("ab", "AB", "AB"),
        ("", "", ""),
        ("ABCD", "AB-CD", "ABCD"),
        ("AB-CDE", "AB-CD", "ABCD"),
        ("AB-CD", "AB-CD", "ABCD"),
        ("12-3", "", ""),
        ("AB-c", "AB-C", "ABC"),
        ("A", "A", "A"),
        ("AB", "AB", "AB"),
        ("abcd", "AB-CD", "ABCD"),
    ] {
        h.surface.in_root_scope(|| value.set(input.to_owned()));
        h.render();
        assert_eq!(field(&h).0, display, "{input}");
        assert_eq!(h.surface.in_root_scope(|| handle.raw()), raw);
        assert_eq!(h.surface.in_root_scope(|| value.get()), input);
    }
}

#[test]
fn transformed_formatted_echo_during_preedit_preserves_the_commit() {
    let (mut h, _, value) = controlled_mask(uppercase_pattern(), "abc");
    assert_eq!(field(&h).0, "AB-C");
    let id = h.find("m");
    send(&mut h, |events, [start, edit]| {
        events.push_composition(
            SurfaceId::ROOT,
            id,
            start,
            TextInputEvent::CompositionStart,
            "あ",
        );
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            edit,
            "AB-Cあ",
            TextSelection::collapsed(7),
        );
    });
    h.surface.in_root_scope(|| value.set("AB-C".into()));
    h.render();
    assert_eq!(field(&h).0, "AB-Cあ");
    send(&mut h, |events, [end, edit]| {
        events.push_composition(
            SurfaceId::ROOT,
            id,
            end,
            TextInputEvent::CompositionEnd,
            "d",
        );
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            edit,
            "AB-Cd",
            TextSelection::collapsed(5),
        );
    });
    assert_eq!(h.surface.in_root_scope(|| value.get()), "AB-CD");
    check_edit(&h, "AB-CD", 5);
}

#[test]
fn imperative_finish_flushes_the_latest_parent_write_and_accepts_typing() {
    let (mut h, handle, value) = controlled_mask(MaskPattern::parse("9999"), "12");
    let id = h.find("m");
    send(&mut h, |events, [start]| {
        events.push_composition(
            SurfaceId::ROOT,
            id,
            start,
            TextInputEvent::CompositionStart,
            "あ",
        );
    });
    for next in ["56", "34"] {
        h.surface.in_root_scope(|| value.set(next.into()));
        h.render();
        assert_eq!(field(&h).0, "12");
    }
    h.surface.in_root_scope(|| {
        let _ = handle.finish_composition();
    });
    h.render();
    let after_finish = field(&h).0.to_owned();
    h.change_text_with_selection("m", "345", TextSelection::collapsed(3));
    assert_eq!((after_finish.as_str(), field(&h).0), ("34", "345"));
    assert_eq!(h.surface.in_root_scope(|| value.get()), "345");
    check_edit(&h, "345", 3);
}

#[test]
fn controlled_mask_restores_saved_outputs_before_the_first_edit() {
    let slot = MaskToken::Slot(MaskSlotKind::Custom(|c| (c == 'x').then_some('★')));
    let pattern = MaskPattern::custom(vec![slot, MaskToken::Literal('-'), slot]);
    let (mut h, handle, value) = controlled_mask(pattern, "★★");
    assert_eq!(field(&h).0, "★-★");
    assert_eq!(h.surface.in_root_scope(|| handle.raw()), "★★");
    h.surface.in_root_scope(|| value.set("★".into()));
    h.render();
    assert_eq!(field(&h).0, "★");
    assert_eq!(h.surface.in_root_scope(|| handle.raw()), "★");
}

#[test]
fn clearing_a_controlled_value_removes_a_typed_phone_prefix() {
    let (mut h, handle, value) = controlled_mask(MaskPattern::us_phone(), "");
    h.change_text_with_selection("m", "(", TextSelection::collapsed(1));
    assert_eq!(field(&h).0, "(");
    assert_eq!(h.surface.in_root_scope(|| handle.raw()), "");
    h.surface.in_root_scope(|| value.set(String::new()));
    h.render();
    assert_eq!(field(&h).0, "");
    assert_eq!(h.surface.in_root_scope(|| handle.formatted()), "");
}

fn type_at_end(h: &mut UiHarness, text: &str) {
    for ch in text.chars() {
        let end = field(h).0.len();
        splice(h, end, end, ch.encode_utf8(&mut [0; 4]));
    }
}

fn raw_phone(pattern: MaskPattern) -> (UiHarness, LocalSignal<String>, Rc<RefCell<Vec<String>>>) {
    let signal = Rc::new(Cell::new(None));
    let out = Rc::clone(&signal);
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&events);
    let h = UiHarness::new(move || {
        let raw = LocalSignal::new(String::new());
        out.set(Some(raw));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(pattern)
                    .raw_value(raw)
                    .on_raw_change(move |text: String| {
                        log.borrow_mut().push(text.clone());
                        raw.set(text);
                    })
                    .build(),
            ))
            .build()
    });
    (h, signal.get().expect("mounted raw phone"), events)
}

fn check_phone_number(spec: &str, typed: &str, display: &str, expected: &str) {
    let (mut h, raw, events) = raw_phone(MaskPattern::parse(spec));
    type_at_end(&mut h, typed);
    assert_eq!(h.surface.in_root_scope(|| raw.get()), expected, "{typed}");
    check_edit(&h, display, display.len() as u32);
    let expected_edits: Vec<_> = (1..=expected.len()).map(|i| &expected[..i]).collect();
    assert_eq!(*events.borrow(), expected_edits);
}

#[test]
fn raw_phone_keeps_the_us_prefix_with_separators() {
    check_phone_number(
        r"\+1 (999) 999-9999",
        "+1 (415) 555-0199",
        "+1 (415) 555-0199",
        "4155550199",
    );
}

#[test]
fn raw_phone_keeps_the_us_prefix_without_separators() {
    check_phone_number(
        r"\+1 (999) 999-9999",
        "+14155550199",
        "+1 (415) 555-0199",
        "4155550199",
    );
}

#[test]
fn raw_phone_keeps_the_german_prefix() {
    check_phone_number(r"\+4\9 999 9999", "+49 151 2345", "+49 151 2345", "1512345");
}

#[test]
fn direct_raw_writes_clear_a_literal_or_a_number_without_echoes() {
    for (pattern, literal) in [
        (MaskPattern::us_phone(), "("),
        (MaskPattern::parse(r"\+1 (999) 999-9999"), "+"),
    ] {
        let (mut h, raw, events) = raw_phone(pattern);
        type_at_end(&mut h, literal);
        assert!(events.borrow().is_empty(), "{:?}", events.borrow());
        check_edit(&h, literal, 1);
        h.surface.in_root_scope(|| raw.set(String::new()));
        h.render();
        check_edit(&h, "", 0);
        h.surface.in_root_scope(|| raw.set("415".into()));
        h.render();
        assert!(field(&h).0.ends_with("415"));
        h.surface.in_root_scope(|| raw.set(String::new()));
        h.render();
        check_edit(&h, "", 0);
        assert!(events.borrow().is_empty());
    }
}

#[test]
fn shared_form_updates_leave_the_literal_and_caret_until_the_phone_changes() {
    for (pattern, literal) in [
        (MaskPattern::us_phone(), "("),
        (MaskPattern::parse(r"\+1 (999) 999-9999"), "+"),
    ] {
        let signal = Rc::new(Cell::new(None));
        let out = Rc::clone(&signal);
        let mut h = UiHarness::new(move || {
            let form = LocalSignal::new((String::new(), false));
            out.set(Some(form));
            let input = InputMask::builder()
                .test_id("m")
                .pattern(pattern)
                .raw_value(TextProp::Derived(Box::new(move || {
                    std::borrow::Cow::Owned(form.get().0)
                })))
                .on_raw_change(move |text: String| form.with_mut(|data| data.0 = text))
                .build();
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        let form = signal.get().expect("mounted form");
        type_at_end(&mut h, literal);
        check_edit(&h, literal, 1);
        let generation = field(&h).2;
        for checked in [true, false] {
            h.surface
                .in_root_scope(|| form.with_mut(|data| data.1 = checked));
            h.render();
            assert_eq!(field(&h), (literal, 1, generation));
        }
        type_at_end(&mut h, "415");
        assert_eq!(h.surface.in_root_scope(|| form.get().0), "415");
        h.surface
            .in_root_scope(|| form.with_mut(|data| data.0.clear()));
        h.render();
        check_edit(&h, "", 0);
    }
}

#[test]
fn formatted_control_echoes_literals_and_accepts_explicit_clears() {
    for (pattern, literal) in [
        (MaskPattern::us_phone(), "("),
        (MaskPattern::parse(r"\+1 (999) 999-9999"), "+"),
    ] {
        let (mut h, handle, value) = controlled_mask(pattern, "");
        type_at_end(&mut h, literal);
        check_edit(&h, literal, 1);
        assert_eq!(h.surface.in_root_scope(|| value.get()), literal);
        assert_eq!(h.surface.in_root_scope(|| handle.raw()), "");
        h.surface.in_root_scope(|| value.set(String::new()));
        h.render();
        check_edit(&h, "", 0);
    }
}

#[test]
fn raw_changes_include_replacement_and_last_digit_deletion_only_once() {
    let (mut h, raw, events) = raw_phone(MaskPattern::us_phone());
    type_at_end(&mut h, "(4");
    select(&mut h, 1, 2);
    splice(&mut h, 1, 2, "5");
    check_edit(&h, "(5", 2);
    splice(&mut h, 1, 2, "");
    check_edit(&h, "", 0);
    assert_eq!(h.surface.in_root_scope(|| raw.get()), "");
    assert_eq!(*events.borrow(), ["4", "5", ""]);
}
