use super::*;
use nativeview_store::{ChangeSet, NodeId, NodeStore};

nativeview_test_support::install_counting_allocator!();

fn fmt(start: i64, target: i64, mode: DateTextMode, fallback: &str, now: i64) -> String {
    let mut s = String::new();
    DateText::format_into(start, target, mode, fallback, now, &mut s);
    s
}

fn fmt_nat(target: i64, now: i64, tz: &str, loc: &str) -> String {
    let mut s = String::new();
    DateText::format_into_with_options(
        0, target, DateTextMode::Relative, RelativeTimestampStyle::Natural, tz, loc, "", now, &mut s,
    );
    s
}

#[test]
fn date_text_mode_discriminants_and_labels() {
    assert_eq!(DateTextMode::Timer as u8, 0);
    assert_eq!(DateTextMode::BoundedCountdown as u8, 1);
    assert_eq!(DateTextMode::Relative as u8, 2);
    assert_eq!(DateTextMode::Time as u8, 3);
    assert_eq!(DateTextMode::Date as u8, 4);
    assert_eq!(DateTextMode::Offset as u8, 5);
    assert_eq!(DateTextMode::BoundedCountdown.as_str(), "bounded-countdown");
    assert_eq!(RelativeTimestampStyle::Compact as u8, 0);
    assert_eq!(RelativeTimestampStyle::Natural as u8, 1);
    assert_eq!(RelativeTimestampStyle::Natural.as_str(), "natural");
}

#[test]
fn formatter_covers_bounded_countdown_timer_relative_offset_time_date_and_fallback() {
    assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 900), "1:35");
    assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 1030), "1:05");
    assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 1095), "0:00");
    assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 2000), "0:00");
    assert_eq!(fmt(0, 0, DateTextMode::BoundedCountdown, "Done", 2000), "Done");

    assert_eq!(fmt(1000, 0, DateTextMode::Timer, "--", 4665), "1:01:05");
    assert_eq!(fmt(0, 1060, DateTextMode::Timer, "--", 1000), "1:00");
    assert_eq!(fmt(0, 1060, DateTextMode::Timer, "--", 1075), "0:15");
    assert_eq!(fmt(0, 0, DateTextMode::Timer, "Idle", 1000), "Idle");

    assert_eq!(fmt(0, 1045, DateTextMode::Relative, "", 1000), "45s");
    assert_eq!(fmt(0, 1300, DateTextMode::Relative, "", 1000), "5m");
    assert_eq!(fmt(0, 9100, DateTextMode::Relative, "", 1000), "2h 15m");
    assert_eq!(fmt(0, 1000 + 3 * 86_400, DateTextMode::Relative, "", 1000), "3d");
    assert_eq!(fmt(0, 1000, DateTextMode::Offset, "", 1000), "now");
    assert_eq!(fmt(0, 1300, DateTextMode::Offset, "", 1000), "+5m");
    assert_eq!(fmt(0, 700, DateTextMode::Offset, "", 1000), "-5m");

    assert_eq!(fmt(0, 1_709_215_509, DateTextMode::Time, "", 0), "14:05");
    assert_eq!(fmt(0, 1_709_215_509, DateTextMode::Date, "", 0), "2024-02-29");
    let mut iso = String::new();
    write_iso8601_utc(1_709_215_509, &mut iso);
    assert_eq!(iso, "2024-02-29T14:05:09Z");
    iso.clear();
    write_iso8601_utc(-1, &mut iso);
    assert_eq!(iso, "1969-12-31T23:59:59Z");
}

#[test]
fn timezone_aware_time_date_natural_relative_dst_days_and_localized_tooltips() {
    // 2024-02-29T23:30:00Z = 1_709_249_400 -> 2024-03-01 00:30 in Europe/Berlin (+01:00).
    let mut out = String::new();
    DateText::format_into_with_options(
        0, 1_709_249_400, DateTextMode::Date, RelativeTimestampStyle::Compact, "Europe/Berlin", "en-US", "", 0, &mut out,
    );
    assert_eq!(out, "2024-03-01");
    out.clear();
    DateText::format_into_with_options(
        0, 1_709_249_400, DateTextMode::Time, RelativeTimestampStyle::Compact, "Europe/Berlin", "en-US", "", 0, &mut out,
    );
    assert_eq!(out, "00:30");

    // Canonical progression: <60s just now, minutes, same-day hours, yesterday/tomorrow (local day), Mar 3, Mar 3, 2025.
    // 2026-06-15T12:30:00Z = 1_781_526_600 (14:30 CEST in Europe/Berlin).
    let now = 1_781_526_600;
    assert_eq!(fmt_nat(now, now, "Europe/Berlin", "en-US"), "just now");
    assert_eq!(fmt_nat(now - 45, now, "Europe/Berlin", "en-US"), "just now");
    assert_eq!(fmt_nat(now, now, "Europe/Berlin", "de-DE"), "gerade eben");
    assert_eq!(fmt_nat(now, now, "Europe/Berlin", "ar-EG"), "الآن");
    assert_eq!(fmt_nat(now - 240, now, "Europe/Berlin", "en-US"), "4m ago");
    assert_eq!(fmt_nat(now + 300, now, "Europe/Berlin", "en-US"), "in 5m");
    assert_eq!(fmt_nat(now - 2 * 3_600, now, "Europe/Berlin", "en-US"), "2h ago");
    assert_eq!(fmt_nat(now - 3 * 3_600, now, "Europe/Berlin", "de-DE"), "vor 3 Std.");
    assert_eq!(fmt_nat(now - 120, now, "Europe/Berlin", "ar-EG"), "منذ دقيقتين");
    assert_eq!(fmt_nat(now - 18 * 3_600, now, "Europe/Berlin", "en-US"), "yesterday");
    assert_eq!(fmt_nat(now + 18 * 3_600, now, "Europe/Berlin", "en-US"), "tomorrow");
    assert_eq!(fmt_nat(now - 18 * 3_600, now, "Europe/Berlin", "de-DE"), "gestern");
    assert_eq!(fmt_nat(now - 90 * 86_400, now, "Europe/Berlin", "en-US"), "Mar 17");
    assert_eq!(fmt_nat(now - 400 * 86_400, now, "Europe/Berlin", "en-US"), "May 11, 2025");
    assert_eq!(fmt_nat(now - 400 * 86_400, now, "Europe/Berlin", "ja-JP"), "2025年5月11日");

    // 23-hour spring-forward DST day in Europe/Berlin (2026-03-29):
    // 2026-03-29 23:30 CEST (21:30Z) minus 23h = 2026-03-28 23:30 CET (22:30Z) -> yesterday!
    let dst_now = crate::tz::epoch_from_utc_ymd_hms_i128(2026, 3, 29, 21, 30, 0) as i64;
    let dst_yest = dst_now - 23 * 3_600;
    assert_eq!(fmt_nat(dst_yest, dst_now, "Europe/Berlin", "en-US"), "yesterday");

    // Sydney DST ends at 03:00 AEDT (16:00Z on 2026-04-04), NOT 02:00 AEDT!
    let syd_before = crate::tz::epoch_from_utc_ymd_hms_i128(2026, 4, 4, 15, 30, 0) as i64; // 02:30 AEDT (+11)
    let syd_after = crate::tz::epoch_from_utc_ymd_hms_i128(2026, 4, 4, 16, 30, 0) as i64; // 02:30 AEST (+10)
    assert_eq!(resolve_time_zone_offset("Australia/Sydney", syd_before).offset_seconds, 39_600);
    assert_eq!(resolve_time_zone_offset("Australia/Sydney", syd_after).offset_seconds, 36_000);

    // TZif POSIX footer evaluates future DST properly in 2050 (beyond 2038!).
    let summer_2050 = crate::tz::epoch_from_utc_ymd_hms_i128(2050, 7, 1, 12, 0, 0) as i64;
    let winter_2050 = crate::tz::epoch_from_utc_ymd_hms_i128(2050, 1, 15, 12, 0, 0) as i64;
    assert_eq!(resolve_time_zone_offset("Europe/Berlin", summer_2050).offset_seconds, 7_200);
    assert_eq!(resolve_time_zone_offset("Europe/Berlin", winter_2050).offset_seconds, 3_600);

    // Localized hover tooltips show exact local + UTC time.
    // region: natural_relative_example
    let mut buf = StackTextBuf::new();
    let sample_now = 1_781_526_600; // 2026-06-15T12:30:00Z
    DateText::format_into_with_options(
        0,
        sample_now - 240,
        DateTextMode::Relative,
        RelativeTimestampStyle::Natural,
        "Europe/Berlin",
        "en-US",
        "",
        sample_now,
        &mut buf,
    );
    assert_eq!(buf.as_str(), "4m ago");

    buf.clear();
    DateText::format_tooltip_into(sample_now, "Europe/Berlin", "en-US", &mut buf);
    assert_eq!(buf.as_str(), "Jun 15, 2026, 14:30:00 CEST (2026-06-15 12:30:00 UTC)");
    // endregion: natural_relative_example

    let mut tip = StackTextBuf::new();
    DateText::format_tooltip_into(now, "Europe/Berlin", "de-DE", &mut tip);
    assert_eq!(tip.as_str(), "15. Juni 2026, 14:30:00 CEST (2026-06-15 12:30:00 UTC)");
    tip.clear();
    DateText::format_tooltip_into(now, "UTC", "en-US", &mut tip);
    assert_eq!(tip.as_str(), "Jun 15, 2026, 12:30:00 UTC");

    // Non-ASCII offset strings never panic.
    assert_eq!(parse_fixed_offset("+1€"), None);
    assert_eq!(parse_fixed_offset("++1:30"), None);
    assert_eq!(parse_fixed_offset("+05:30").map(|o| o.offset_seconds), Some(19_800));
}

#[test]
fn date_text_table_roundtrip_and_zero_alloc_buffer_reuse() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    let authored = DateTextValue {
        start_epoch_s: 1_700_000_000,
        target_epoch_s: 1_700_000_125,
        mode: DateTextMode::BoundedCountdown,
        relative_style: RelativeTimestampStyle::Compact,
        fallback: "0:00".to_owned(),
        time_zone: String::new(),
        locale: String::new(),
    };
    authored.write(&mut tx, n);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let row = store.try_row::<DateText>(n).expect("date_text row");
    assert_eq!(row.start_epoch_s(), 1_700_000_000);
    assert_eq!(row.target_epoch_s(), 1_700_000_125);
    assert_eq!(row.mode(), DateTextMode::BoundedCountdown);
    assert_eq!(row.relative_style(), RelativeTimestampStyle::Compact);
    assert_eq!(row.fallback(), "0:00");
    assert_eq!(row.datetime_epoch_s(), Some(1_700_000_125));

    let mut buf = String::with_capacity(64);
    let (_, allocs_row) = nativeview_test_support::count_allocs(|| {
        buf.clear();
        row.format_at(1_700_000_060, &mut buf);
        buf.clear();
        authored.format_at(1_700_000_200, &mut buf);
    });
    assert_eq!(allocs_row, 0, "format_into / format_at buffer reuse must be 0-alloc");
    assert_eq!(buf, "0:00");

    let mut stack = StackTextBuf::new();
    let (resolved, allocs_stack) = nativeview_test_support::count_allocs(|| {
        row.resolve_str(1_700_000_060, &mut stack).len()
    });
    assert_eq!(allocs_stack, 0);
    assert_eq!(resolved, "1:05".len());
    assert_eq!(stack.as_str(), "1:05");

    // Warm TZif cache once, then assert cached IANA date/natural/tooltip/scheduling are ALL 0-alloc!
    let _ = resolve_time_zone_offset("Europe/Berlin", 1_781_526_600);
    let (_, nat_allocs) = nativeview_test_support::count_allocs(|| {
        stack.clear();
        DateText::format_into_with_options(
            0, 1_781_526_300, DateTextMode::Relative, RelativeTimestampStyle::Natural,
            "Europe/Berlin", "de-DE", "", 1_781_526_600, &mut stack,
        );
        stack.clear();
        DateText::format_into_with_options(
            0, 1_781_526_600 - 90 * 86_400, DateTextMode::Relative, RelativeTimestampStyle::Natural,
            "Europe/Berlin", "en-US", "", 1_781_526_600, &mut stack,
        );
        stack.clear();
        DateText::format_tooltip_into(1_781_526_555, "Europe/Berlin", "de-DE", &mut stack);
        let _ = next_date_text_change_ms_with_options(
            0, 1_781_526_300, DateTextMode::Relative, RelativeTimestampStyle::Natural,
            "Europe/Berlin", true, 1_781_526_600_000,
        );
    });
    assert_eq!(nat_allocs, 0, "Warm IANA natural relative, tooltip, and boundary scheduling must be 0-alloc");
}

#[test]
fn handles_i64_extremes_negative_years_dst_zones_and_untruncated_long_fallback() {
    let mut iso = StackTextBuf::new();
    write_iso8601_utc(-62_167_219_200, &mut iso);
    assert_eq!(iso.as_str(), "0000-01-01T00:00:00Z");
    iso.clear();
    write_iso8601_utc(-62_167_219_201, &mut iso);
    assert_eq!(iso.as_str(), "-0001-12-31T23:59:59Z");
    assert_eq!(fmt(0, -62_167_219_201, DateTextMode::Date, "", 0), "-0001-12-31");

    // Extreme i64::MIN / i64::MAX must never panic or overflow even on DST zones!
    for epoch in [i64::MIN, i64::MAX] {
        for tz_id in ["UTC", "Europe/Berlin", "America/New_York", "Australia/Sydney", "Australia/Lord_Howe"] {
            let (year, month, day, hour, minute, second, _) = zoned_components(epoch, tz_id);
            assert!((1..=12).contains(&month));
            assert!((1..=31).contains(&day));
            assert!(hour < 24 && minute < 60 && second < 60);
            if epoch == i64::MIN { assert!(year < 0); } else { assert!(year > 0); }
        }
        iso.clear();
        write_iso8601_utc(epoch, &mut iso);
        assert!(iso.as_str().ends_with('Z'), "{}", iso.as_str());
    }
    assert!(!fmt(i64::MIN, i64::MAX, DateTextMode::Timer, "", 0).is_empty());
    assert!(!fmt(i64::MIN, i64::MAX, DateTextMode::BoundedCountdown, "", i64::MIN).is_empty());
    assert_eq!(fmt(i64::MIN, i64::MAX, DateTextMode::BoundedCountdown, "", i64::MAX), "0:00");
    assert!(fmt(0, i64::MAX, DateTextMode::Offset, "", i64::MIN).starts_with('+'));
    assert!(fmt(0, i64::MIN, DateTextMode::Offset, "", i64::MAX).starts_with('-'));
    assert!(!fmt(0, i64::MAX, DateTextMode::Relative, "", i64::MIN).is_empty());

    let long_fb = "A".repeat(140) + "_TAIL_MARKER";
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.edit::<DateText>(n)
        .mode(DateTextMode::Timer)
        .fallback(&long_fb);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    let row = store.try_row::<DateText>(n).expect("row");
    assert!(!row.is_time_varying());
    let mut stack = StackTextBuf::new();
    let (len, allocs) = nativeview_test_support::count_allocs(|| {
        let s = row.resolve_str(1000, &mut stack);
        assert_eq!(s, long_fb);
        s.len()
    });
    assert_eq!(len, long_fb.len());
    assert_eq!(allocs, 0);
}
