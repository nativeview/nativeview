//! [`ZonedDateTime`] and [`Disambiguation`] (RFC 5545 / TC39 Temporal `"compatible"`
//! DST gap & fold resolution).

use std::fmt;

use crate::error::I18nError;
use crate::format::{CalendarDate, CalendarTime, Weekday};

use super::{TimeZoneId, civil_from_epoch_i128, format_iso_offset_seconds};

const SECS_PER_DAY: i64 = 86_400;

/// DST gap & fold disambiguation policy for resolving local wall-clock date/times
/// (matching RFC 5545 and TC39 Temporal `disambiguation` semantics).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Disambiguation {
    /// RFC 5545 / TC39 Temporal `"compatible"` (default):
    /// - Fall-back ambiguous fold (repeated hour): picks the **earlier** instant (typically DST).
    /// - Spring-forward nonexistent gap (skipped hour/half-hour): shifts **forward** by the gap duration.
    #[default]
    Compatible = 0,
    /// Picks the **earlier** instant on a fold, and shifts **backward** across a spring-forward gap.
    Earlier = 1,
    /// Picks the **later** instant on a fold, and shifts **forward** across a spring-forward gap.
    Later = 2,
    /// Rejects both ambiguous folds and nonexistent gaps with [`I18nError::AmbiguousLocalTime`]
    /// or [`I18nError::NonexistentLocalTime`].
    Reject = 3,
}

/// Timezone-aware instant paired with its resolved local proleptic Gregorian date,
/// wall-clock time, UTC offset, DST state, and [`TimeZoneId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZonedDateTime {
    epoch_s: i64,
    date: CalendarDate,
    time: CalendarTime,
    time_zone: TimeZoneId,
    offset_seconds: i32,
    is_dst: bool,
    abbreviation: String,
}

impl ZonedDateTime {
    /// Constructs a [`ZonedDateTime`] from Unix `epoch_s` in `time_zone`.
    pub fn from_epoch_seconds(epoch_s: i64, time_zone: TimeZoneId) -> Result<Self, I18nError> {
        let offset = time_zone.offset_at_epoch(epoch_s);
        let local_secs = i128::from(epoch_s) + i128::from(offset.total_seconds);
        let (date, time) = civil_from_epoch_i128(local_secs)?;
        Ok(Self {
            epoch_s,
            date,
            time,
            time_zone,
            offset_seconds: offset.total_seconds,
            is_dst: offset.is_dst,
            abbreviation: offset.abbreviation,
        })
    }

    /// Resolves a local wall-clock `(date, time)` in `time_zone` using `disambiguation`.
    ///
    /// Implements exact RFC 5545 / TC39 Temporal DST gap & fold resolution across arbitrary
    /// transition magnitudes (including 60-minute shifts such as `Europe/Berlin` and
    /// `America/New_York`, and 30-minute shifts such as `Australia/Lord_Howe`).
    pub fn from_local(
        date: CalendarDate,
        time: CalendarTime,
        time_zone: TimeZoneId,
        disambiguation: Disambiguation,
    ) -> Result<Self, I18nError> {
        let wall_s = wall_epoch_seconds(date, time);

        if let Some(fixed) = time_zone.fixed_offset_seconds() {
            let epoch_s = wall_s - i64::from(fixed);
            return Self::from_epoch_seconds(epoch_s, time_zone);
        }

        // Probe strictly before and after the target instant (`±24h` exceeds every IANA offset
        // magnitude `[-12h, +14h]`, guaranteeing `off_before` precedes and `off_after` follows
        // any transition overlapping `wall_s`).
        let off_before = time_zone.offset_seconds_at_epoch(wall_s.saturating_sub(SECS_PER_DAY));
        let off_after = time_zone.offset_seconds_at_epoch(wall_s.saturating_add(SECS_PER_DAY));

        let cand_before = wall_s.saturating_sub(i64::from(off_before));
        let cand_after = wall_s.saturating_sub(i64::from(off_after));

        let before_valid = time_zone.offset_seconds_at_epoch(cand_before) == off_before;
        let after_valid =
            cand_after != cand_before && time_zone.offset_seconds_at_epoch(cand_after) == off_after;

        let resolved_epoch = match (before_valid, after_valid) {
            (true, false) => cand_before,
            (false, true) => cand_after,
            // Fall-back fold (ambiguous wall time occurred twice): `cand_before < cand_after`.
            (true, true) => {
                let (earlier_t, earlier_off, later_t, later_off) = if cand_before <= cand_after {
                    (cand_before, off_before, cand_after, off_after)
                } else {
                    (cand_after, off_after, cand_before, off_before)
                };
                match disambiguation {
                    Disambiguation::Compatible | Disambiguation::Earlier => earlier_t,
                    Disambiguation::Later => later_t,
                    Disambiguation::Reject => {
                        return Err(I18nError::AmbiguousLocalTime {
                            time_zone: time_zone.as_str().to_owned(),
                            earlier_offset_seconds: earlier_off,
                            later_offset_seconds: later_off,
                        });
                    }
                }
            }
            // Spring-forward gap (nonexistent wall time skipped by clock jump `off_after - off_before`).
            (false, false) => match disambiguation {
                Disambiguation::Compatible | Disambiguation::Later => cand_before,
                Disambiguation::Earlier => cand_after,
                Disambiguation::Reject => {
                    return Err(I18nError::NonexistentLocalTime {
                        time_zone: time_zone.as_str().to_owned(),
                        before_offset_seconds: off_before,
                        after_offset_seconds: off_after,
                    });
                }
            },
        };

        Self::from_epoch_seconds(resolved_epoch, time_zone)
    }

    /// Convenience constructor using [`Disambiguation::Compatible`] (RFC 5545 / Temporal default).
    #[inline]
    pub fn from_local_compatible(
        date: CalendarDate,
        time: CalendarTime,
        time_zone: TimeZoneId,
    ) -> Result<Self, I18nError> {
        Self::from_local(date, time, time_zone, Disambiguation::Compatible)
    }

    /// Converts this instant to UTC (`TimeZoneId::utc()`).
    pub fn to_utc(&self) -> Self {
        let (date, time) =
            civil_from_epoch_i128(i128::from(self.epoch_s)).unwrap_or((self.date, self.time));
        Self {
            epoch_s: self.epoch_s,
            date,
            time,
            time_zone: TimeZoneId::utc(),
            offset_seconds: 0,
            is_dst: false,
            abbreviation: "UTC".to_owned(),
        }
    }

    /// Projects this exact UTC instant into `time_zone`.
    #[inline]
    pub fn with_time_zone(&self, time_zone: TimeZoneId) -> Result<Self, I18nError> {
        Self::from_epoch_seconds(self.epoch_s, time_zone)
    }

    /// Exact Unix timestamp in seconds since `1970-01-01T00:00:00Z`.
    #[inline]
    pub const fn epoch_seconds(&self) -> i64 {
        self.epoch_s
    }

    /// Local proleptic Gregorian calendar date in [`Self::time_zone`].
    #[inline]
    pub const fn date(&self) -> CalendarDate {
        self.date
    }

    /// Local 24-hour wall-clock time in [`Self::time_zone`].
    #[inline]
    pub const fn time(&self) -> CalendarTime {
        self.time
    }

    /// Associated [`TimeZoneId`].
    #[inline]
    pub const fn time_zone(&self) -> &TimeZoneId {
        &self.time_zone
    }

    /// Resolved UTC offset in seconds east of Greenwich.
    #[inline]
    pub const fn offset_seconds(&self) -> i32 {
        self.offset_seconds
    }

    /// `true` when Daylight Saving Time is active at this instant.
    #[inline]
    pub const fn is_dst(&self) -> bool {
        self.is_dst
    }

    /// Timezone display abbreviation at this instant (e.g. `"CET"`, `"CEST"`, `"UTC"`).
    #[inline]
    pub fn abbreviation(&self) -> &str {
        &self.abbreviation
    }

    /// Local calendar day of the week.
    #[inline]
    pub fn weekday(&self) -> Weekday {
        self.date.weekday()
    }

    /// Formats as RFC 3339 (`YYYY-MM-DDTHH:MM:SS±HH:MM` or `...Z` when UTC).
    pub fn to_rfc3339(&self) -> String {
        let off = if self.time_zone.is_utc() && self.offset_seconds == 0 {
            "Z".to_owned()
        } else {
            format_iso_offset_seconds(self.offset_seconds)
        };
        format!(
            "{}T{:02}:{:02}:{:02}{off}",
            self.date, self.time.hour, self.time.minute, self.time.second
        )
    }

    /// Formats as RFC 9557 / Temporal ISO-8601 (`YYYY-MM-DDTHH:MM:SS±HH:MM[Zone/Id]`).
    pub fn to_iso8601(&self) -> String {
        let base = self.to_rfc3339();
        if self.time_zone.fixed_offset_seconds().is_some() {
            base
        } else {
            format!("{base}[{}]", self.time_zone.as_str())
        }
    }
}

impl fmt::Display for ZonedDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_iso8601())
    }
}

#[inline]
fn wall_epoch_seconds(date: CalendarDate, time: CalendarTime) -> i64 {
    date.days_since_unix_epoch()
        .saturating_mul(SECS_PER_DAY)
        .saturating_add(i64::from(time.hour) * 3_600)
        .saturating_add(i64::from(time.minute) * 60)
        .saturating_add(i64::from(time.second))
}
