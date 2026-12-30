//! What a view depends on besides the records: [`Environment`].

use nativeview_i18n::{
    CalendarDate, CalendarTime, Disambiguation, LocaleId, TimeZoneId, Weekday, ZonedDateTime, days_in_month,
};
use nativeview_query::EntityId;

use crate::column::MAX_DAYS;
use crate::near::Around;

const SECONDS_PER_DAY: i64 = 86_400;

/// The time, the place and the person a view is shown for.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    /// Milliseconds since 1970-01-01 UTC.
    pub now_ms: i64,
    /// Decides which day a point in time belongs to.
    pub time_zone: TimeZoneId,
    /// Decides the order of texts.
    pub locale: LocaleId,
    /// First day of a week.
    pub week_start: Weekday,
    /// Who is looking, if they are signed in.
    pub me: Option<EntityId>,
}

impl Default for Environment {
    /// 1970-01-01 UTC, American English, weeks from Monday, nobody signed in.
    fn default() -> Self {
        Self {
            now_ms: 0,
            time_zone: TimeZoneId::utc(),
            locale: LocaleId::default(),
            week_start: Weekday::Monday,
            me: None,
        }
    }
}

impl Environment {
    /// Today in days since 1970-01-01.
    #[must_use]
    pub fn today(&self) -> i64 {
        self.day_of(self.now_ms)
    }

    /// When the next day begins, in milliseconds since 1970-01-01 UTC. That can be 23 or 25 hours after this one did.
    #[must_use]
    pub fn next_day_ms(&self) -> i64 {
        let today = self.today();
        // Clocks can skip a whole day, but no two after each other.
        let next = (1..=2).find_map(|days| self.start_of_day(today.saturating_add(days)));
        next.unwrap_or_else(|| self.now_ms.saturating_add(SECONDS_PER_DAY * 1_000))
    }

    /// The day a point in time belongs to, in days since 1970-01-01.
    #[must_use]
    pub fn day_of(&self, ms: i64) -> i64 {
        self.local_seconds(ms).div_euclid(SECONDS_PER_DAY)
    }

    /// The day a point in time belongs to, and the time clocks show then, in milliseconds since midnight.
    pub(crate) fn day_and_time(&self, ms: i64) -> (i64, i64) {
        let seconds = self.local_seconds(ms);
        let time = seconds.rem_euclid(SECONDS_PER_DAY) * 1_000 + ms.rem_euclid(1_000);
        (seconds.div_euclid(SECONDS_PER_DAY), time)
    }

    fn local_seconds(&self, ms: i64) -> i64 {
        let seconds = ms.div_euclid(1_000);
        seconds.saturating_add(i64::from(self.time_zone.offset_seconds_at_epoch(seconds)))
    }

    /// The same time of day on another day, `None` if clocks skip the whole of it.
    pub(crate) fn move_to_day(&self, ms: i64, day: i64) -> Option<i64> {
        self.at(day, self.day_and_time(ms).1)
    }

    /// When a day begins, `None` if clocks skip the whole of it.
    pub(crate) fn start_of_day(&self, day: i64) -> Option<i64> {
        self.at(day, 0)
    }

    /// Milliseconds since the epoch at which clocks show this day, and this time in milliseconds since midnight.
    ///
    /// A time that a change of the clocks skips moves on by as much as the clocks do, or back if that is another day.
    pub(crate) fn at(&self, day: i64, time_of_day: i64) -> Option<i64> {
        if day.unsigned_abs() > MAX_DAYS as u64 {
            return None;
        }
        let (seconds, ms) = (time_of_day / 1_000, time_of_day % 1_000);
        let time = CalendarTime {
            hour: (seconds / 3_600) as u8,
            minute: (seconds / 60 % 60) as u8,
            second: (seconds % 60) as u8,
        };
        let at = |rule| ZonedDateTime::from_local(date(day), time, self.time_zone.clone(), rule);
        [Disambiguation::Compatible, Disambiguation::Earlier]
            .into_iter()
            .filter_map(|rule| Some(at(rule).ok()?.epoch_seconds() * 1_000 + ms))
            .find(|ms| self.day_of(*ms) == day)
    }
}

/// A span of the calendar that dates are grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    Day,
    Week,
    Month,
    Quarter,
    Year,
    /// Spans that are known by how many days from today they begin, and not by a day.
    Around(Around),
}

impl Span {
    /// First day of the span that `day` lies in.
    pub(crate) fn start(self, day: i64, week_start: Weekday) -> i64 {
        let first_of = |year, month| to_day(year, month, 1);
        match self {
            Self::Day => day,
            Self::Week => day - days_into_week(day, week_start),
            Self::Month => {
                let date = date(day);
                first_of(date.year, date.month)
            }
            Self::Quarter => {
                let date = date(day);
                first_of(date.year, (date.month - 1) / 3 * 3 + 1)
            }
            Self::Year => first_of(date(day).year, 1),
            Self::Around(around) => around.start(day),
        }
    }

    /// Whether a span begins there.
    pub(crate) fn is_start(self, start: i64, week_start: Weekday) -> bool {
        let day = match self {
            Self::Around(around) => around.today + start,
            _ => start,
        };
        self.start(day, week_start) == start
    }

    /// The day at the same place in the span that starts at `start`, or its first day if there is none yet. A 31st
    /// becomes the last day of a shorter month. `None` if the span is `the next 30 days` or another that does not say
    /// which day.
    pub(crate) fn move_to(self, day: Option<i64>, start: i64, week_start: Weekday) -> Option<i64> {
        if let Self::Around(around) = self {
            return around.only_day(start);
        }
        let Some(day) = day else {
            return Some(start);
        };
        Some(match self {
            Self::Day | Self::Around(_) => start,
            Self::Week => start + days_into_week(day, week_start),
            Self::Month | Self::Quarter | Self::Year => {
                let (date, target) = (date(day), date(start));
                let into = date.month - date_month_of(self.start(day, week_start));
                let month = target.month + into;
                to_day(target.year, month, date.day.min(days_in_month(target.year, month)))
            }
        })
    }
}

fn days_into_week(day: i64, week_start: Weekday) -> i64 {
    // 1970-01-01 was a Thursday.
    (day + 4 - week_start as i64).rem_euclid(7)
}

fn date_month_of(day: i64) -> u8 {
    date(day).month
}

fn date(day: i64) -> CalendarDate {
    const EPOCH: CalendarDate = CalendarDate {
        year: 1970,
        month: 1,
        day: 1,
    };
    // Columns only take in days that have a date.
    CalendarDate::from_days_since_unix_epoch(day).unwrap_or(EPOCH)
}

fn to_day(year: i32, month: u8, day: u8) -> i64 {
    CalendarDate { year, month, day }.days_since_unix_epoch()
}
