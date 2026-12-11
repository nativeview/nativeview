//! Real `wasm32` runtime tests for [`NativeI18nBackend`]'s browser/V8 `Intl.*` bridge.
//!
//! Run with:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner cargo test -p nativeview-i18n --target wasm32-unknown-unknown --test wasm_intl`
//! and with `--no-default-features` to verify zero-CLDR pure-`Intl.*` execution.

#![cfg(all(target_arch = "wasm32", feature = "web-dom"))]

use nativeview_i18n::{
    CalendarDate, CalendarTime, Currency, DateStyle, I18nBackend, LocaleId, MeasurementSystem,
    NativeI18nBackend, NumberFormatOptions, NumberStyle, PluralCategory, PluralKind,
    PluralOperands, RelativeUnit, RoundingMode, TimeStyle, Weekday, first_day_of_week,
    format_currency, format_date, format_decimal, format_integer, format_message, format_number,
    format_relative_time, format_time, locale_metadata,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn loc(tag: &str) -> LocaleId {
    LocaleId::parse(tag).expect("valid test locale")
}

#[wasm_bindgen_test]
fn intl_plural_cardinal_and_ordinal_across_locales() {
    let backend = NativeI18nBackend;
    let en = loc("en-US");
    let pl = loc("pl-PL");
    let ar = loc("ar-EG");

    assert_eq!(
        backend.plural_category(&en, PluralKind::Cardinal, PluralOperands::from_int(1)),
        PluralCategory::One
    );
    assert_eq!(
        backend.plural_category(&en, PluralKind::Cardinal, PluralOperands::from_int(2)),
        PluralCategory::Other
    );
    // Negative zero must normalize cleanly to 0 (`Other` in English, `Zero` in Arabic).
    assert_eq!(
        backend.plural_category(
            &en,
            PluralKind::Cardinal,
            PluralOperands::from_f64(-0.0).expect("finite")
        ),
        PluralCategory::Other
    );
    assert_eq!(
        backend.plural_category(
            &ar,
            PluralKind::Cardinal,
            PluralOperands::from_f64(-0.0).expect("finite")
        ),
        PluralCategory::Zero
    );
    assert_eq!(
        backend.plural_category(&ar, PluralKind::Cardinal, PluralOperands::from_int(2)),
        PluralCategory::Two
    );
    assert_eq!(
        backend.plural_category(&pl, PluralKind::Cardinal, PluralOperands::from_int(3)),
        PluralCategory::Few
    );
    assert_eq!(
        backend.plural_category(&pl, PluralKind::Cardinal, PluralOperands::from_int(5)),
        PluralCategory::Many
    );

    // Ordinals in English: 1st (one), 2nd (two), 3rd (few), 4th (other), 21st (one).
    assert_eq!(
        backend.plural_category(&en, PluralKind::Ordinal, PluralOperands::from_int(1)),
        PluralCategory::One
    );
    assert_eq!(
        backend.plural_category(&en, PluralKind::Ordinal, PluralOperands::from_int(2)),
        PluralCategory::Two
    );
    assert_eq!(
        backend.plural_category(&en, PluralKind::Ordinal, PluralOperands::from_int(3)),
        PluralCategory::Few
    );
    assert_eq!(
        backend.plural_category(&en, PluralKind::Ordinal, PluralOperands::from_int(4)),
        PluralCategory::Other
    );
    assert_eq!(
        backend.plural_category(&en, PluralKind::Ordinal, PluralOperands::from_int(21)),
        PluralCategory::One
    );

    // Fractional operand `v = 1`: "1.0" is `Other` in English cardinal.
    assert_eq!(
        backend.plural_category(
            &en,
            PluralKind::Cardinal,
            PluralOperands::from_f64_with_precision(1.0, 1).expect("finite")
        ),
        PluralCategory::Other
    );
}

#[wasm_bindgen_test]
fn intl_number_integer_and_currency_formatting() {
    let en = loc("en-US");
    let de = loc("de-DE");
    let ja = loc("ja-JP");

    assert_eq!(format_integer(&en, 1_234_567), "1,234,567");
    assert_eq!(format_integer(&de, 1_234_567), "1.234.567");
    // Full 64-bit integer precision beyond f64's 53-bit significand (via BigInt).
    assert_eq!(
        format_integer(&en, 9_007_199_254_740_993),
        "9,007,199,254,740,993"
    );
    assert_eq!(
        format_integer(&en, -9_007_199_254_740_993),
        "-9,007,199,254,740,993"
    );

    assert_eq!(format_decimal(&en, 1234.5), "1,234.5");
    assert_eq!(format_decimal(&de, 1234.5), "1.234,5");
    // -0.0 must not format as "-0".
    assert_eq!(format_decimal(&en, -0.0), "0");

    let pct = format_number(
        &en,
        0.425,
        NumberFormatOptions {
            style: NumberStyle::Percent,
            min_fraction_digits: Some(1),
            max_fraction_digits: Some(1),
            rounding_mode: RoundingMode::HalfAwayFromZero,
            ..NumberFormatOptions::default()
        },
    );
    assert_eq!(pct, "42.5%");

    let half_even = format_number(
        &en,
        2.5,
        NumberFormatOptions {
            min_fraction_digits: Some(0),
            max_fraction_digits: Some(0),
            rounding_mode: RoundingMode::HalfEven,
            ..NumberFormatOptions::default()
        },
    );
    assert_eq!(half_even, "2");

    let floor_v = format_number(
        &en,
        2.9,
        NumberFormatOptions {
            min_fraction_digits: Some(0),
            max_fraction_digits: Some(0),
            rounding_mode: RoundingMode::Floor,
            ..NumberFormatOptions::default()
        },
    );
    assert_eq!(floor_v, "2");

    let usd = format_currency(&en, 12.34, Currency::Usd);
    assert!(usd.contains('$') && usd.contains("12.34"), "got {usd}");
    let jpy = format_currency(&ja, 1200.0, Currency::Jpy);
    assert!(jpy.contains("1,200"), "got {jpy}");
    let zero_eur = format_currency(&en, -0.0, Currency::Eur);
    assert!(!zero_eur.starts_with('-'), "negative zero currency: {zero_eur}");
}

#[wasm_bindgen_test]
fn intl_date_time_relative_and_locale_metadata() {
    let en = loc("en-US");
    let de = loc("de-DE");
    let gb = loc("en-GB");

    let date = CalendarDate::new(2026, 4, 9).expect("valid date");
    let long_en = format_date(&en, date, DateStyle::Long);
    assert!(long_en.contains("April") && long_en.contains("2026"), "got {long_en}");
    let short_de = format_date(&de, date, DateStyle::Short);
    assert!(short_de.contains("09") && short_de.contains("04"), "got {short_de}");

    let time = CalendarTime::new(14, 5, 9).expect("valid time");
    let short_de_time = format_time(&de, time, TimeStyle::Short);
    assert!(short_de_time.contains("14") && short_de_time.contains("05"), "got {short_de_time}");
    let med_en_time = format_time(&en, time, TimeStyle::Medium);
    assert!(med_en_time.contains("05") && med_en_time.contains("09"), "got {med_en_time}");

    let rel_past = format_relative_time(&en, -3, RelativeUnit::Day);
    assert!(rel_past.contains("3") && rel_past.contains("day"), "got {rel_past}");
    let rel_future = format_relative_time(&de, 2, RelativeUnit::Hour);
    assert!(rel_future.contains("2"), "got {rel_future}");

    assert_eq!(first_day_of_week(&en), Weekday::Sunday);
    assert_eq!(first_day_of_week(&de), Weekday::Monday);
    assert_eq!(first_day_of_week(&gb), Weekday::Monday);

    let meta_us = locale_metadata(&en);
    assert_eq!(meta_us.decimal_separator, ".");
    assert_eq!(meta_us.grouping_separator, ",");
    assert_eq!(meta_us.currency_code.as_deref(), Some("USD"));
    assert_eq!(meta_us.currency_symbol.as_deref(), Some("$"));
    assert_eq!(meta_us.measurement_system, MeasurementSystem::Us);

    let meta_de = locale_metadata(&de);
    assert_eq!(meta_de.decimal_separator, ",");
    assert_eq!(meta_de.grouping_separator, ".");
    assert_eq!(meta_de.currency_code.as_deref(), Some("EUR"));
    assert_eq!(meta_de.measurement_system, MeasurementSystem::Metric);
}

#[wasm_bindgen_test]
fn intl_message_format_and_cache_eviction_stress() {
    let en = loc("en-US");
    let formatted = format_message(
        &en,
        "{count, plural, one {# item} other {# items}}",
        &[("count", 5i64.into())],
    )
    .expect("valid message");
    assert_eq!(formatted, "5 items");

    // Stress the 64-entry bounded FIFO `_cache` with > 80 distinct option keys so eviction runs.
    for min_f in 0u32..=20 {
        for grouping in [false, true] {
            for style in [NumberStyle::Decimal, NumberStyle::Percent] {
                let s = format_number(
                    &en,
                    1234.5,
                    NumberFormatOptions {
                        use_grouping: grouping,
                        min_fraction_digits: Some(min_f),
                        max_fraction_digits: Some(min_f),
                        style,
                        ..NumberFormatOptions::default()
                    },
                );
                assert!(!s.is_empty());
            }
        }
    }
}
