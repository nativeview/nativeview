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
