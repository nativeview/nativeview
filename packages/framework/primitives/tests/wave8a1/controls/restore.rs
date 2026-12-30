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

#[test]
fn separate_fields_share_the_custom_alphabet_across_threads() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static LAST_SCALAR: AtomicUsize = AtomicUsize::new(0);
    fn digit(ch: char) -> Option<char> {
        if ch == char::MAX {
            LAST_SCALAR.fetch_add(1, Ordering::Relaxed);
        }
        ch.is_ascii_digit().then_some(ch)
    }
    let barrier = std::sync::Barrier::new(16);
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                barrier.wait();
                let state = InputMaskState::from_raw(pair(digit), "1x");
                assert_eq!(state.raw(), "1");
            });
        }
    });
    assert!(
        LAST_SCALAR.load(Ordering::Relaxed) <= 1,
        "full scans: {}",
        LAST_SCALAR.load(Ordering::Relaxed)
    );
}

#[test]
fn fifty_independent_fields_restore_without_repeating_a_unicode_scan() {
    fn digit(c: char) -> Option<char> {
        c.is_ascii_digit().then_some(c)
    }
    fn upper(c: char) -> Option<char> {
        c.is_ascii_lowercase().then(|| c.to_ascii_uppercase())
    }
    for (kind, input, expected) in [
        (MaskSlotKind::Digit, "1x", "1"),
        (MaskSlotKind::AsciiUppercase, "ab", "AB"),
        (MaskSlotKind::AsciiLowercase, "AB", "ab"),
        (MaskSlotKind::Identity, "水1", "水1"),
        (MaskSlotKind::Custom(digit), "1x", "1"),
        (MaskSlotKind::Custom(upper), "ab", "AB"),
    ] {
        let field = || {
            let pattern = MaskPattern::custom(vec![MaskToken::Slot(kind); 2]);
            InputMaskState::from_raw(pattern, input)
        };
        // A callback can have an arbitrary non-ASCII preimage. Its first
        // reverse lookup is shared. Built-ins are timed cold.
        if matches!(kind, MaskSlotKind::Custom(_)) {
            assert_eq!(field().raw(), expected);
        }
        let start = std::time::Instant::now();
        for _ in 0..50 {
            assert_eq!(field().raw(), expected);
        }
        eprintln!("50 fresh {kind:?} {input:?} fields: {:?}", start.elapsed());
    }
}

#[test]
fn ascii_case_slots_are_idempotent_and_reject_non_letters() {
    for (kind, expected) in [
        (MaskSlotKind::AsciiUppercase, "AZ"),
        (MaskSlotKind::AsciiLowercase, "az"),
    ] {
        let pattern = MaskPattern::custom(vec![MaskToken::Slot(kind); 2]);
        assert_eq!(pattern.validate("é1!"), MaskValidationState::Empty);
        let mut editor = InputMaskState::new(pattern.clone());
        assert_eq!(editor.apply_change("éa9Z").raw, expected);
        assert_eq!(pattern.format_raw(expected), expected);
        assert_eq!(pattern.validate(expected), MaskValidationState::Complete);
        assert_eq!(InputMaskState::from_raw(pattern, expected).raw(), expected);
    }
}
