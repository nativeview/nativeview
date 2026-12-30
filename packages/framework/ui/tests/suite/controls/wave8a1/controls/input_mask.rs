//! `InputMask`: formatting, callbacks, controlled values, the caret and an IME.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_reactive::LocalSignal;
use nativeview_text_input::{
    InputMode, TextInput as TextInputTable, TextInputEvent, TextInputEventBufExt, TextSelection,
};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, TextProp};

use super::super::send;
use crate::common::UiHarness;

#[test]
fn input_mask_ui_numeric_mode_formatting_raw_complete_and_ime_guard() {
    let formatted_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let raw_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let complete_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let f_cb = Rc::clone(&formatted_log);
    let r_cb = Rc::clone(&raw_log);
    let c_cb = Rc::clone(&complete_log);

    let mut h = UiHarness::new(move || {
        let fc = Rc::clone(&f_cb);
        let rc = Rc::clone(&r_cb);
        let cc = Rc::clone(&c_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("phone")
                    .pattern(MaskPattern::us_phone())
                    .label("Phone")
                    .helper_text("US 10-digit number")
                    .on_change(move |v: String| fc.borrow_mut().push(v))
                    .on_raw_change(move |v: String| rc.borrow_mut().push(v))
                    .on_complete(move |v: String| cc.borrow_mut().push(v))
                    .build(),
            ))
            .build()
    });

    // Auto InputMode::Numeric for digit-only phone mask.
    let input_id = h.find("phone");
    let ti = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("TextInput row");
    assert_eq!(ti.input_mode(), InputMode::Numeric);

    // Partial entry formats cleanly without firing on_complete.
    h.change_text("phone", "415555");
    assert_eq!(
        formatted_log.borrow().last().map(String::as_str),
        Some("(415) 555")
    );
    assert_eq!(raw_log.borrow().last().map(String::as_str), Some("415555"));
    assert!(complete_log.borrow().is_empty());

    // Realistic IME flow: CompositionStart -> CompositionEnd("") cancel preserves "(415) 555"!
    send(&mut h, |b, [start, end]| {
        b.push_composition(SurfaceId::ROOT, input_id, start, TextInputEvent::CompositionStart, "あ");
        b.push_composition(SurfaceId::ROOT, input_id, end, TextInputEvent::CompositionEnd, "");
    });
    assert_eq!(
        formatted_log.borrow().last().map(String::as_str),
        Some("(415) 555"),
        "IME cancel must not wipe existing masked value"
    );

    // A commit reports its slice and the full edited buffer together.
    send(&mut h, |b, [start, end, edit]| {
        b.push_composition(SurfaceId::ROOT, input_id, start, TextInputEvent::CompositionStart, "0199");
        b.push_composition(SurfaceId::ROOT, input_id, end, TextInputEvent::CompositionEnd, "0199");
        b.push_text_change_with_selection(
            SurfaceId::ROOT,
            input_id,
            edit,
            "(415) 5550199",
            TextSelection::collapsed(13),
        );
    });

    assert_eq!(
        formatted_log.borrow().last().map(String::as_str),
        Some("(415) 555-0199")
    );
    assert_eq!(
        raw_log.borrow().last().map(String::as_str),
        Some("4155550199")
    );
    assert_eq!(*complete_log.borrow(), vec!["(415) 555-0199"]);
}

#[test]
fn input_mask_controlled_unnormalized_sync_non_reactive_selection_and_ime_selection_guard() {
    let ext_val: Rc<Cell<Option<LocalSignal<String>>>> = Rc::new(Cell::new(None));
    let ext_slot = Rc::clone(&ext_val);
    let changes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changes_cb = Rc::clone(&changes);

    let mut h = UiHarness::new(move || {
        let sig = LocalSignal::new("555-1234".to_owned());
        ext_slot.set(Some(sig));
        let cb = Rc::clone(&changes_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("cm")
                    .pattern(MaskPattern::us_phone())
                    .value(TextProp::Derived(Box::new(move || {
                        std::borrow::Cow::Owned(sig.get())
                    })))
                    .on_change(move |v: String| cb.borrow_mut().push(v))
                    .build(),
            ))
            .build()
    });

    // Unnormalized controlled value `"555-1234"` formats cleanly without reactive loop!
    let input_id = h.find("cm");
    let ti = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("TextInput row");
    assert_eq!(ti.value(), "(555) 123-4");
    let vgen_before = ti.value_gen();

    // Updating to another unnormalized form with identical raw digits ("555 1234") is a no-op.
    let sig = ext_val.get().expect("ext sig");
    h.surface.in_root_scope(|| sig.set("555 1234".to_owned()));
    h.render();
    let vgen_after_same = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("row")
        .value_gen();
    assert_eq!(vgen_after_same, vgen_before);

    // Cursor move via SelectionChange must NOT bump value_gen or trigger re-formatting.
    let ts_sel = TimestampUs(h.next_ts());
    let mut b_sel = EventBatchBuf::new();
    b_sel.push_selection_change(
        SurfaceId::ROOT,
        input_id,
        ts_sel,
        TextSelection::collapsed(3),
    );
    let _ = h.dispatch_events(b_sel.as_validated());
    h.render();
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(input_id)
            .expect("row")
            .value_gen(),
        vgen_before,
        "selection move must not re-trigger value sync"
    );

    // During active IME composition, `on_change` must NOT write selection_gen (avoiding cursor jump).
    let sgen_before = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("row")
        .selection_gen();
    let ts1 = TimestampUs(h.next_ts());
    let ts2 = TimestampUs(h.next_ts());
    let mut b_ime = EventBatchBuf::new();
    b_ime.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts1,
        TextInputEvent::CompositionStart,
        "あ",
    );
    b_ime.push_text_change_with_selection(
        SurfaceId::ROOT,
        input_id,
        ts2,
        "(555) 123-4あ",
        TextSelection::collapsed(14),
    );
    let _ = h.dispatch_events(b_ime.as_validated());
    h.render();
    let sgen_during_ime = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("row")
        .selection_gen();
    assert_eq!(
        sgen_during_ime, sgen_before,
        "active IME composition must not force-write selection_gen"
    );
    for external in ["111", "2223334444"] {
        h.surface.in_root_scope(|| sig.set(external.to_owned()));
        h.render();
        assert_eq!(h.raw_str(input_id, "value"), Some("(555) 123-4あ"));
    }
    send(&mut h, |b, [at]| {
        b.push_composition(
            SurfaceId::ROOT,
            input_id,
            at,
            TextInputEvent::CompositionEnd,
            "",
        );
    });
    assert_eq!(h.raw_str(input_id, "value"), Some("(222) 333-4444"));
}

/// `on_raw_change` gives raw characters and `value` takes them. Where they start like the literals
/// of the mask (`20` in `2099-99-99`), handing them back must not take them for these literals.
#[test]
fn a_raw_value_handed_back_leaves_the_field_as_it_is() {
    let mut h = UiHarness::new(|| {
        let raw = LocalSignal::new(String::new());
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("day")
                    .pattern(MaskPattern::parse("2099-99-99"))
                    .value(TextProp::Derived(Box::new(move || {
                        std::borrow::Cow::Owned(raw.get())
                    })))
                    .on_raw_change(move |next: String| raw.set(next))
                    .build(),
            ))
            .build()
    });
    let mut typed = String::new();
    for (digit, shown) in [
        ('2', "202"),
        ('0', "2020"),
        ('1', "2020-1"),
        ('2', "2020-12"),
        ('2', "2020-12-2"),
        ('9', "2020-12-29"),
    ] {
        typed.push(digit);
        h.change_text("day", &typed);
        let field = h.find("day");
        assert_eq!(
            h.raw_str(field, "value"),
            Some(shown),
            "after typing {digit}"
        );
        shown.clone_into(&mut typed);
    }
}

fn mask(pattern: MaskPattern, initial: &'static str) -> UiHarness {
    UiHarness::new(move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("m")
                    .pattern(pattern)
                    .default_value(initial)
                    .build(),
            ))
            .build()
    })
}

fn select(h: &mut UiHarness, anchor: u32, focus: u32) {
    let field = h.find("m");
    send(h, |b, [at]| {
        b.push_selection_change(
            SurfaceId::ROOT,
            field,
            at,
            TextSelection::new(anchor, focus),
        );
    });
}

fn field(h: &UiHarness) -> (&str, u32, u32) {
    let row = h
        .surface
        .store()
        .try_row::<TextInputTable>(h.find("m"))
        .expect("field");
    (row.value(), row.selection_end(), row.selection_gen())
}

fn splice(h: &mut UiHarness, start: usize, end: usize, insert: &str) {
    let mut buffer = field(h).0.to_owned();
    buffer.replace_range(start..end, insert);
    let post = TextSelection::collapsed((start + insert.len()) as u32);
    h.change_text_with_selection("m", &buffer, post);
}

fn check_edit(h: &UiHarness, expected: &str, caret: u32) {
    let (text, end, _) = field(h);
    assert_eq!((text, end), (expected, caret));
    assert!(text.is_char_boundary(end as usize));
}

#[test]
fn a_caret_move_then_an_edit_keeps_the_pre_edit_side_of_the_separator() {
    for (before, shown, caret) in [(3, "13/45/678", 1), (2, "12/45/678", 2)] {
        let mut h = mask(MaskPattern::date_mdy(), "12345678");
        let id = h.find("m");
        // Both keys remove the slash and leave the same native caret. Only the user's
        // earlier SelectionChange distinguishes Backspace from forward Delete.
        send(&mut h, |b, [moved, edited]| {
            b.push_selection_change(SurfaceId::ROOT, id, moved, TextSelection::collapsed(before));
            b.push_text_change_with_selection(
                SurfaceId::ROOT, id, edited, "1234/5678", TextSelection::collapsed(2),
            );
        });
        check_edit(&h, shown, caret);
    }
}

#[test]
fn backspace_and_forward_delete_use_the_side_of_the_literal_before_the_edit() {
    for (pat, initial, before, deleted, expected, after) in [
        ("(999) 999-9999", "4155550199", 1, 0, "(415) 555-0199", 1),
        ("(999) 999-9999", "4155550199", 6, 5, "(415) 550-199", 3),
        ("(999) 999-9999", "4155550199", 4, 4, "(415) 550-199", 4),
        ("99/99/9999", "12292026", 3, 2, "12/92/026", 1),
        (
            "9999 9999 9999 9999",
            "4242424242424242",
            5,
            4,
            "4244 2424 2424 242",
            3,
        ),
        ("aa99", "ab12", 1, 0, "b", 0),
        ("9999", "5555", 1, 1, "555", 1),
    ] {
        let mut h = mask(MaskPattern::parse(pat), initial);
        select(&mut h, before, before);
        splice(&mut h, deleted, deleted + 1, "");
        check_edit(&h, expected, after);
    }
}

#[test]
fn consecutive_backspaces_start_at_the_corrected_caret() {
    for (start, count, text, end) in [
        (6, 3, "(555) 019-9", 1),
        (1, 4, "(415) 555-0199", 1),
        (14, 4, "(415) 555", 9),
    ] {
        let mut h = mask(MaskPattern::us_phone(), "4155550199");
        select(&mut h, start, start);
        let mut caret = start as usize;
        for _ in 0..count {
            splice(&mut h, caret - 1, caret, "");
            caret = field(&h).1 as usize;
        }
        check_edit(&h, text, end);
    }
}

#[test]
fn typing_and_replacing_repeated_digits_continues_at_the_edit_site() {
    for (pattern, initial, start, end, typed, expected, caret) in [
        ("999999", "5555", 1, 1, "51", "551555", 3),
        ("(999) 999-9999", "5555", 2, 2, "51", "(551) 555", 6),
        ("(999) 999-9999", "1234", 1, 3, "29", "(293) 4", 3),
        ("(999) 999-9999", "1234", 1, 1, "112", "(112) 123-4", 6),
        (
            "(999) 999-9999",
            "",
            0,
            0,
            "4155550199",
            "(415) 555-0199",
            14,
        ),
        (
            "+1 (999) 999-9999",
            "",
            0,
            0,
            "+14155550199",
            "+1 (415) 555-0199",
            17,
        ),
        ("aa-aa", "é日", 2, 2, "本", "é本-日", 6),
    ] {
        let mut h = mask(MaskPattern::parse(pattern), initial);
        select(&mut h, start, end);
        let mut range = (start as usize, end as usize);
        for ch in typed.chars() {
            splice(&mut h, range.0, range.1, &ch.to_string());
            let next = field(&h).1 as usize;
            range = (next, next);
        }
        check_edit(&h, expected, caret);
    }
}

#[test]
fn rejected_text_preserves_the_selection_and_the_digits_it_would_replace() {
    for (anchor, focus) in [(0, 14), (6, 6), (8, 2)] {
        let mut h = mask(MaskPattern::us_phone(), "4155550199");
        select(&mut h, anchor, focus);
        let (lo, hi) = (anchor.min(focus), anchor.max(focus));
        splice(&mut h, lo as usize, hi as usize, "x");
        assert_eq!(field(&h).0, "(415) 555-0199");
        let row = h
            .surface
            .store()
            .try_row::<TextInputTable>(h.find("m"))
            .expect("field");
        assert_eq!(
            (row.selection_start(), row.selection_end()),
            (anchor, focus)
        );
    }
    let mut h = mask(MaskPattern::us_phone(), "4155550199");
    select(&mut h, 4, 6);
    splice(&mut h, 4, 6, "");
    check_edit(&h, "(415) 550-199", 3);
}

#[test]
fn cancelled_composition_without_text_preserves_the_host_caret() {
    let mut h = mask(MaskPattern::parse("aaa-aaa"), "abcdef");
    let id = h.find("m");
    select(&mut h, 2, 2);
    let generation = field(&h).2;
    send(&mut h, |b, [start, end]| {
        b.push_composition(
            SurfaceId::ROOT,
            id,
            start,
            TextInputEvent::CompositionStart,
            "",
        );
        b.push_composition(SurfaceId::ROOT, id, end, TextInputEvent::CompositionEnd, "");
    });
    assert_eq!(field(&h).2, generation);
    splice(&mut h, 2, 2, "x");
    check_edit(&h, "abx-cde", 4);
}

#[test]
fn raw_date_and_formatted_date_round_trip_and_pasted_country_code_is_not_a_slot() {
    for initial in ["201229", "2020-12-29"] {
        let h = mask(MaskPattern::parse("2099-99-99"), initial);
        assert_eq!(field(&h).0, "2020-12-29");
    }
    let mut h = mask(MaskPattern::parse("+1 (999) 999-9999"), "");
    splice(&mut h, 0, 0, "14155550199");
    check_edit(&h, "+1 (415) 555-0199", 17);
}

#[test]
fn unicode_guides_empty_masks_and_custom_normalizers_use_valid_host_offsets() {
    for spec in [
        "(999) 999-9999",
        "+1 (999) 999-9999",
        "0x****",
        "é9ß-aa*",
        "99",
        "",
        "--",
        "aa99",
        "2099-99-99",
    ] {
        for guide in [None, Some('_')] {
            let mut h = mask(MaskPattern::parse(spec).with_guide(guide), "15aé2");
            for token in [
                "1",
                "5",
                "x",
                "é",
                "日本",
                "👨‍👩‍👧",
                "-",
                "(415) 555",
                "+1",
                "_",
                " ",
                "e\u{301}",
            ] {
                let len = field(&h).0.len();
                select(&mut h, u32::MAX, 0);
                splice(&mut h, 0, len, token);
                let (text, end, _) = field(&h);
                assert!(text.is_char_boundary(end as usize), "{spec} / {token}");
            }
        }
    }
    fn upper(c: char) -> Option<char> {
        c.is_ascii_lowercase().then(|| c.to_ascii_uppercase())
    }
    let mut h = mask(
        MaskPattern::custom(vec![MaskToken::Slot(MaskSlotKind::Custom(upper)); 2]),
        "",
    );
    splice(&mut h, 0, 0, "a");
    splice(&mut h, 1, 1, "b");
    check_edit(&h, "AB", 2);
}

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
            let form = LocalSignal::new(Form { name: "abc".into(), ..Form::default() });
            out.set(Some(form));
            let value = TextProp::Derived(Box::new(move || std::borrow::Cow::Owned(form.get().name)));
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("aaaa"))
                .on_change(move |text: String| {
                    form.try_write(|f| {
                        f.name = text;
                        f.changes += 1;
                    }).expect("live form");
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
            b.push_composition(SurfaceId::ROOT, id, at, TextInputEvent::CompositionStart, "e");
        });
        h.surface.in_root_scope(|| {
            form.try_write(|f| {
                f.checked = true;
                parent.clone_into(&mut f.name);
            }).expect("live form");
        });
        h.render();
        send(&mut h, |b, [end, edit]| {
            b.push_composition(SurfaceId::ROOT, id, end, TextInputEvent::CompositionEnd, "é");
            b.push_text_change_with_selection(
                SurfaceId::ROOT, id, edit, "abcé", TextSelection::collapsed(5),
            );
        });
        let expected = Form { name: "abcé".into(), checked: true, changes: 1 };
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
