//! List marker counter styles, templates and item values (CSS Counter Styles predefined styles,
//! HTML `<ol start reversed>`), plus a zero-allocation guard for the marker path.

use nativeview_tables::tables::list_marker::{list_item_value, marker_parts};
use nativeview_tables::tables::{ListStyleType as T, MarkerPart};
use nativeview_test_support::count_allocs;

fn counter(t: T, v: i32) -> String {
    let mut out = Vec::new();
    t.write_counter(v, &mut out);
    String::from_utf8(out).expect("counter output must be valid UTF-8")
}

fn marker(t: T, template: &str, v: i32) -> String {
    let mut out = Vec::new();
    t.write_marker(template, v, &mut out);
    String::from_utf8(out).expect("marker output must be valid UTF-8")
}

#[test]
fn decimal_styles_cover_zero_negatives_and_the_i32_range() {
    assert_eq!(counter(T::Decimal, 0), "0");
    assert_eq!(counter(T::Decimal, 7), "7");
    assert_eq!(counter(T::Decimal, -12), "-12");
    assert_eq!(counter(T::Decimal, i32::MAX), "2147483647");
    assert_eq!(counter(T::Decimal, i32::MIN), "-2147483648");
    // `pad: 2 "0"`: the negative sign counts towards the width.
    assert_eq!(counter(T::DecimalLeadingZero, 0), "00");
    assert_eq!(counter(T::DecimalLeadingZero, 3), "03");
    assert_eq!(counter(T::DecimalLeadingZero, 10), "10");
    assert_eq!(counter(T::DecimalLeadingZero, -3), "-3");
    assert_eq!(counter(T::DecimalLeadingZero, -30), "-30");
    assert_eq!(counter(T::DecimalLeadingZero, 1234), "1234");
}

#[test]
fn alphabetic_styles_are_bijective_base_26_and_fall_back_below_one() {
    for (v, s) in [(1, "a"), (2, "b"), (26, "z"), (27, "aa"), (52, "az"), (53, "ba"), (702, "zz"), (703, "aaa")] {
        assert_eq!(counter(T::LowerAlpha, v), s, "{v}");
        assert_eq!(counter(T::UpperAlpha, v), s.to_ascii_uppercase(), "{v}");
    }
    assert_eq!(counter(T::LowerAlpha, i32::MAX), "fxshrxw");
    assert_eq!(counter(T::LowerAlpha, 0), "0");
    assert_eq!(counter(T::UpperAlpha, -4), "-4");
}

#[test]
fn roman_styles_cover_subtractive_forms_and_fall_back_outside_1_to_3999() {
    for (v, s) in [
        (1, "i"),
        (4, "iv"),
        (9, "ix"),
        (14, "xiv"),
        (40, "xl"),
        (90, "xc"),
        (400, "cd"),
        (1994, "mcmxciv"),
        (2026, "mmxxvi"),
        (3999, "mmmcmxcix"),
    ] {
        assert_eq!(counter(T::LowerRoman, v), s, "{v}");
        assert_eq!(counter(T::UpperRoman, v), s.to_ascii_uppercase(), "{v}");
    }
    assert_eq!(counter(T::LowerRoman, 0), "0");
    assert_eq!(counter(T::UpperRoman, -1), "-1");
    assert_eq!(counter(T::UpperRoman, 4000), "4000");
}

#[test]
fn bullets_ignore_the_value_and_none_counts_in_decimal() {
    for v in [i32::MIN, -1, 0, 1, 99] {
        assert_eq!(counter(T::Disc, v), "•");
        assert_eq!(counter(T::Circle, v), "◦");
        assert_eq!(counter(T::Square, v), "▪\u{FE0E}");
    }
    assert_eq!(counter(T::None, 5), "5");
}

#[test]
fn default_markers_append_the_css_suffix() {
    assert_eq!(marker(T::Decimal, "", 3), "3. ");
    assert_eq!(marker(T::LowerRoman, "", 4), "iv. ");
    assert_eq!(marker(T::UpperAlpha, "", 28), "AB. ");
    assert_eq!(marker(T::Disc, "", 3), "• ");
    assert_eq!(marker(T::Square, "", 3), "▪\u{FE0E} ");
    assert_eq!(marker(T::None, "", 3), "");
    assert!(!T::None.has_marker(""));
    assert!(T::None.has_marker("→ "));
    assert!(T::Disc.has_marker(""));
}

#[test]
fn templates_replace_every_placeholder_and_keep_the_rest_literal() {
    assert_eq!(marker(T::Decimal, "Step {n}: ", 2), "Step 2: ");
    assert_eq!(marker(T::UpperRoman, "§{n}", 12), "§XII");
    assert_eq!(marker(T::None, "({n})", 7), "(7)");
    assert_eq!(marker(T::Disc, "{n}{n}", 1), "••");
    assert_eq!(marker(T::Decimal, "→ ", 9), "→ ");
    assert_eq!(marker(T::Decimal, "{n", 9), "{n");
    assert_eq!(marker(T::Decimal, "{{n}}", 9), "{9}");
    assert_eq!(
        marker_parts("a{n}b{n}").collect::<Vec<_>>(),
        [MarkerPart::Text("a"), MarkerPart::Counter, MarkerPart::Text("b"), MarkerPart::Counter]
    );
    assert_eq!(marker_parts("{n}").collect::<Vec<_>>(), [MarkerPart::Counter]);
    assert_eq!(marker_parts("").count(), 0);
}

#[test]
fn item_values_follow_ol_start_and_reversed() {
    assert_eq!(list_item_value(None, false, 0, 3), 1);
    assert_eq!(list_item_value(None, false, 2, 3), 3);
    assert_eq!(list_item_value(Some(10), false, 2, 3), 12);
    assert_eq!(list_item_value(Some(-2), false, 3, 5), 1);
    assert_eq!(list_item_value(None, true, 0, 3), 3);
    assert_eq!(list_item_value(None, true, 2, 3), 1);
    assert_eq!(list_item_value(Some(1), true, 3, 4), -2);
    assert_eq!(list_item_value(Some(i32::MAX), false, 5, 6), i32::MAX);
    assert_eq!(list_item_value(Some(i32::MIN), true, 5, 6), i32::MIN);
    assert_eq!(list_item_value(None, true, 0, u32::MAX), i32::MAX);
    assert_eq!(list_item_value(None, false, u32::MAX, u32::MAX), i32::MAX);
}

#[test]
fn css_names_round_trip() {
    for &t in T::ALL {
        assert_eq!(T::parse(t.css_name()), Some(t));
        assert_eq!(T::parse(&t.css_name().to_ascii_uppercase()), Some(t));
    }
    assert_eq!(T::parse("lower-latin"), Some(T::LowerAlpha));
    assert_eq!(T::parse(" upper-latin "), Some(T::UpperAlpha));
    assert_eq!(T::parse("georgian"), None);
}

#[test]
fn writing_markers_into_a_warm_buffer_allocates_nothing() {
    let mut out = Vec::with_capacity(256);
    let ((), allocs) = count_allocs(|| {
        for &t in T::ALL {
            for v in [-5, 0, 1, 27, 1994, 4000, i32::MAX] {
                out.clear();
                t.write_marker("", v, &mut out);
                out.clear();
                t.write_marker("Step {n}: ", v, &mut out);
            }
        }
        std::hint::black_box(list_item_value(Some(3), true, 7, 9));
    });
    assert_eq!(allocs, 0);
}
