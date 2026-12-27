//! Integration tests for localized parsing (`parse_number`, `parse_currency`, `parse_date`),
//! ~170 ISO-4217 currencies & `format_currency_minor`, compact notation, date/time ranges,
//! custom skeletons, localized `DurationFormat`, collation, `Accept-Language` negotiation,
//! and ergonomic pluralized labels (`format_plural`).

use std::cmp::Ordering;

#[cfg(feature = "builtin-fallback")]
use nativeview_i18n::{BuiltinI18nBackend, CaseFirst, I18nBackend};
use nativeview_i18n::{
    CalendarDate, CalendarTime, CollationOptions, CollationSensitivity, CompactDisplay, DateStyle,
    DurationParts, DurationStyle, LocaleId, NumberFormatOptions, PluralForms, TimeStyle,
    TimeZoneId, ZonedDateTime, compare_localized, currency_info, currency_minor_units,
    format_compact_currency, format_compact_number, format_currency_minor_code, format_date_range,
    format_date_time_skeleton, format_duration, format_plural, format_plural_f64,
    format_time_range, list_currencies, negotiate_accept_language, parse_accept_language,
    parse_currency, parse_date, parse_number, sort_localized,
};

fn loc(tag: &str) -> LocaleId {
    LocaleId::parse(tag).expect("valid locale")
}

#[test]
fn localized_number_currency_and_date_parsing_covers_edges() {
    let us = loc("en-US");
    let de = loc("de-DE");
    let fr = loc("fr-FR");
    let ch = loc("de-CH");
    let ar = loc("ar-EG-u-nu-arab");

    // Numbers: grouping, decimal, accounting parens, unicode minus, Arabic digits, scientific.
    assert_eq!(parse_number(&us, "1,234,567.89").unwrap(), 1_234_567.89);
    assert_eq!(parse_number(&us, "(1,234.50)").unwrap(), -1_234.50);
    assert_eq!(parse_number(&us, "\u{2212}42.5").unwrap(), -42.5);
    assert_eq!(parse_number(&de, "1.234.567,89").unwrap(), 1_234_567.89);
    assert_eq!(parse_number(&fr, "1\u{202F}234,56").unwrap(), 1_234.56);
    assert_eq!(parse_number(&ch, "1'234.56").unwrap(), 1_234.56);
    assert_eq!(parse_number(&ar, "\u{200F}١٬٢٣٤٫٥٦").unwrap(), 1_234.56);
    assert_eq!(parse_number(&de, "1,5E3").unwrap(), 1_500.0);
    assert!(parse_number(&us, "").is_err());
    assert!(parse_number(&us, "1,,234").is_err());
    assert!(parse_number(&us, "12.34.56").is_err());
    // Grouping width validation: reject malformed group sizes, accept Indian 3+2 grouping.
    assert!(parse_number(&us, "1,23").is_err(), "en-US rejects 2-digit group");
    assert!(parse_number(&de, "1.23").is_err(), "de-DE rejects 2-digit group");
    assert_eq!(parse_number(&loc("en-IN"), "1,23,456.78").unwrap(), 123_456.78);
    assert!(parse_number(&loc("en-IN"), "123,456").is_err(), "en-IN rejects 3-digit leading group");
    assert!(parse_number(&loc("en-IN"), "123,45,678").is_err(), "en-IN rejects 3-digit leading group when secondary groups exist");
    assert!(parse_currency(&us, "$--1.00").is_err(), "duplicate sign must be rejected");
    assert!(parse_number(&us, "(+123)").is_err(), "conflicting accounting sign must be rejected");

    // Currencies: symbols, ISO codes, 0-decimal JPY, 3-decimal KWD, negative forms, exact i64 minor units.
    let usd = parse_currency(&us, "-$1,234.50").unwrap();
    assert_eq!(usd.amount, -1_234.50);
    assert_eq!(usd.currency_code.as_deref(), Some("USD"));
    assert_eq!(usd.minor_units, Some(-123_450));

    // Exact integer minor units preserve >2^53 precision without f64 loss.
    let big_jpy = parse_currency(&loc("ja-JP"), "JPY 9007199254740993").unwrap();
    assert_eq!(big_jpy.minor_units, Some(9_007_199_254_740_993));
    assert!(parse_currency(&loc("ja-JP"), "JPY 1.5").is_err(), "sub-minor JPY rejected");
    assert!(parse_currency(&loc("ja-JP"), "JPY 9223372036854775808").is_err(), "i64 overflow rejected");

    // Regional currency symbol disambiguation.
    assert_eq!(parse_currency(&loc("en-CA"), "$10.00").unwrap().currency_code.as_deref(), Some("CAD"));
    assert_eq!(parse_currency(&loc("en-AU"), "$10.00").unwrap().currency_code.as_deref(), Some("AUD"));
    assert_eq!(parse_currency(&loc("ko-KR"), "₩5,000").unwrap().currency_code.as_deref(), Some("KRW"));

    let eur = parse_currency(&de, "1.299,50\u{a0}€").unwrap();
    assert_eq!(eur.amount, 1_299.50);
    assert_eq!(eur.currency_code.as_deref(), Some("EUR"));
    assert_eq!(eur.minor_units, Some(129_950));

    let jpy = parse_currency(&loc("ja-JP"), "¥1,500").unwrap();
    assert_eq!(jpy.amount, 1_500.0);
    assert_eq!(jpy.currency_code.as_deref(), Some("JPY"));
    assert_eq!(jpy.minor_units, Some(1_500));

    let kwd = parse_currency(&us, "KWD 12.345").unwrap();
    assert_eq!(kwd.amount, 12.345);
    assert_eq!(kwd.currency_code.as_deref(), Some("KWD"));
    assert_eq!(kwd.minor_units, Some(12_345));

    let acct = parse_currency(&us, "($99.95)").unwrap();
    assert_eq!(acct.amount, -99.95);
    assert_eq!(acct.minor_units, Some(-9_995));
    assert!(parse_currency(&us, "not money").is_err());

    // Dates: ISO, MDY vs DMY vs YMD, named months, Arabic digits, leap day validation.
    let leap = CalendarDate::new(2024, 2, 29).unwrap();
    assert_eq!(parse_date(&us, "2024-02-29").unwrap(), leap);
    assert_eq!(parse_date(&us, "2/29/2024").unwrap(), leap);
    assert_eq!(parse_date(&de, "29.02.2024").unwrap(), leap);
    assert_eq!(parse_date(&loc("en-GB"), "29/02/2024").unwrap(), leap);
    assert_eq!(parse_date(&loc("ja-JP"), "2026年3月15日").unwrap(), CalendarDate::new(2026, 3, 15).unwrap());
    #[cfg(feature = "builtin-fallback")]
    {
        assert_eq!(parse_date(&us, "Feb 29, 2024").unwrap(), leap);
        assert_eq!(parse_date(&de, "15. März 2026").unwrap(), CalendarDate::new(2026, 3, 15).unwrap());
        assert_eq!(parse_date(&fr, "15 janvier 2026").unwrap(), CalendarDate::new(2026, 1, 15).unwrap());
        assert_eq!(parse_date(&loc("ar-EG"), "١٥ مارس ٢٠٢٦").unwrap(), CalendarDate::new(2026, 3, 15).unwrap());
    }
    assert!(parse_date(&us, "2025-02-29").is_err(), "non-leap year Feb 29 must fail");
    assert!(parse_date(&us, "2024--02-29").is_err(), "empty date segment must fail");
    assert!(parse_date(&us, "Feb 29 2024 garbage").is_err(), "trailing tokens must fail");
    assert!(parse_date(&us, "Feb March 29 2024").is_err(), "duplicate month must fail");
    assert!(parse_date(&us, "garbage").is_err());
}

#[test]
fn full_iso_currencies_minor_units_compact_ranges_skeletons_and_durations() {
    let us = loc("en-US");
    #[cfg(feature = "builtin-fallback")]
    let de = loc("de-DE");
    let ja = loc("ja-JP");

    // Full ~170 ISO-4217 currencies + format_currency_minor on I18nBackend.
    assert!(list_currencies().len() >= 165);
    assert_eq!(currency_minor_units("JPY"), 0);
    assert_eq!(currency_minor_units("KWD"), 3);
    assert_eq!(currency_minor_units("CLF"), 4);
    assert_eq!(currency_info("ILS").map(|c| c.symbol), Some("₪"));
    #[cfg(feature = "builtin-fallback")]
    {
        assert_eq!(format_currency_minor_code(&us, 129_950, "USD"), "$1,299.50");
        assert_eq!(format_currency_minor_code(&ja, 1_500, "JPY"), "¥1,500");
        assert_eq!(format_currency_minor_code(&us, 12_345, "KWD"), "KWD\u{a0}12.345");
        assert_eq!(BuiltinI18nBackend.format_currency_minor(&de, -50_025, "EUR"), "-500,25\u{a0}€");
    }
    #[cfg(not(feature = "builtin-fallback"))]
    {
        assert!(format_currency_minor_code(&us, 129_950, "USD").contains("1299.50"));
        assert!(format_currency_minor_code(&ja, 1_500, "JPY").contains("1500"));
        assert!(format_currency_minor_code(&us, 12_345, "KWD").contains("12.345"));
    }

    // Compact notation (`€54.2K`, `1.2M`, `1.2 million`, `de` `Tsd.`).
    #[cfg(feature = "builtin-fallback")]
    {
        assert_eq!(format_compact_number(&us, 1_200_000.0, CompactDisplay::Short), "1.2M");
        assert_eq!(format_compact_number(&us, 1_200_000.0, CompactDisplay::Long), "1.2 million");
        assert_eq!(format_compact_currency(&us, 54_200.0, "EUR", CompactDisplay::Short), "€54.2K");
        assert_eq!(format_compact_currency(&de, 54_200.0, "EUR", CompactDisplay::Short), "54,2\u{a0}Tsd.\u{a0}€");
        assert_eq!(format_compact_number(&ja, 54_200.0, CompactDisplay::Short), "5.4万");
    }
    #[cfg(not(feature = "builtin-fallback"))]
    {
        assert!(!format_compact_number(&us, 1_200_000.0, CompactDisplay::Short).is_empty());
        assert!(!format_compact_currency(&us, 54_200.0, "EUR", CompactDisplay::Short).is_empty());
    }

    // Date & time ranges.
    let d1 = CalendarDate::new(2026, 3, 15).unwrap();
    #[cfg(feature = "builtin-fallback")]
    let d2 = CalendarDate::new(2026, 3, 20).unwrap();
    let d3 = CalendarDate::new(2027, 1, 2).unwrap();
    #[cfg(feature = "builtin-fallback")]
    {
        assert_eq!(format_date_range(&us, d1, d2, DateStyle::Medium), "Mar 15 – 20, 2026");
        assert_eq!(format_date_range(&de, d1, d2, DateStyle::Medium), "15.–20. März 2026");
    }
    assert!(format_date_range(&us, d1, d3, DateStyle::Medium).contains("2027"));
    let t1 = CalendarTime::new(14, 30, 0).unwrap();
    let t2 = CalendarTime::new(16, 15, 0).unwrap();
    #[cfg(feature = "builtin-fallback")]
    {
        assert_eq!(format_time_range(&us, t1, t2, TimeStyle::Short), "2:30 – 4:15 PM");
        assert_eq!(format_time_range(&de, t1, t2, TimeStyle::Short), "14:30–16:15");
    }
    #[cfg(not(feature = "builtin-fallback"))]
    {
        assert!(format_time_range(&us, t1, t2, TimeStyle::Short).contains('–'));
    }

    // Custom UTS #35 skeletons.
    let zdt = ZonedDateTime::from_local_compatible(d1, t1, TimeZoneId::parse("Europe/Berlin").unwrap()).unwrap();
    let skel_us = format_date_time_skeleton(&us, &zdt, "EEE, MMM d");
    #[cfg(feature = "builtin-fallback")]
    {
        assert!(skel_us.contains("Sun") && skel_us.contains("Mar") && skel_us.contains("15"), "{skel_us}");
        let skel_de = BuiltinI18nBackend.format_date_time_skeleton(&de, &zdt, "yMMMdHmz");
        assert!(
            skel_de.contains("15.") && skel_de.contains("2026") && skel_de.contains("14:30"),
            "{skel_de}"
        );
    }
    #[cfg(not(feature = "builtin-fallback"))]
    {
        assert!(skel_us.contains("15"), "{skel_us}");
    }

    // Localized DurationFormat across all 4 styles.
    let dur = DurationParts::new().with_hours(2).with_minutes(15);
    #[cfg(feature = "builtin-fallback")]
    {
        assert_eq!(format_duration(&us, dur, DurationStyle::Long), "2 hours, 15 minutes");
        assert_eq!(format_duration(&us, dur, DurationStyle::Short), "2 hrs, 15 mins");
        assert_eq!(format_duration(&us, dur, DurationStyle::Narrow), "2h 15m");
        assert_eq!(format_duration(&us, dur, DurationStyle::Digital), "2:15:00");
        assert_eq!(format_duration(&de, dur, DurationStyle::Long), "2 Stunden, 15 Minuten");
        assert_eq!(format_duration(&ja, dur, DurationStyle::Long), "2時間, 15分");
    }
    #[cfg(not(feature = "builtin-fallback"))]
    {
        assert_eq!(format_duration(&us, dur, DurationStyle::Digital), "2:15:00");
    }
}

#[test]
fn collation_accept_language_and_pluralized_labels() {
    let us = loc("en-US");
    let sv = loc("sv-SE");
    let pl = loc("pl-PL");
    let ar = loc("ar-EG");

    // Locale-aware collation: Swedish `å`/`ä`/`ö` sort AFTER `z`; numeric `"item2" < "item10"`; base sensitivity.
    assert_eq!(
        compare_localized(&sv, "z", "å", CollationOptions::default()),
        Ordering::Less
    );
    let mut items = vec!["item10", "item2", "item1"];
    sort_localized(&us, &mut items, CollationOptions::default().with_numeric(true));
    assert_eq!(items, vec!["item1", "item2", "item10"]);
    assert_eq!(
        compare_localized(
            &us,
            "café",
            "CAFE",
            CollationOptions::default().with_sensitivity(CollationSensitivity::Base)
        ),
        Ordering::Equal
    );
    #[cfg(feature = "builtin-fallback")]
    {
        assert_eq!(
            BuiltinI18nBackend.compare_localized(
                &us,
                "A",
                "a",
                CollationOptions::default().with_case_first(CaseFirst::Upper)
            ),
            Ordering::Less
        );

        // Strict total-order antisymmetry & transitivity across numeric + non-numeric + NFD + Turkish + Polish.
        let samples = [
            "", "0", "1", "2", "10", "a", "A", "b", "item1", "item2", "item10", "2a", "a2",
            "café", "cafe\u{0301}", "CAFE", "z", "å", "ä", "ö", "I", "ı", "i", "İ", "ł", "ż",
        ];
        for opts in [
            CollationOptions::default(),
            CollationOptions::default().with_numeric(true),
            CollationOptions::default()
                .with_numeric(true)
                .with_sensitivity(CollationSensitivity::Base),
        ] {
            for &x in &samples {
                assert_eq!(BuiltinI18nBackend.compare_localized(&us, x, x, opts), Ordering::Equal);
                for &y in &samples {
                    let xy = BuiltinI18nBackend.compare_localized(&us, x, y, opts);
                    let yx = BuiltinI18nBackend.compare_localized(&us, y, x, opts);
                    assert_eq!(xy, yx.reverse(), "antisymmetry failed for {x:?} vs {y:?} ({opts:?})");
                }
            }
            let mut sorted = samples.to_vec();
            sorted.sort_by(|a, b| BuiltinI18nBackend.compare_localized(&us, a, b, opts));
            for w in sorted.windows(2) {
                assert_ne!(
                    BuiltinI18nBackend.compare_localized(&us, w[0], w[1], opts),
                    Ordering::Greater,
                    "transitivity failed on {:?} vs {:?}",
                    w[0],
                    w[1]
                );
            }
        }
        // NFD == NFC equivalence and Turkish dotted/dotless ordering.
        assert_eq!(
            BuiltinI18nBackend.compare_localized(&us, "café", "cafe\u{0301}", CollationOptions::default()),
            Ordering::Equal
        );
        let tr = loc("tr-TR");
        assert_eq!(
            BuiltinI18nBackend.compare_localized(
                &tr,
                "I",
                "ı",
                CollationOptions::default().with_sensitivity(CollationSensitivity::Base)
            ),
            Ordering::Equal
        );
        assert_eq!(
            BuiltinI18nBackend.compare_localized(
                &tr,
                "İ",
                "i",
                CollationOptions::default().with_sensitivity(CollationSensitivity::Base)
            ),
            Ordering::Equal
        );
        assert_eq!(
            BuiltinI18nBackend.compare_localized(&tr, "ı", "i", CollationOptions::default()),
            Ordering::Less
        );
        // Turkish NFD recomposition for `ğ` and `ş`.
        assert_eq!(
            BuiltinI18nBackend.compare_localized(&tr, "ğ", "g\u{0306}", CollationOptions::default()),
            Ordering::Equal
        );
        assert_eq!(
            BuiltinI18nBackend.compare_localized(&tr, "ş", "s\u{0327}", CollationOptions::default()),
            Ordering::Equal
        );
    }

    // Accept-Language header parsing & negotiation (quality weights, q=0 exclusion, wildcard, malformed).
    let parsed = parse_accept_language("fr-CH, fr;q=0.9, en;q=0.8, de;q=0.7, *;q=0.5");
    assert_eq!(parsed.len(), 5);
    assert_eq!(parsed[0].locale.as_ref().map(LocaleId::canonical_tag).as_deref(), Some("fr-CH"));
    assert!(parsed[4].is_wildcard());

    let available = vec![loc("en-US"), loc("de-DE"), loc("fr-FR")];
    assert_eq!(
        negotiate_accept_language("es-ES;q=0.9, de-AT;q=0.8, en;q=0.5", &available)
            .map(LocaleId::canonical_tag)
            .as_deref(),
        Some("de-DE")
    );
    // q=0 explicitly excludes `en-US`, so `*` picks `de-DE`.
    assert_eq!(
        negotiate_accept_language("en-US;q=0, *;q=0.5", &available)
            .map(LocaleId::canonical_tag)
            .as_deref(),
        Some("de-DE")
    );
    // More specific positive tag `en-US` overrides broader `en;q=0`, and exact match beats fallback at equal q.
    assert_eq!(
        negotiate_accept_language("en-US, en;q=0", &available)
            .map(LocaleId::canonical_tag)
            .as_deref(),
        Some("en-US")
    );
    // `en-US, en;q=0` must NOT accept `en-GB` (unrelated region excluded by `en;q=0`).
    assert_eq!(
        negotiate_accept_language("en-US, en;q=0", &[loc("en-GB"), loc("fr-FR")]),
        None
    );
    assert_eq!(
        negotiate_accept_language("en-GB;q=0.8, de-DE;q=0.8", &available)
            .map(LocaleId::canonical_tag)
            .as_deref(),
        Some("de-DE")
    );
    // Malformed headers never panic and skip invalid items safely.
    assert_eq!(
        negotiate_accept_language("!!!, ;;;, bad;q=NaN, en;q=2.0, fr;q=0.7", &available)
            .map(LocaleId::canonical_tag)
            .as_deref(),
        Some("fr-FR")
    );
    assert_eq!(negotiate_accept_language("", &available), None);

    // Ergonomic pluralized labels across English, Polish, and Arabic CLDR plural rules.
    let en_files = PluralForms::en("file", "files").with_zero("No files");
    assert_eq!(format_plural(&us, 0, en_files), "No files");
    assert_eq!(format_plural(&us, 1, en_files), "1 file");
    assert_eq!(format_plural(&us, 2, en_files), "2 files");
    #[cfg(feature = "builtin-fallback")]
    assert_eq!(format_plural(&us, 1_234, en_files), "1,234 files");
    #[cfg(not(feature = "builtin-fallback"))]
    assert!(format_plural(&us, 1_234, en_files).ends_with(" files"));
    // Displayed/rounded plural selection & exact-zero / non-finite / Arabic-digit handling.
    let round_int = NumberFormatOptions::default().with_fraction_digits(Some(0), Some(0));
    assert_eq!(format_plural_f64(&us, 1.2, round_int, en_files), "1 file");
    assert_eq!(format_plural_f64(&us, 0.0, NumberFormatOptions::default(), en_files), "No files");
    assert_eq!(format_plural_f64(&us, 0.2, round_int, en_files), "No files");
    assert!(format_plural_f64(&us, f64::NAN, NumberFormatOptions::default(), en_files).ends_with("files"));
    let en_arab = loc("en-US-u-nu-arab");
    assert!(
        format_plural_f64(&en_arab, 1.2, round_int, en_files).ends_with(" file"),
        "Arabic-Indic rounded 1 must select singular 'file'"
    );

    #[cfg(feature = "builtin-fallback")]
    {
        let pl_files = PluralForms::other("plików")
            .with_one("plik")
            .with_few("pliki")
            .with_many("plików");
        assert_eq!(format_plural(&pl, 1, pl_files), "1 plik");
        assert_eq!(format_plural(&pl, 3, pl_files), "3 pliki");
        assert_eq!(format_plural(&pl, 5, pl_files), "5 plików");

        let ar_files = PluralForms::other("ملف")
            .with_zero("لا توجد ملفات")
            .with_one("ملف واحد")
            .with_two("ملفان")
            .with_few("ملفات")
            .with_many("ملفًا");
        assert_eq!(format_plural(&ar, 0, ar_files), "لا توجد ملفات");
        let ar_two = format_plural(&ar, 2, ar_files);
        assert!(ar_two == "2 ملفان" || ar_two == "٢ ملفان", "unexpected ar dual: {ar_two}");
        let ar_five = format_plural(&ar, 5, ar_files);
        assert!(ar_five == "5 ملفات" || ar_five == "٥ ملفات", "unexpected ar few: {ar_five}");
        assert_eq!(format_plural(&loc("ar-EG-u-nu-latn"), 2, ar_files), "2 ملفان");
    }
    #[cfg(not(feature = "builtin-fallback"))]
    let _ = (pl, ar);
}
