//! `InputMask` patterns, edits at the caret, paste, an IME and the reactive handle.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_primitives::input_mask::{
    InputMaskState, MaskPattern, MaskSelection, MaskSlotKind, MaskToken, MaskValidationState,
    char_to_byte, use_input_mask,
};
use nativeview_reactive::{ReactiveRuntime, create_effect, flush};

use crate::run_with_disposable_scope;

#[test]
fn input_mask_grammar_presets_escaped_literals_and_custom_transform() {
    let phone = MaskPattern::us_phone();
    assert!(phone.is_digits_only());
    assert_eq!(phone.slot_count(), 10);
    assert_eq!(phone.format_raw("4155550199"), "(415) 555-0199");
    assert_eq!(phone.extract_raw("(415) 555-0199"), "4155550199");
    assert_eq!(phone.validate(""), MaskValidationState::Empty);
    assert_eq!(
        phone.validate("415"),
        MaskValidationState::Incomplete {
            filled: 3,
            total: 10
        }
    );
    assert_eq!(phone.validate("4155550199"), MaskValidationState::Complete);

    let iso = MaskPattern::date_iso();
    assert_eq!(iso.format_raw("20261229"), "2026-12-29");
    assert_eq!(MaskPattern::date_mdy().format_raw("12292026"), "12/29/2026");
    assert_eq!(
        MaskPattern::credit_card().format_raw("4242424242424242"),
        "4242 4242 4242 4242"
    );
    assert_eq!(MaskPattern::time_24h().format_raw("0945"), "09:45");

    // Escaped literal `\+` stays literal '+' rather than slot.
    let prefixed = MaskPattern::parse(r"\+1 (999) 999").with_guide(Some('_'));
    assert_eq!(prefixed.slot_count(), 6);
    assert_eq!(prefixed.format_raw("415"), "+1 (415) ___");
    assert_eq!(prefixed.extract_raw("+1 (415) 222"), "415222");

    // Custom predicate/transform slot (uppercase hex).
    fn hex_upper(ch: char) -> Option<char> {
        ch.is_ascii_hexdigit().then(|| ch.to_ascii_uppercase())
    }
    let hex_pat = MaskPattern::custom(vec![
        MaskToken::Literal('#'),
        MaskToken::Slot(MaskSlotKind::Custom(hex_upper)),
        MaskToken::Slot(MaskSlotKind::Custom(hex_upper)),
        MaskToken::Slot(MaskSlotKind::Custom(hex_upper)),
    ]);
    assert_eq!(hex_pat.format_raw("a0f"), "#A0F");
    assert_eq!(hex_pat.extract_raw("#z9c!e"), "9CE");
}

fn uppercase_pattern(separator: char) -> MaskPattern {
    fn upper(c: char) -> Option<char> {
        c.is_ascii_lowercase().then(|| c.to_ascii_uppercase())
    }
    let slot = MaskToken::Slot(MaskSlotKind::Custom(upper));
    MaskPattern::custom(vec![slot, slot, MaskToken::Literal(separator), slot, slot])
}

#[test]
fn transformed_raw_round_trips_through_initial_value_and_parent_writes() {
    let pattern = uppercase_pattern('-');
    let original = InputMaskState::with_initial(pattern.clone(), "abcd");
    let raw = original.raw();
    assert_eq!(raw, "ABCD");
    assert_eq!(
        InputMaskState::with_initial(pattern.clone(), raw).formatted(),
        "AB-CD"
    );
    let mut state = InputMaskState::new(pattern.clone());
    assert_eq!(state.set_value(raw).formatted, "AB-CD");
    assert_eq!(pattern.extract_raw(raw), raw);
    assert_eq!(pattern.format_raw(raw), "AB-CD");
    assert_eq!(pattern.validate(raw), MaskValidationState::Complete);
    assert_eq!(state.set_raw("1234").raw, "");
    assert_eq!(state.set_raw(raw).formatted, "AB-CD");
    assert_eq!(state.set_raw("aBcD").raw, raw);
}

#[test]
fn transformed_raw_can_start_with_a_literal_and_only_accepts_proven_outputs() {
    fn to_upper(ch: char) -> Option<char> {
        match ch {
            'a' | 'b' | 'é' => ch.to_uppercase().next(),
            _ => None,
        }
    }
    let slot = MaskToken::Slot(MaskSlotKind::Custom(to_upper));
    let pattern = MaskPattern::custom(vec![MaskToken::Literal('A'), slot, slot]);
    let raw = InputMaskState::with_initial(pattern.clone(), "ab")
        .raw()
        .to_owned();
    assert_eq!(raw, "AB");
    assert_eq!(pattern.extract_raw(&raw), raw);
    assert_eq!(pattern.extract_raw("AAB"), raw);
    assert_eq!(pattern.extract_raw("AÉ"), "AÉ");
    assert_eq!(pattern.sanitize_raw("AZÉ"), "AÉ");
    assert_eq!(pattern.extract_raw("ZZ"), "");
}

#[test]
fn changing_delimiters_keeps_normalized_slots_and_revalidates_new_kinds() {
    let mut state = InputMaskState::with_initial(uppercase_pattern('-'), "abcd");
    let edit = state.set_pattern(uppercase_pattern('/'));
    assert_eq!(edit.formatted, "AB/CD");
    assert_eq!(edit.raw, "ABCD");
    assert_eq!(edit.caret_byte, 5);
    assert_eq!(state.set_pattern(MaskPattern::parse("9999")).raw, "");
}

#[test]
fn transformed_parent_writes_validate_formatted_slots_and_truncate_overflow() {
    let pattern = uppercase_pattern('-');
    let mut state = InputMaskState::with_initial(pattern.clone(), "abcd");
    assert_eq!(state.formatted(), "AB-CD");
    for (input, display, raw) in [
        ("AB-C", "AB-C", "ABC"),
        ("ab", "AB", "AB"),
        ("", "", ""),
        ("AB-CD", "AB-CD", "ABCD"),
        ("AB-CDE", "AB-CD", "ABCD"),
        ("ABCDE", "AB-CD", "ABCD"),
        ("Abc", "AB-C", "ABC"),
        ("12-3", "", ""),
        ("AB/C", "", ""),
        ("A", "A", "A"),
        ("AB", "AB", "AB"),
        ("abcd", "AB-CD", "ABCD"),
    ] {
        let edit = state.set_value(input);
        assert_eq!(edit.formatted, display, "{input}");
        assert_eq!(edit.raw, raw, "{input}");
        assert_eq!(edit.caret_byte, display.len());
        assert_eq!(pattern.extract_raw(input), raw);
    }
    assert_eq!(state.set_raw("ABCD").raw, "ABCD");
    assert!(!state.apply_paste("AB-CD").changed);
    let guided = pattern.with_guide(Some('·'));
    let mut state = InputMaskState::with_initial(guided, "AB-C·");
    assert_eq!((state.raw(), state.formatted()), ("ABC", "AB-C·"));
    assert_eq!(state.caret_byte(), 4);
    assert_eq!(state.set_value("A·-··").raw, "A");
    assert_eq!(state.set_value("AB-c·").raw, "ABC");
}

#[test]
fn transformed_parent_writes_keep_an_ambiguous_raw_prefix() {
    fn hex(c: char) -> Option<char> {
        c.is_ascii_hexdigit().then(|| c.to_ascii_uppercase())
    }
    let slot = MaskToken::Slot(MaskSlotKind::Custom(hex));
    let pattern = MaskPattern::custom(vec![MaskToken::Literal('1'), slot, slot]);
    assert_eq!(pattern.extract_raw("1"), "1");
    assert_eq!(pattern.extract_raw("1a"), "1A");
    assert_eq!(pattern.extract_raw("1AB"), "AB");
}

#[test]
fn transformed_parent_writes_retain_known_outputs_of_non_case_transforms() {
    fn symbol(ch: char) -> Option<char> {
        (ch == 'x').then_some('★')
    }
    let slot = MaskToken::Slot(MaskSlotKind::Custom(symbol));
    let pattern = MaskPattern::custom(vec![slot, MaskToken::Literal('/'), slot, slot]);
    let mut state = InputMaskState::with_initial(pattern, "xxx");
    let changed = MaskPattern::custom(vec![slot, MaskToken::Literal('-'), slot]);
    assert_eq!(state.set_pattern(changed).formatted, "★-★");
    assert_eq!(state.set_value("★-★").raw, "★★");
    assert_eq!(state.set_value("★-!").raw, "");
}

fn check_mask_echo(transform: fn(char) -> Option<char>, input: &str, canonical: &str) {
    let slot = MaskToken::Slot(MaskSlotKind::Custom(transform));
    let pattern = MaskPattern::custom(vec![slot; input.chars().count()]);
    let mut state = InputMaskState::new(pattern.clone());
    let initial = state.set_raw(input);
    assert_eq!(initial.raw, canonical);
    assert_eq!(initial.validation, MaskValidationState::Complete);
    state.set_selection_chars(1, 0);
    let echo = state.set_raw(&initial.raw);
    assert!(!echo.changed);
    assert_eq!(echo.raw, canonical);
    assert_eq!(state.selection(), MaskSelection::range(1, 0));
    assert_eq!(pattern.validate(&initial.raw), initial.validation);
    assert_eq!(state.pattern().validate(state.raw()), state.validation());
    assert_eq!(pattern.validate("!"), MaskValidationState::Empty);
    assert!(!state.set_value(&initial.formatted).changed);
    assert_eq!(state.selection(), MaskSelection::range(1, 0));
}

#[test]
fn mask_echo_accepts_symbols_outside_the_input_alphabet() {
    check_mask_echo(|c| (c == 'x').then_some('★'), "xx", "★★");
}

#[test]
fn mask_echo_accepts_transliterated_digits() {
    check_mask_echo(
        |c| {
            "٠١٢٣٤٥٦٧٨٩"
                .chars()
                .zip('0'..='9')
                .find_map(|(d, ascii)| (d == c).then_some(ascii))
        },
        "١٤٧",
        "147",
    );
}

#[test]
fn mask_echo_does_not_apply_a_shift_twice() {
    check_mask_echo(
        |c| {
            c.is_ascii_lowercase()
                .then(|| char::from_u32(u32::from(c) + 1))
                .flatten()
        },
        "abc",
        "bcd",
    );
}

#[test]
fn mask_echo_accepts_uppercase_output_without_a_lowercase_inverse() {
    check_mask_echo(|c| (c == 'ı').then_some('I'), "ı", "I");
}

#[test]
fn mask_echo_validates_outputs_after_incremental_edits_and_reformatting() {
    let slot = MaskToken::Slot(MaskSlotKind::Custom(|ch| (ch == 'x').then_some('★')));
    let pattern = MaskPattern::custom(vec![slot, slot]);
    let mut state = InputMaskState::new(pattern.clone());
    state.apply_change("x");
    assert_eq!(pattern.validate("★"), state.validation());
    assert_eq!(state.apply_paste("x").raw, "★★");
    assert_eq!(pattern.validate(state.raw()), MaskValidationState::Complete);
    let next = MaskPattern::custom(vec![slot, MaskToken::Literal('-'), slot]);
    state.set_pattern(next.clone());
    assert_eq!(next.validate(state.raw()), MaskValidationState::Complete);
    assert_eq!(next.validate("!!"), MaskValidationState::Empty);
    assert_eq!(state.set_raw("!!").raw, "");
    assert_eq!(state.set_raw("★★").formatted, "★-★");
}

#[test]
fn mask_echo_does_not_promote_a_custom_output_to_an_unrelated_slot() {
    let x = MaskToken::Slot(MaskSlotKind::Custom(|ch| (ch == 'x').then_some('★')));
    let y = MaskToken::Slot(MaskSlotKind::Custom(|ch| (ch == 'y').then_some('☆')));
    let pattern = MaskPattern::custom(vec![x, y]);
    let mut state = InputMaskState::new(pattern.clone());
    assert_eq!(state.set_raw("xy").raw, "★☆");
    assert_eq!(state.set_raw("★★").raw, "★");
    assert_eq!(state.set_raw("☆").raw, "");
    assert_eq!(pattern.validate("☆"), MaskValidationState::Empty);
}

#[test]
fn mask_echo_preserves_an_ambiguous_partial_display() {
    for slot in [
        MaskSlotKind::Alpha,
        MaskSlotKind::Custom(|c| c.is_ascii_lowercase().then(|| c.to_ascii_uppercase())),
    ] {
        let pattern = MaskPattern::custom(vec![
            MaskToken::Literal('A'),
            MaskToken::Slot(slot),
            MaskToken::Slot(slot),
        ]);
        let mut state = InputMaskState::new(pattern);
        let initial = state.set_raw(if slot == MaskSlotKind::Alpha {
            "B"
        } else {
            "b"
        });
        assert_eq!(initial.formatted, "AB");
        state.set_selection_chars(2, 1);
        let echo = state.set_value(&initial.formatted);
        assert_eq!(echo.raw, "B");
        assert!(!echo.changed);
        assert_eq!(state.selection(), MaskSelection::range(2, 1));
    }
}

#[test]
fn deleting_only_selected_literals_or_guides_never_reaches_a_filled_slot() {
    for (pattern, shown, start, end) in [
        (MaskPattern::parse("99/99"), "23/4", 2, 3),
        (MaskPattern::parse("99 — 99"), "23 — 4", 2, 5),
        (
            MaskPattern::parse("99/999").with_guide(Some('🟢')),
            "23/4🟢🟢",
            4,
            6,
        ),
        (
            MaskPattern::parse("99/99/99").with_guide(Some('·')),
            "23/4·/··",
            4,
            7,
        ),
    ] {
        let from = char_to_byte(shown, start);
        let to = char_to_byte(shown, end);
        let mut next = shown.to_owned();
        next.replace_range(from..to, "");
        for (anchor, focus) in [(from, to), (to, from)] {
            let mut state = InputMaskState::with_initial(pattern.clone(), "234");
            assert_eq!(state.formatted(), shown);
            for edit in 0..4 {
                state.set_selection_bytes(anchor, focus);
                let result = match edit {
                    0 => state.apply_backspace(),
                    1 => state.apply_delete(),
                    2 => state.apply_change(&next),
                    _ => state.apply_change_at(&next, Some(from)),
                };
                assert_eq!(result.raw, "234", "{shown} {anchor}..{focus} edit {edit}");
                assert_eq!(result.formatted, shown);
                assert!(!result.changed);
                assert_eq!(state.selection(), MaskSelection::caret(start));
                assert_eq!(result.caret_byte, from);
            }
        }
    }
}

#[test]
fn forward_delete_in_unfilled_slots_preserves_the_value_and_caret() {
    for guide in ['_', '·'] {
        let pattern = MaskPattern::parse("99/99/9999").with_guide(Some(guide));
        let mut state = InputMaskState::with_initial(pattern, "1");
        let shown = "1_/__/____".replace('_', &guide.to_string());
        assert_eq!(state.formatted(), shown);
        for (start, end) in [(4, 5), (1, 2), (2, 3), (3, 5), (5, 10), (9, 10)] {
            state.set_selection_chars(start, start);
            let mut next = shown.clone();
            let from = state.caret_byte();
            let to = char_to_byte(&shown, end);
            next.replace_range(from..to, "");
            let result = state.apply_change_at(&next, Some(from));
            assert_eq!(result.raw, "1", "Delete at {start}..{end}");
            assert_eq!(result.formatted, shown);
            assert_eq!(result.caret_byte, from);
            assert!(!result.changed);
        }

        // Backspace at the other side of the same guide still deletes the last slot.
        state.set_selection_chars(5, 5);
        let next = "1_/_/____".replace('_', &guide.to_string());
        let result = state.apply_change_at(&next, Some(char_to_byte(&next, 4)));
        assert!(result.raw.is_empty());
    }
}

#[test]
fn input_mask_caret_mid_insert_backspace_delete_over_delimiters_paste_and_ime() {
    let mut st = InputMaskState::new(MaskPattern::us_phone());

    // Incremental typing advances caret past literal delimiters.
    let r1 = st.apply_change("415");
    assert_eq!(r1.raw, "415");
    assert_eq!(r1.formatted, "(415");
    assert_eq!(r1.caret_char, 4);

    let r2 = st.apply_change("(4155");
    assert_eq!(r2.raw, "4155");
    assert_eq!(r2.formatted, "(415) 5");
    assert_eq!(r2.caret_char, 7);

    // Full phone number then mid-string insert & Backspace over literal ") ".
    let _ = st.set_value("4155550199");
    assert_eq!(st.formatted(), "(415) 555-0199");

    // Caret right after ") " (index 6 -> before '5') + Backspace deletes preceding slot '5' in 415.
    st.set_selection_chars(6, 6);
    let bs = st.apply_backspace();
    assert_eq!(bs.raw, "415550199");
    assert_eq!(bs.formatted, "(415) 550-199");
    assert_eq!(bs.caret_char, 3);

    // Forward Delete right before "-" (index 9 in "(415) 550-199") deletes '1' after "-".
    st.set_selection_chars(9, 9);
    let del = st.apply_delete();
    assert_eq!(del.raw, "41555099");
    assert_eq!(del.formatted, "(415) 550-99");
    assert_eq!(del.caret_char, 9);

    // Selection replacement + paste stripping matching delimiters.
    st.set_selection_chars(1, 4); // selects "415"
    let pasted = st.apply_paste("(650)");
    assert_eq!(pasted.raw, "65055099");
    assert_eq!(pasted.formatted, "(650) 550-99");

    // Mid-string insertion via apply_change.
    let _ = st.set_value("123456");
    assert_eq!(st.formatted(), "(123) 456");
    st.set_selection_chars(2, 2); // between '1' and '2'
    let mid = st.apply_change("(1923) 456");
    assert_eq!(mid.raw, "1923456");
    assert_eq!(mid.formatted, "(192) 345-6");
    assert_eq!(mid.caret_char, 3);
    assert_eq!(st.selection(), MaskSelection::caret(3));

    // IME composition guard: active preedit preserved verbatim; finish_composition preserves full
    // buffer without wiping on cancel.
    st.begin_composition();
    assert!(st.is_composing());
    let pre = st.apply_change("にほんご");
    assert_eq!(pre.formatted, "にほんご");
    let _ = st.apply_change("(800) 555-1212");
    let settled = st.finish_composition();
    assert!(!st.is_composing());
    assert_eq!(settled.raw, "8005551212");
    assert_eq!(settled.formatted, "(800) 555-1212");
    assert_eq!(settled.validation, MaskValidationState::Complete);

    // Disposed-scope handle safety.
    run_with_disposable_scope(
        || {
            let h = use_input_mask(MaskPattern::date_iso());
            assert!(h.is_alive());
            let _ = h.set_value("20261229");
            assert_eq!(h.formatted(), "2026-12-29");
            h
        },
        |h| {
            assert!(!h.is_alive());
            assert!(h.apply_change("2027").is_none());
        },
    );
}

#[test]
fn input_mask_repeated_chars_literal_prefix_guide_backspace_and_non_reactive_selection() {
    // 1. Repeated-character Backspace/Insert must NOT jump caret to end of repeated run!
    let mut rep = InputMaskState::new(MaskPattern::us_phone());
    let _ = rep.set_value("5555555555");
    assert_eq!(rep.formatted(), "(555) 555-5555");
    // Caret at index 2 (after first '5'): inserting '5' must land at index 3, not end of string!
    rep.set_selection_chars(2, 2);
    let ins = rep.apply_change("(5555) 555-5555");
    assert_eq!(
        ins.caret_char, 3,
        "repeated-char insert must keep caret at edit site"
    );
    // Caret at index 2 (after first '5'): deleting first '5' leaves caret at index 1!
    let _ = rep.set_value("5555555555");
    rep.set_selection_chars(2, 2);
    let del = rep.apply_change("(55) 555-5555");
    assert_eq!(
        del.caret_char, 1,
        "repeated-char backspace must keep caret at edit site"
    );

    // 2. Single typed character matching slot 0 must NOT be swallowed by leading literal prefix!
    let phone_prefix = MaskPattern::parse(r"\+1 (999) 999-9999");
    assert_eq!(phone_prefix.extract_raw("1"), "1");
    assert_eq!(phone_prefix.extract_raw("+1 (415) 555-0199"), "4155550199");

    let hex_prefix = MaskPattern::parse("0x****");
    assert_eq!(hex_prefix.extract_raw("0"), "0");
    assert_eq!(hex_prefix.extract_raw("0x1A2B"), "1A2B");

    let year_prefix = MaskPattern::parse("2099-99-99");
    assert_eq!(year_prefix.extract_raw("2"), "2");
    assert_eq!(year_prefix.extract_raw("2026-12-29"), "261229");

    let ref_prefix = MaskPattern::parse("REF-***");
    assert_eq!(ref_prefix.extract_raw("R"), "R");
    assert_eq!(ref_prefix.extract_raw("REF-A1B"), "A1B");

    // 3. Backspace on trailing guide character deletes the preceding filled slot.
    let mut guided = InputMaskState::new(MaskPattern::parse("99-99").with_guide(Some('_')));
    let _ = guided.set_value("12");
    assert_eq!(guided.formatted(), "12-__");
    guided.set_selection_chars(5, 5);
    let gbs = guided.apply_backspace();
    assert_eq!(
        gbs.raw, "1",
        "Backspace on trailing guide must delete preceding filled slot"
    );
    assert_eq!(gbs.formatted, "1_-__");
    assert_eq!(gbs.caret_char, 1);

    // 4. Backward selection preserves anchor/focus direction.
    let bwd = MaskSelection::range(5, 2);
    assert_eq!(bwd.anchor, 5);
    assert_eq!(bwd.focus, 2);
    assert_eq!(bwd.start, 2);
    assert_eq!(bwd.end, 5);
    assert!(bwd.is_backward());

    // 5. Updating selection via InputMaskHandle::set_selection_bytes must NOT trigger reactive
    //    subscribers observing `formatted()` / `raw()`.
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let h = use_input_mask(MaskPattern::us_phone());
        let _ = h.set_value("4155550199");
        let effect_runs = Rc::new(Cell::new(0u32));
        let runs_cb = Rc::clone(&effect_runs);
        create_effect(move || {
            let _ = h.formatted();
            runs_cb.set(runs_cb.get() + 1);
        });
        let _ = flush();
        assert_eq!(effect_runs.get(), 1);
        h.set_selection_bytes(2, 6);
        let _ = flush();
        assert_eq!(h.selection(), MaskSelection::range(2, 6));
        assert_eq!(
            effect_runs.get(),
            1,
            "cursor moves must not re-trigger reactive formatted() subscribers"
        );
        // The same subscriber does hear about a new value.
        let _ = h.set_value("415");
        let _ = flush();
        assert_eq!(effect_runs.get(), 2);
    });
}

/// Phones and browsers fill in a number without the separators of the mask.
#[test]
fn input_mask_reads_literals_without_their_separators() {
    let phone = MaskPattern::parse(r"\+1 (999) 999-9999");
    for input in [
        "+1 (415) 555-0199",
        "+14155550199",
        "14155550199",
        "+1 415 555 0199",
        "+1-415-555-0199",
        "1 (415) 555-0199",
        "+4155550199",
        "(415) 555-0199",
        "415.555.0199",
        "4155550199",
    ] {
        assert_eq!(phone.extract_raw(input), "4155550199", "{input}");
        let mut st = InputMaskState::new(phone.clone());
        assert_eq!(
            st.apply_change(input).formatted,
            "+1 (415) 555-0199",
            "{input}"
        );
    }
    // A number that itself starts with the digit of the prefix.
    assert_eq!(phone.extract_raw("1155550199"), "1155550199");
    assert_eq!(phone.extract_raw("+1 (1"), "1");

    // Letters and digits of a prefix count only when all of them are there.
    let reference = MaskPattern::parse("REF-***");
    assert_eq!(reference.extract_raw("REF-A1B"), "A1B");
    assert_eq!(reference.extract_raw("R-A"), "RA");
    assert_eq!(
        MaskPattern::us_phone().extract_raw("(415)555-0199"),
        "4155550199"
    );
}

#[test]
fn input_mask_keeps_the_caret_at_the_edit() {
    let mut st = InputMaskState::new(MaskPattern::us_phone());
    let mut edit = |value: &str, selection: (usize, usize), next: &str| {
        let _ = st.set_value(value);
        st.set_selection_chars(selection.0, selection.1);
        let edit = st.apply_change(next);
        (edit.formatted, edit.caret_char)
    };
    let shown = |formatted: &str, caret: usize| (formatted.to_owned(), caret);

    // Typed over a selection that contains the same character.
    assert_eq!(edit("1234", (2, 4), "(12) 4"), shown("(124", 3));
    assert_eq!(edit("1234", (1, 3), "(23) 4"), shown("(234", 2));
    // Selected backward.
    assert_eq!(edit("1234", (4, 2), "(19) 4"), shown("(194", 3));
    // Forward delete in front of a delimiter takes the digit after it, Backspace the one before.
    assert_eq!(edit("415555", (4, 4), "(415 555"), shown("(415) 55", 4));
    assert_eq!(edit("415555", (5, 5), "(415 555"), shown("(415) 55", 3));
    assert_eq!(edit("415555", (6, 6), "(415)555"), shown("(415) 55", 3));
    // Nothing can be typed in front of the first delimiter.
    assert_eq!(edit("415", (2, 2), "(15"), shown("(15", 1));
    // No slot takes the letter: the caret stays behind the delimiter.
    assert_eq!(edit("415555", (6, 6), "(415) x555"), shown("(415) 555", 6));
}

/// Autofill and a committed composition change the text away from the caret, or all of it.
#[test]
fn input_mask_reads_a_text_the_caret_does_not_explain_as_a_whole() {
    let mut st = InputMaskState::with_initial(MaskPattern::us_phone(), "4155550199");
    let same = st.apply_change("(415) 5550199");
    assert_eq!(same.raw, "4155550199");
    assert!(!same.changed);

    let mut st = InputMaskState::with_initial(MaskPattern::us_phone(), "123456");
    let inserted = st.apply_change("(1923) 456");
    assert_eq!(inserted.raw, "1923456");
    assert_eq!(inserted.caret_char, 3);

    let replaced = st.apply_change("650-555-0100");
    assert_eq!(replaced.formatted, "(650) 555-0100");
    assert_eq!(replaced.caret_char, 14);
}

#[test]
fn a_rejected_paste_and_an_unchanged_composition_preserve_a_backward_selection() {
    let mut state = InputMaskState::with_initial(MaskPattern::parse("2099-99-99"), "201229");
    assert_eq!(state.formatted(), "2020-12-29");
    state.set_selection_chars(7, 2);
    assert!(!state.apply_paste("no digits").changed);
    assert_eq!(state.selection(), MaskSelection::range(7, 2));
    state.begin_composition();
    assert!(!state.finish_composition().changed);
    assert_eq!(state.selection(), MaskSelection::range(7, 2));
}
