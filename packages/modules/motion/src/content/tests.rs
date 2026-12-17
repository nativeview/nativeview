//! [`GlyphDiff`] alignment edge cases and [`counts_up`].

use super::*;

/// `(glyph, change)` of every current slot.
fn changes(d: &GlyphDiff) -> Vec<(&str, SlotChange)> {
    d.slots().iter().map(|s| (d.glyph(s), s.change)).collect()
}

fn ids(d: &GlyphDiff) -> Vec<SlotId> {
    d.slots().iter().map(|s| s.id).collect()
}

use SlotChange::{Inserted as I, Kept as K, Replaced as R};

#[test]
fn first_text_inserts_every_grapheme_and_an_equal_text_keeps_all() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    assert!(d.update("£32.50"));
    assert!(d.slots().iter().all(|s| s.change == I));
    let before = ids(&d);
    assert!(!d.update("£32.50"));
    assert!(d.slots().iter().all(|s| s.change == K));
    assert_eq!(ids(&d), before);
    assert!(d.removed().is_empty());
}

#[test]
fn same_length_amount_replaces_only_changed_digits_in_place() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("£32.50");
    let before = ids(&d);
    assert!(d.update("£47.20"));
    assert_eq!(changes(&d), [("£", K), ("4", R), ("7", R), (".", K), ("2", R), ("0", K)]);
    assert_eq!(ids(&d), before, "every slot keeps its identity");
}

#[test]
fn grouping_separator_appears_with_place_value_alignment() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("999");
    let nines = ids(&d);
    d.update("1,000");
    assert_eq!(changes(&d), [("1", I), (",", I), ("0", R), ("0", R), ("0", R)]);
    assert_eq!(&ids(&d)[2..], nines.as_slice());
    // And back: the separator and the leading digit leave, the units stay in their slots.
    d.update("999");
    assert_eq!(changes(&d), [("9", R), ("9", R), ("9", R)]);
    assert_eq!(ids(&d), nines);
    assert_eq!(d.removed().iter().map(|r| r.1).collect::<Vec<_>>(), [0, 0], "both removed before the first slot");
}

#[test]
fn place_value_beats_matching_leading_digits() {
    // An edit alignment would keep the leading `1` and shift `3`, `4`; place value rolls each
    // digit and inserts the new ten-thousands digit.
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("1,234");
    let old = ids(&d);
    d.update("12,345");
    assert_eq!(changes(&d), [("1", I), ("2", R), (",", K), ("3", R), ("4", R), ("5", R)]);
    assert_eq!(&ids(&d)[1..], old.as_slice());
}

#[test]
fn currency_prefix_and_suffix_align_as_text_around_the_number() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("£9.99");
    let pound = d.slots()[0].id;
    d.update("£10.00");
    assert_eq!(changes(&d), [("£", K), ("1", I), ("0", R), (".", K), ("0", R), ("0", R)]);
    assert_eq!(d.slots()[0].id, pound);

    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("12 kr");
    d.update("9 kr");
    assert_eq!(changes(&d), [("9", R), (" ", K), ("k", K), ("r", K)]);
    assert_eq!(d.removed().len(), 1);
}

#[test]
fn sign_change_inserts_and_removes_the_minus_only() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("£5");
    let five = ids(&d);
    d.update("-£5");
    assert_eq!(changes(&d), [("-", I), ("£", K), ("5", K)]);
    assert_eq!(&ids(&d)[1..], five.as_slice());
    d.update("£5");
    assert_eq!(changes(&d), [("£", K), ("5", K)]);
    assert_eq!(d.removed().len(), 1);
    assert_eq!(ids(&d), five);
}

#[test]
fn text_without_digits_aligns_by_edit_distance() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("Loading");
    d.update("Loaded");
    let kept: String = changes(&d).iter().filter(|(_, c)| *c == K).map(|(g, _)| *g).collect();
    assert!(kept.starts_with("Load"), "{kept}");
    assert_eq!(d.slots().len(), 6);
}

#[test]
fn glyph_alignment_keeps_equal_graphemes_and_ties_pair_from_the_end() {
    let mut d = GlyphDiff::new(SlotAlignment::Glyphs);
    d.update("abc");
    d.update("xbc");
    assert_eq!(changes(&d), [("x", R), ("b", K), ("c", K)]);
    d.update("bc");
    assert_eq!(changes(&d), [("b", K), ("c", K)]);
    d.update("abcd");
    assert_eq!(changes(&d), [("a", I), ("b", K), ("c", K), ("d", I)]);
}

#[test]
fn grapheme_clusters_are_single_slots() {
    let mut d = GlyphDiff::new(SlotAlignment::Glyphs);
    // Family emoji (ZWJ sequence), a flag, `e` + combining acute, a Devanagari conjunct.
    d.update("👨‍👩‍👧 🇬🇧 e\u{301} क्ष");
    let glyphs: Vec<&str> = changes(&d).iter().map(|(g, _)| *g).collect();
    assert_eq!(glyphs, ["👨‍👩‍👧", " ", "🇬🇧", " ", "e\u{301}", " ", "क्ष"]);
    d.update("👨‍👩‍👧 🇫🇷 e\u{301} क्ष");
    assert_eq!(changes(&d)[2], ("🇫🇷", R));
    assert_eq!(changes(&d).iter().filter(|(_, c)| *c == R).count(), 1);
}

#[test]
fn right_to_left_text_is_one_slot() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("123");
    let first = ids(&d);
    d.update("שלום 124");
    assert_eq!(changes(&d), [("שלום 124", I)], "the digit slots leave, one slot arrives");
    assert_eq!(d.removed().iter().map(|r| r.0).collect::<Vec<_>>(), first);
    let whole = d.slots()[0].id;
    d.update("שלום 125");
    assert_eq!(changes(&d), [("שלום 125", R)]);
    assert_eq!(d.slots()[0].id, whole);
    // Arabic-Indic digits have no strong direction: aligned digit by digit.
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("١٢٣");
    d.update("١٢٤");
    assert_eq!(changes(&d), [("١", K), ("٢", K), ("٤", R)]);
}

#[test]
fn whole_alignment_keeps_one_slot_and_empty_text_removes_it() {
    let mut d = GlyphDiff::new(SlotAlignment::Whole);
    d.update("Saved");
    let id = d.slots()[0].id;
    d.update("Saving…");
    assert_eq!(changes(&d), [("Saving…", R)]);
    assert_eq!(d.slots()[0].id, id);
    d.update("");
    assert!(d.slots().is_empty());
    assert_eq!(d.removed(), [(id, 0)]);
    d.update("Done");
    assert_eq!(changes(&d), [("Done", I)]);
    assert_ne!(d.slots()[0].id, id, "a removed slot never comes back");
}

#[test]
fn empty_to_number_and_back() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("");
    assert!(d.slots().is_empty());
    d.update("42");
    assert_eq!(changes(&d), [("4", I), ("2", I)]);
    let removed = ids(&d);
    d.update("");
    assert_eq!(d.removed().iter().map(|r| r.0).collect::<Vec<_>>(), removed);
}

#[test]
fn long_texts_are_one_slot_and_switching_replaces_every_slot() {
    let mut d = GlyphDiff::new(SlotAlignment::Glyphs);
    d.update("abc");
    let glyphs = ids(&d);
    let long = "x".repeat(MAX_ALIGNED_GRAPHEMES + 1);
    d.update(&long);
    assert_eq!(changes(&d), [(long.as_str(), I)]);
    assert_eq!(d.removed().iter().map(|r| r.0).collect::<Vec<_>>(), glyphs);
    let whole = d.slots()[0].id;
    d.update(&"y".repeat(MAX_ALIGNED_GRAPHEMES + 2));
    assert_eq!((d.slots().len(), d.slots()[0].id, d.slots()[0].change), (1, whole, R));
    d.update("short");
    assert_eq!(changes(&d), [("s", I), ("h", I), ("o", I), ("r", I), ("t", I)]);
    assert_eq!(d.removed(), [(whole, 0)]);
    d.update("shorter");
    assert_eq!(changes(&d).iter().filter(|(_, c)| *c == K).count(), 5, "aligned glyph by glyph again");
}

#[test]
fn rapid_updates_keep_identities_stable() {
    let mut d = GlyphDiff::new(SlotAlignment::Numeric);
    d.update("0");
    let units = d.slots()[0].id;
    for n in 1..=120u32 {
        d.update(&n.to_string());
        assert_eq!(d.slots().last().map(|s| s.id), Some(units), "units digit keeps its slot at {n}");
    }
    // The last change was 119 → 120: the hundreds digit (inserted at 100) stays.
    assert_eq!(changes(&d), [("1", K), ("2", R), ("0", R)]);
}

#[test]
fn counts_up_compares_signed_magnitudes() {
    assert!(counts_up("£32.50", "£47.25"));
    assert!(!counts_up("£47.25", "£32.50"));
    assert!(counts_up("999", "1,000"));
    assert!(!counts_up("1,000", "999"));
    assert!(counts_up("-5", "3"));
    assert!(!counts_up("3", "−5"), "U+2212 minus");
    assert!(counts_up("-7", "-5"));
    assert!(!counts_up("-5", "-7"));
    assert!(counts_up("007", "8"), "leading zeros do not count");
    assert!(counts_up("same", "same"));
    assert!(counts_up("١٢٣", "١٢٤"));
    assert!(counts_up("- £5", "£5"), "a minus before the currency sign negates");
    assert!(counts_up("a-b 5", "a-b 6"), "a hyphen inside a word is no sign");
}
