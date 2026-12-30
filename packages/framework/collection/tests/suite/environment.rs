//! Days in time zones.

use nativeview_collection::Environment;
use nativeview_i18n::{TimeZoneId, ZonedDateTime};

#[test]
fn the_day_of_a_time_is_the_one_on_the_calendar_there() {
    for zone in ["UTC", "Europe/Berlin", "America/New_York", "Asia/Kolkata", "Pacific/Kiritimati", "+05:45"] {
        let time_zone = TimeZoneId::parse(zone).unwrap();
        let environment = Environment { time_zone: time_zone.clone(), ..Environment::default() };
        // Every 47 minutes of three years, and before 1970.
        for step in -2_000..34_000 {
            let seconds = step * 47 * 60;
            let there = ZonedDateTime::from_epoch_seconds(seconds, time_zone.clone()).unwrap();
            let day = there.date().days_since_unix_epoch();
            assert_eq!(environment.day_of(seconds * 1_000), day, "{zone} {seconds}");
            assert_eq!(environment.day_of(seconds * 1_000 + 999), day, "{zone} {seconds}");
        }
    }
}

/// Clocks change in spring and autumn, and an island can leave out a whole day.
#[test]
fn the_next_day_begins_when_the_calendar_says_so() {
    const HOUR: i64 = 3_600_000;
    let day_of = |zone: &str, ms: i64| {
        let environment = Environment { now_ms: ms, time_zone: TimeZoneId::parse(zone).unwrap(), ..Environment::default() };
        (environment.next_day_ms(), environment)
    };
    for (zone, start, hours) in [
        // 2026-03-29 and 2026-10-25 in Berlin.
        ("Europe/Berlin", 1_774_738_800_000, 23),
        ("Europe/Berlin", 1_792_879_200_000, 25),
        ("UTC", 1_774_742_400_000, 24),
        ("Asia/Kolkata", 1_774_722_600_000, 24),
    ] {
        let end = start + hours * HOUR;
        for now in [start, start + 5 * HOUR, end - 1] {
            assert_eq!(day_of(zone, now).0, end, "{zone} {now}");
        }
        assert!(day_of(zone, end).0 > end, "{zone}");
    }
    for zone in ["Pacific/Apia", "America/Sao_Paulo", "Asia/Gaza"] {
        // Every 5 hours of two years.
        for step in 0..3_500 {
            let now = 1_293_840_000_000 + step * 5 * HOUR;
            let (next, here) = day_of(zone, now);
            assert!(next > now && next - now <= 25 * HOUR, "{zone} {now}");
            assert!(here.day_of(next) > here.today() && here.day_of(next - 1) == here.today(), "{zone} {now}");
        }
    }
}
