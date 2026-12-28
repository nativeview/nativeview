//! Comprehensive IANA timezone, DST gap & fold disambiguation, leap-year, negative-epoch,
//! and natural relative timestamp + tooltip tests for `nativeview-i18n`.

#[cfg(feature = "builtin-fallback")]
use nativeview_i18n::{
    BuiltinI18nBackend, I18nBackend, format_natural_relative_timestamp, format_timestamp_tooltip,
};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use nativeview_i18n::system_time_zone;
use nativeview_i18n::{
    CalendarDate, CalendarTime, DateStyle, Disambiguation, I18nError, LocaleId, TimeStyle,
    TimeZoneId, ZonedDateTime, format_zoned_date_time, list_time_zones,
};

fn tz(id: &str) -> TimeZoneId {
    TimeZoneId::parse(id).expect("valid timezone")
}

fn loc(tag: &str) -> LocaleId {
    LocaleId::parse(tag).expect("valid locale")
}

#[test]
fn system_and_list_time_zones_and_validation() {
    let zones = list_time_zones();
    assert!(zones.len() >= 50, "expected >= 50 IANA timezones, got {}", zones.len());
    assert!(zones.iter().any(|z| z == "UTC"));
    assert!(zones.iter().any(|z| z == "Europe/Berlin"));
    assert!(zones.iter().any(|z| z == "America/New_York"));
    assert!(zones.iter().any(|z| z == "Australia/Lord_Howe"));
    // Strictly sorted and deduplicated.
    for w in zones.windows(2) {
        assert!(w[0] < w[1], "time zones not strictly sorted: {} vs {}", w[0], w[1]);
    }

    // On macOS / Linux CI hosts, system_time_zone() resolves cleanly.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    assert!(system_time_zone().is_some(), "macOS CFTimeZoneCopySystem must succeed");

    // Fixed offsets and validation edges.
    assert_eq!(TimeZoneId::parse("Z").unwrap(), TimeZoneId::utc());
    assert_eq!(TimeZoneId::parse("+05:30").unwrap().fixed_offset_seconds(), Some(19_800));
    assert_eq!(TimeZoneId::parse("-04:00").unwrap().fixed_offset_seconds(), Some(-14_400));
    assert!(matches!(TimeZoneId::parse(""), Err(I18nError::InvalidTimeZone { .. })));
    assert!(matches!(TimeZoneId::parse("../etc/passwd"), Err(I18nError::InvalidTimeZone { .. })));
    assert!(matches!(TimeZoneId::parse("Mars/Olympus_Mons"), Err(I18nError::InvalidTimeZone { .. })));
    assert!(matches!(TimeZoneId::parse("+25:00"), Err(I18nError::InvalidTimeZone { .. })));
    // Non-ASCII UTF-8 offset strings must never panic on byte slicing; embedded signs & i32::MIN rejected.
    assert!(matches!(TimeZoneId::parse("+1€"), Err(I18nError::InvalidTimeZone { .. })));
    assert!(matches!(TimeZoneId::parse("++1:30"), Err(I18nError::InvalidTimeZone { .. })));
    assert!(matches!(TimeZoneId::parse("+-1:30"), Err(I18nError::InvalidTimeZone { .. })));
    assert!(matches!(TimeZoneId::parse("zone.tab"), Err(I18nError::InvalidTimeZone { .. })));
    assert!(matches!(
        TimeZoneId::from_offset_seconds(i32::MIN),
        Err(I18nError::InvalidTimeZone { .. })
    ));
}

#[test]
fn dst_spring_forward_gap_and_fall_back_fold_berlin_new_york_and_lord_howe() {
    // 1. Europe/Berlin spring-forward gap: 2026-03-29 02:00 -> 03:00 (02:30 does not exist).
    let berlin = tz("Europe/Berlin");
    let gap_date = CalendarDate::new(2026, 3, 29).unwrap();
    let gap_time = CalendarTime::new(2, 30, 0).unwrap();

    let compat = ZonedDateTime::from_local(gap_date, gap_time, berlin.clone(), Disambiguation::Compatible).unwrap();
    assert_eq!(compat.time(), CalendarTime::new(3, 30, 0).unwrap());
    assert_eq!(compat.offset_seconds(), 7_200);
    assert!(compat.is_dst());

    let earlier = ZonedDateTime::from_local(gap_date, gap_time, berlin.clone(), Disambiguation::Earlier).unwrap();
    assert_eq!(earlier.time(), CalendarTime::new(1, 30, 0).unwrap());
    assert_eq!(earlier.offset_seconds(), 3_600);
    assert!(!earlier.is_dst());

    let later = ZonedDateTime::from_local(gap_date, gap_time, berlin.clone(), Disambiguation::Later).unwrap();
    assert_eq!(later.epoch_seconds(), compat.epoch_seconds());

    assert!(matches!(
        ZonedDateTime::from_local(gap_date, gap_time, berlin.clone(), Disambiguation::Reject),
        Err(I18nError::NonexistentLocalTime {
            before_offset_seconds: 3_600,
            after_offset_seconds: 7_200,
            ..
        })
    ));

    // 2. Europe/Berlin fall-back fold: 2026-10-25 02:30 occurs twice (+02:00 CEST then +01:00 CET).
    let fold_date = CalendarDate::new(2026, 10, 25).unwrap();
    let fold_compat =
        ZonedDateTime::from_local_compatible(fold_date, gap_time, berlin.clone()).unwrap();
    let fold_later =
        ZonedDateTime::from_local(fold_date, gap_time, berlin.clone(), Disambiguation::Later).unwrap();
    assert_eq!(fold_compat.offset_seconds(), 7_200, "compatible picks earlier (CEST)");
    assert!(fold_compat.is_dst());
    assert_eq!(fold_later.offset_seconds(), 3_600, "later picks CET");
    assert!(!fold_later.is_dst());
    assert_eq!(fold_later.epoch_seconds() - fold_compat.epoch_seconds(), 3_600);
    assert!(matches!(
        ZonedDateTime::from_local(fold_date, gap_time, berlin.clone(), Disambiguation::Reject),
        Err(I18nError::AmbiguousLocalTime {
            earlier_offset_seconds: 7_200,
            later_offset_seconds: 3_600,
            ..
        })
    ));

    // 3. America/New_York spring-forward (2026-03-08 02:15) & fall-back (2026-11-01 01:30).
    let ny = tz("America/New_York");
    let ny_gap = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2026, 3, 8).unwrap(),
        CalendarTime::new(2, 15, 0).unwrap(),
        ny.clone(),
    )
    .unwrap();
    assert_eq!(ny_gap.time(), CalendarTime::new(3, 15, 0).unwrap());
    assert_eq!(ny_gap.offset_seconds(), -14_400); // EDT (-04:00)

    let ny_fold_early = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2026, 11, 1).unwrap(),
        CalendarTime::new(1, 30, 0).unwrap(),
        ny.clone(),
    )
    .unwrap();
    let ny_fold_late = ZonedDateTime::from_local(
        CalendarDate::new(2026, 11, 1).unwrap(),
        CalendarTime::new(1, 30, 0).unwrap(),
        ny.clone(),
        Disambiguation::Later,
    )
    .unwrap();
    assert_eq!(ny_fold_early.offset_seconds(), -14_400);
    assert_eq!(ny_fold_late.offset_seconds(), -18_000);
    assert_eq!(ny_fold_late.epoch_seconds() - ny_fold_early.epoch_seconds(), 3_600);

    // 4. Australia/Lord_Howe 30-MINUTE DST shift (Southern Hemisphere: +10:30 <-> +11:00)!
    // Spring-forward: 2026-10-04 02:00 -> 02:30 (02:15 does not exist -> 02:45+11:00).
    let lh = tz("Australia/Lord_Howe");
    let lh_gap = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2026, 10, 4).unwrap(),
        CalendarTime::new(2, 15, 0).unwrap(),
        lh.clone(),
    )
    .unwrap();
    assert_eq!(lh_gap.time(), CalendarTime::new(2, 45, 0).unwrap());
    assert_eq!(lh_gap.offset_seconds(), 39_600); // +11:00
    assert!(lh_gap.is_dst());

    // Fall-back: 2026-04-05 01:45 occurs twice (+11:00 then +10:30, 1800s apart).
    let lh_fold_early = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2026, 4, 5).unwrap(),
        CalendarTime::new(1, 45, 0).unwrap(),
        lh.clone(),
    )
    .unwrap();
    let lh_fold_late = ZonedDateTime::from_local(
        CalendarDate::new(2026, 4, 5).unwrap(),
        CalendarTime::new(1, 45, 0).unwrap(),
        lh.clone(),
        Disambiguation::Later,
    )
    .unwrap();
    assert_eq!(lh_fold_early.offset_seconds(), 39_600);
    assert_eq!(lh_fold_late.offset_seconds(), 37_800);
    assert_eq!(lh_fold_late.epoch_seconds() - lh_fold_early.epoch_seconds(), 1_800);
}

#[test]
fn leap_day_negative_epoch_and_zoned_formatting() {
    // Leap day 2024-02-29T23:30:00Z -> 2024-03-01 00:30:00+01:00 in Europe/Berlin!
    let leap_utc = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2024, 2, 29).unwrap(),
        CalendarTime::new(23, 30, 0).unwrap(),
        TimeZoneId::utc(),
    )
    .unwrap();
    let leap_berlin = leap_utc.with_time_zone(tz("Europe/Berlin")).unwrap();
    assert_eq!(leap_berlin.date(), CalendarDate::new(2024, 3, 1).unwrap());
    assert_eq!(leap_berlin.time(), CalendarTime::new(0, 30, 0).unwrap());
    assert_eq!(leap_berlin.to_rfc3339(), "2024-03-01T00:30:00+01:00");
    assert_eq!(leap_berlin.to_iso8601(), "2024-03-01T00:30:00+01:00[Europe/Berlin]");

    // Pre-1970 negative epoch (`-1` = 1969-12-31T23:59:59Z -> 1970-01-01 08:59:59+09:00 in Asia/Tokyo).
    let neg_tokyo = ZonedDateTime::from_epoch_seconds(-1, tz("Asia/Tokyo")).unwrap();
    assert_eq!(neg_tokyo.date(), CalendarDate::new(1970, 1, 1).unwrap());
    assert_eq!(neg_tokyo.time(), CalendarTime::new(8, 59, 59).unwrap());
    assert_eq!(neg_tokyo.to_utc().date(), CalendarDate::new(1969, 12, 31).unwrap());

    // Timezone-aware formatting on both Native and Builtin backends.
    let de = loc("de-DE");
    let formatted_native = format_zoned_date_time(
        &de,
        &leap_berlin,
        Some(DateStyle::Medium),
        Some(TimeStyle::Short),
        true,
    );
    assert!(formatted_native.contains("00:30") || formatted_native.contains("0:30"), "{formatted_native}");
    #[cfg(feature = "builtin-fallback")]
    {
        let formatted_builtin = BuiltinI18nBackend.format_zoned_date_time(
            &de,
            &leap_berlin,
            Some(DateStyle::Short),
            Some(TimeStyle::Short),
            true,
        );
        assert!(
            formatted_builtin.contains("01.03.2024") && formatted_builtin.contains("00:30"),
            "{formatted_builtin}"
        );
    }
}

#[cfg(feature = "builtin-fallback")]
#[test]
fn natural_relative_timestamps_and_local_utc_tooltip() {
    let en = loc("en-US");
    let de = loc("de-DE");
    let ar = loc("ar-EG");
    let berlin = tz("Europe/Berlin");

    let now = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2026, 6, 15).unwrap(),
        CalendarTime::new(14, 30, 0).unwrap(),
        berlin.clone(),
    )
    .unwrap();
    let now_s = now.epoch_seconds();

    // < 60s -> "just now" (localized)
    assert_eq!(format_natural_relative_timestamp(&en, &now, &now), "just now");
    assert_eq!(format_natural_relative_timestamp(&de, &now, &now), "gerade eben");
    assert_eq!(format_natural_relative_timestamp(&ar, &now, &now), "الآن");

    // < 60s stays "just now"; minutes, same-day hours, and local-day yesterday/tomorrow.
    let past_45s = ZonedDateTime::from_epoch_seconds(now_s - 45, berlin.clone()).unwrap();
    let future_5m = ZonedDateTime::from_epoch_seconds(now_s + 300, berlin.clone()).unwrap();
    let past_3h = ZonedDateTime::from_epoch_seconds(now_s - 3 * 3600, berlin.clone()).unwrap();
    let yest = ZonedDateTime::from_epoch_seconds(now_s - 18 * 3600, berlin.clone()).unwrap();
    assert_eq!(format_natural_relative_timestamp(&en, &past_45s, &now), "just now");
    assert_eq!(format_natural_relative_timestamp(&en, &future_5m, &now), "in 5m");
    assert_eq!(format_natural_relative_timestamp(&en, &past_3h, &now), "3h ago");
    assert_eq!(format_natural_relative_timestamp(&de, &past_3h, &now), "vor 3 Std.");
    assert_eq!(format_natural_relative_timestamp(&en, &yest, &now), "yesterday");
    assert_eq!(format_natural_relative_timestamp(&de, &yest, &now), "gestern");

    // >= 24h same year omits year (`Mar 15` / `15. März`); different year includes year (`Mar 15, 2025`).
    let same_year = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2026, 3, 15).unwrap(),
        CalendarTime::new(10, 0, 0).unwrap(),
        berlin.clone(),
    )
    .unwrap();
    let prev_year = ZonedDateTime::from_local_compatible(
        CalendarDate::new(2025, 3, 15).unwrap(),
        CalendarTime::new(10, 0, 0).unwrap(),
        berlin.clone(),
    )
    .unwrap();
    assert_eq!(format_natural_relative_timestamp(&en, &same_year, &now), "Mar 15");
    assert_eq!(format_natural_relative_timestamp(&en, &prev_year, &now), "Mar 15, 2025");
    assert_eq!(format_natural_relative_timestamp(&de, &same_year, &now), "15. März");
    assert_eq!(format_natural_relative_timestamp(&de, &prev_year, &now), "15. März 2025");

    // Tooltip includes exact local AND exact UTC time.
    let tip = format_timestamp_tooltip(&en, &now);
    assert!(tip.contains("Jun 15, 2026") && tip.contains("2:30:00 PM"), "{tip}");
    assert!(tip.contains("(2026-06-15 12:30:00 UTC)"), "tooltip must include exact UTC: {tip}");
}

#[test]
fn days_since_1970_and_dates_are_each_others_inverse() {
    let date = |year, month, day| CalendarDate::new(year, month, day).unwrap();
    for (days, expected) in [
        (0, date(1970, 1, 1)),
        (-1, date(1969, 12, 31)),
        (19_782, date(2024, 2, 29)),
        (-719_468, date(0, 3, 1)),
    ] {
        assert_eq!(CalendarDate::from_days_since_unix_epoch(days).unwrap(), expected);
    }
    let mut last = CalendarDate::from_days_since_unix_epoch(-800_001).unwrap();
    for days in -800_000..800_000 {
        let date = CalendarDate::from_days_since_unix_epoch(days).unwrap();
        assert!(last < date, "{last} {date}");
        assert_eq!(date.days_since_unix_epoch(), days);
        assert_eq!(CalendarDate::new(date.year, date.month, date.day).unwrap(), date);
        last = date;
    }
    assert!(CalendarDate::from_days_since_unix_epoch(i64::MAX).is_err());
    assert!(CalendarDate::from_days_since_unix_epoch(i64::MIN).is_err());
}
