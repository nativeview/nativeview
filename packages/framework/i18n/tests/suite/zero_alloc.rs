//! Zero-allocation heap-guard suite for `nativeview-i18n` hot paths.
//!
//! Installs the shared `nativeview_test_support` counting allocator, probes that it counts this thread's
//! `Box`/`Vec` allocations and none of a sibling thread's, then enforces strict zero-allocation
//! invariants on:
//! - BCP-47 locale parsing (simple tags and `-u-` Unicode extensions)
//! - Locale ancestry matching (`parent`, `best_match`)
//! - CLDR v45+ cardinal/ordinal plural selection
//! - `MessageCatalog` fallback lookup (`lookup` and `lookup_with_trace` hits)
//! - Pre-parsed ICU `MessagePattern::format_into` into a reusable buffer
//! - Warm cached `NativeI18nBackend` (`CoreFoundation` on Apple) & `BuiltinI18nBackend` formatting

use std::hint::black_box;

use nativeview_i18n::{
    BuiltinI18nBackend, CalendarDate, CalendarTime, CollationOptions, DateStyle, I18nBackend,
    LocaleId, MessageCatalog, NativeI18nBackend, NumberFormatOptions, PluralCategory, PluralKind,
    PluralOperands, TimeStyle, Weekday, parse_message, parse_number, plural_category,
    plural_category_for_int,
};

use nativeview_test_support::count_allocs;

#[test]
fn counting_alloc_positive_probe_and_thread_isolation() {
    let (boxed, box_allocs) = count_allocs(|| black_box(Box::new([42u8; 64])));
    drop(boxed);
    assert!(
        box_allocs >= 1,
        "positive probe failed: Box allocation must increment CountingAlloc (got {box_allocs})"
    );

    let (vec_val, vec_allocs) = count_allocs(|| black_box(vec![7u8; 128]));
    drop(vec_val);
    assert!(
        vec_allocs >= 1,
        "positive probe failed: Vec allocation must increment CountingAlloc (got {vec_allocs})"
    );

    nativeview_test_support::assert_counts_only_this_thread();
}

#[test]
fn bcp47_locale_parsing_and_matching_are_zero_alloc() {
    let available = vec![
        LocaleId::parse("en-US").unwrap(),
        LocaleId::parse("zh-Hans").unwrap(),
        LocaleId::parse("de-DE").unwrap(),
    ];

    let ((en, zh, ext, matched), allocs) = count_allocs(|| {
        let en = LocaleId::parse(black_box("en-us")).unwrap();
        let zh = LocaleId::parse(black_box("ZH_hans_cn")).unwrap();
        let ext =
            LocaleId::parse(black_box("ja-JP-u-ca-japanese-fw-mon-hc-h23-nu-latn")).unwrap();
        let matched = zh.best_match(black_box(&available)).is_some();
        let _parent = ext.parent();
        (en, zh, ext, matched)
    });

    assert_eq!(en.region(), Some("US"));
    assert_eq!(zh.script(), Some("Hans"));
    assert_eq!(ext.calendar(), Some("japanese"));
    assert!(matched);
    assert_eq!(
        allocs, 0,
        "BCP-47 parse (with/without -u- extensions), parent(), and best_match() must do 0 heap allocs, did {allocs}"
    );
}

#[test]
fn cldr_plural_selection_and_catalog_lookup_are_zero_alloc() {
    let en = LocaleId::parse("en-US").unwrap();
    let ar = LocaleId::parse("ar-EG").unwrap();
    let pl = LocaleId::parse("pl-PL").unwrap();
    let zh_cn = LocaleId::parse("zh-Hans-CN-u-fw-mon").unwrap();

    let mut catalog = MessageCatalog::new(LocaleId::parse("en").unwrap());
    catalog
        .insert_bundle(
            LocaleId::parse("en").unwrap(),
            [
                ("greeting", "Hello, {name}!"),
                ("items", "{count, plural, one {# item} other {# items}}"),
            ],
        )
        .unwrap();
    catalog
        .insert(LocaleId::parse("zh-Hans").unwrap(), "greeting", "你好，{name}！")
        .unwrap();

    // Warm thread-local native ICU plural-rules caches before measuring steady-state zero-alloc.
    let _ = plural_category_for_int(&en, PluralKind::Cardinal, 1);
    let _ = plural_category_for_int(&ar, PluralKind::Cardinal, 15);
    let _ = plural_category(&pl, PluralKind::Cardinal, PluralOperands::from_int(3));
    let _ = plural_category_for_int(&en, PluralKind::Ordinal, 23);

    let ((cats, hit_a, hit_b), allocs) = count_allocs(|| {
        let c1 = plural_category_for_int(black_box(&en), PluralKind::Cardinal, 1);
        let c2 = plural_category_for_int(black_box(&ar), PluralKind::Cardinal, 15);
        let c3 = plural_category(
            black_box(&pl),
            PluralKind::Cardinal,
            PluralOperands::from_int(3),
        );
        let c4 = plural_category_for_int(black_box(&en), PluralKind::Ordinal, 23);
        let hit_a = catalog.lookup(black_box(&zh_cn), "greeting").map(|(_, t)| t);
        let hit_b = catalog
            .lookup_with_trace(black_box(&zh_cn), "items")
            .ok()
            .map(|(_, t)| t);
        ((c1, c2, c3, c4), hit_a, hit_b)
    });

    assert_eq!(
        cats,
        (
            PluralCategory::One,
            PluralCategory::Many,
            PluralCategory::Few,
            PluralCategory::Few
        )
    );
    assert_eq!(hit_a, Some("你好，{name}！"));
    assert_eq!(hit_b, Some("{count, plural, one {# item} other {# items}}"));
    assert_eq!(
        allocs, 0,
        "CLDR plural selection and MessageCatalog::lookup must perform 0 heap allocs, did {allocs}"
    );
}

#[test]
fn message_format_into_and_warm_cached_formatting_are_zero_alloc() {
    let en = LocaleId::parse("en-US").unwrap();
    let de = LocaleId::parse("de-DE").unwrap();
    let ja_ext = LocaleId::parse("ja-JP-u-ca-japanese").unwrap();
    let de_hc = LocaleId::parse("de-DE-u-hc-h12").unwrap();
    let date = CalendarDate::new(2026, 3, 5).unwrap();
    let time = CalendarTime::new(14, 30, 5).unwrap();
    let opts = NumberFormatOptions::default();

    let pat = parse_message("Hello {name}: {count, plural, one {# file} other {# files}}").unwrap();
    let mut out = String::with_capacity(128);

    // Warm up thread-local native caches once before measuring steady-state allocations.
    for _ in 0..2 {
        out.clear();
        pat.format_into_with_backend(
            &BuiltinI18nBackend,
            &en,
            &[("name", "Ada".into()), ("count", 1234.into())],
            &mut out,
        )
        .unwrap();
        out.clear();
        pat.format_into(
            &en,
            &[("name", "Ada".into()), ("count", 1234.into())],
            &mut out,
        )
        .unwrap();
        out.clear();
        NativeI18nBackend.format_integer_into(&de, 987_654, &mut out);
        out.clear();
        NativeI18nBackend.format_number_into(&en, 1234.56, opts, &mut out);
        out.clear();
        NativeI18nBackend.format_currency_into(&en, 49.99, "USD", &mut out);
        out.clear();
        NativeI18nBackend.format_date_into(&ja_ext, date, DateStyle::Long, &mut out);
        out.clear();
        NativeI18nBackend.format_time_into(&de_hc, time, TimeStyle::Short, &mut out);
        let _ = NativeI18nBackend.first_day_of_week(&en);
    }

    // Builtin `format_into` with plural + `#` integer formatting -> 0 heap allocs.
    let ((), builtin_allocs) = count_allocs(|| {
        out.clear();
        pat.format_into_with_backend(
            &BuiltinI18nBackend,
            black_box(&en),
            black_box(&[("name", "Ada".into()), ("count", 1234.into())]),
            &mut out,
        )
        .unwrap();
    });
    assert_eq!(out, "Hello Ada: 1,234 files");
    assert_eq!(
        builtin_allocs, 0,
        "Builtin MessagePattern::format_into must perform 0 heap allocs, did {builtin_allocs}"
    );

    // Unconditional zero-alloc checks on ALL platforms (`pat.format_into` with `Int`,
    // `format_integer_into`, `first_day_of_week` including `-u-fw-*` short-circuit).
    let en_fw = LocaleId::parse("en-US-u-fw-mon").unwrap();
    let ((first_dow, override_dow), uncond_allocs) = count_allocs(|| {
        out.clear();
        pat.format_into(
            black_box(&en),
            black_box(&[("name", "Ada".into()), ("count", 1234.into())]),
            &mut out,
        )
        .unwrap();
        out.clear();
        NativeI18nBackend.format_integer_into(black_box(&de), 987_654, &mut out);
        let d1 = NativeI18nBackend.first_day_of_week(black_box(&en));
        let d2 = NativeI18nBackend.first_day_of_week(black_box(&en_fw));
        (d1, d2)
    });
    assert_eq!(first_dow, Weekday::Sunday);
    assert_eq!(override_dow, Weekday::Monday);
    assert_eq!(
        uncond_allocs, 0,
        "NativeI18nBackend message Int format_into, format_integer_into, and first_day_of_week must perform 0 Rust heap allocs on all platforms, did {uncond_allocs}"
    );

    // Builtin `format_number_into` (Decimal with rounding/grouping, Percent, Scientific) -> 0 heap allocs on ALL platforms.
    let dec_opts = NumberFormatOptions {
        use_grouping: true,
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(2),
        ..NumberFormatOptions::default()
    };
    let pct_opts = NumberFormatOptions {
        style: nativeview_i18n::NumberStyle::Percent,
        min_fraction_digits: Some(1),
        max_fraction_digits: Some(1),
        ..NumberFormatOptions::default()
    };
    let sci_opts = NumberFormatOptions {
        style: nativeview_i18n::NumberStyle::Scientific,
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(2),
        ..NumberFormatOptions::default()
    };
    let ((), builtin_num_allocs) = count_allocs(|| {
        out.clear();
        BuiltinI18nBackend.format_number_into(black_box(&en), 123_456.789, dec_opts, &mut out);
        assert_eq!(out, "123,456.79");
        out.clear();
        BuiltinI18nBackend.format_number_into(black_box(&de), 0.125, pct_opts, &mut out);
        assert_eq!(out, "12,5\u{00A0}%");
        out.clear();
        BuiltinI18nBackend.format_number_into(black_box(&en), 9.999, sci_opts, &mut out);
        assert_eq!(out, "1.00E1");
    });
    assert_eq!(
        builtin_num_allocs, 0,
        "BuiltinI18nBackend::format_number_into (decimal/percent/scientific) must perform 0 heap allocs, did {builtin_num_allocs}"
    );

    // Apple-only zero-Rust-heap-alloc checks for warm cached `CFNumberFormatter` /
    // `CFDateFormatter` formatting paths.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        let ((), apple_allocs) = count_allocs(|| {
            out.clear();
            NativeI18nBackend.format_number_into(black_box(&en), 1234.56, opts, &mut out);
            out.clear();
            NativeI18nBackend.format_currency_into(black_box(&en), 49.99, "USD", &mut out);
            out.clear();
            NativeI18nBackend.format_date_into(black_box(&ja_ext), date, DateStyle::Long, &mut out);
            out.clear();
            NativeI18nBackend.format_time_into(black_box(&de_hc), time, TimeStyle::Short, &mut out);
        });
        assert_eq!(
            apple_allocs, 0,
            "Warm cached NativeI18nBackend CoreFoundation formatting must perform 0 Rust heap allocs on Apple, did {apple_allocs}"
        );
    }
}

#[test]
fn ascii_number_parsing_and_fallback_collation_are_zero_alloc() {
    let en = LocaleId::parse("en-US").unwrap();
    let de = LocaleId::parse("de-DE").unwrap();
    let sv = LocaleId::parse("sv-SE").unwrap();
    let opts_num = CollationOptions::default().with_numeric(true);
    let opts_def = CollationOptions::default();

    let ((n1, n2, c1, c2, c3), allocs) = count_allocs(|| {
        let n1 = parse_number(black_box(&en), black_box("1,234,567.89")).unwrap();
        let n2 = parse_number(black_box(&de), black_box("-1.234,50")).unwrap();
        let c1 = BuiltinI18nBackend.compare_localized(
            black_box(&en),
            black_box("item2"),
            black_box("item10"),
            opts_num,
        );
        let c2 = BuiltinI18nBackend.compare_localized(
            black_box(&sv),
            black_box("z"),
            black_box("å"),
            opts_def,
        );
        let c3 = BuiltinI18nBackend.compare_localized(
            black_box(&en),
            black_box("café"),
            black_box("cafe\u{0301}"),
            opts_def,
        );
        (n1, n2, c1, c2, c3)
    });

    assert_eq!(n1, 1_234_567.89);
    assert_eq!(n2, -1_234.50);
    assert_eq!(c1, std::cmp::Ordering::Less);
    assert_eq!(c2, std::cmp::Ordering::Less);
    assert_eq!(c3, std::cmp::Ordering::Equal);
    assert_eq!(
        allocs, 0,
        "ASCII parse_number and BuiltinI18nBackend::compare_localized must perform 0 heap allocs, did {allocs}"
    );

    // Warm TZif cache once, then assert steady-state offset lookup performs 0 Rust heap allocs.
    let berlin = nativeview_i18n::TimeZoneId::parse("Europe/Berlin").unwrap();
    let fixed = nativeview_i18n::TimeZoneId::parse("+05:30").unwrap();
    let _ = berlin.offset_seconds_at_epoch(1_781_526_600);
    let ((off_b, off_f), tz_allocs) = count_allocs(|| {
        let a = berlin.offset_seconds_at_epoch(black_box(1_781_526_600));
        let b = fixed.offset_seconds_at_epoch(black_box(1_781_526_600));
        (a, b)
    });
    assert_eq!(off_b, 7_200);
    assert_eq!(off_f, 19_800);
    assert_eq!(
        tz_allocs, 0,
        "Warm TimeZoneId::offset_seconds_at_epoch must perform 0 Rust heap allocs, did {tz_allocs}"
    );
}
