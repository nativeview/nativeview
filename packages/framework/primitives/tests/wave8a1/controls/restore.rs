//! Restoring a saved raw value in a new form must be independent of editing history.

use nativeview_primitives::input_mask::{
    InputMaskState, MaskPattern, MaskSlotKind, MaskToken, MaskValidationState,
};

fn pair(transform: fn(char) -> Option<char>) -> MaskPattern {
    MaskPattern::custom(vec![MaskToken::Slot(MaskSlotKind::Custom(transform)); 2])
}

fn check_restore(transform: fn(char) -> Option<char>, typed: &str, saved: &str) {
    let fresh = pair(transform);
    let used = pair(transform);
    assert_eq!(fresh, used);
    let mut editor = InputMaskState::new(used.clone());
    assert_eq!(editor.apply_change(typed).raw, saved);
    let saved_validation = fresh.validate(saved);
    assert_eq!(saved_validation, used.validate(saved));
    assert_eq!(saved_validation, MaskValidationState::Complete);
    assert_eq!(
        InputMaskState::with_initial(pair(transform), saved).raw(),
        saved
    );
    assert_eq!(
        InputMaskState::from_raw(pair(transform), saved).raw(),
        saved
    );
    let mut restored = InputMaskState::new(pair(transform));
    let edit = restored.set_raw(saved);
    assert_eq!(edit.raw, saved);
    assert_eq!(edit.formatted, saved);
    assert_eq!(edit.validation, MaskValidationState::Complete);
    assert_eq!(pair(transform).format_raw(saved), saved);
    assert_eq!(pair(transform).extract_raw(saved), saved);
}

#[test]
fn restores_symbols() {
    check_restore(|ch| (ch == 'x').then_some('★'), "xx", "★★");
}

#[test]
fn restores_transliterated_digits() {
    check_restore(
        |ch| {
            "٠١٢٣٤٥٦٧٨٩"
                .chars()
                .zip('0'..='9')
                .find_map(|(d, c)| (d == ch).then_some(c))
        },
        "١٤",
        "14",
    );
}

#[test]
fn restores_turkish_capitals() {
    check_restore(|ch| (ch == 'ı').then_some('I'), "ıı", "II");
}

#[test]
fn restores_a_shift_without_shifting_twice() {
    check_restore(
        |ch| ch.is_ascii_lowercase().then(|| char::from(ch as u8 + 1)),
        "ab",
        "bc",
    );
}

#[test]
fn empty_raw_clears_a_typed_prefix() {
    let mut state = InputMaskState::new(MaskPattern::us_phone());
    assert_eq!(state.apply_change("(").formatted, "(");
    let cleared = state.set_raw("");
    assert!(cleared.changed);
    assert_eq!(cleared.formatted, "");
    assert_eq!(cleared.raw, "");
    assert_eq!(cleared.caret_byte, 0);
    assert!(!state.set_raw("").changed);
}

#[test]
fn reverse_lookups_cover_the_last_scalar_and_do_not_grow_with_traffic() {
    let pattern = pair(|ch| (ch == char::MAX).then_some('★'));
    assert_eq!(pattern.validate("★★"), MaskValidationState::Complete);
    let clone = pattern.clone();
    let mut buffer = [0; 4];
    let (_, stats) = nativeview_test_support::measure_allocs(|| {
        for c in char::MIN..=char::MAX {
            let actual = clone.validate(c.encode_utf8(&mut buffer));
            assert_eq!(actual.is_empty(), c != '★' && c != char::MAX);
        }
    });
    assert_eq!(stats.allocs, 0);

    // Probe both sides of the short UTF-8 boundary and the last output bit.
    let limits = pair(|ch| match ch {
        '\u{7ff}' => Some(char::MAX),
        '\u{800}' => Some('★'),
        _ => None,
    });
    assert_eq!(
        limits.validate("\u{10ffff}★"),
        MaskValidationState::Complete
    );
    assert!(limits.validate("\u{10fffe}").is_empty());
}

#[test]
fn raw_restore_respects_slot_boundaries_and_formatted_separators() {
    let slot = MaskToken::Slot(MaskSlotKind::Custom(|ch| {
        ch.is_ascii_lowercase().then(|| char::from(ch as u8 + 1))
    }));
    let pattern = MaskPattern::custom(vec![slot, MaskToken::Literal('-'), slot]);
    let mut state = InputMaskState::with_initial(pattern, "b-c");
    assert_eq!(state.raw(), "bc");
    assert_eq!(state.set_value("c-d").raw, "cd");
    assert_eq!(state.set_raw("ab").formatted, "b-c");
    assert_eq!(state.set_raw("bc").formatted, "b-c");
    assert_eq!(state.set_raw("").formatted, "");
    assert_eq!(state.apply_change("a").raw, "b");
    assert_eq!(state.apply_change("bb").raw, "bc");
}
