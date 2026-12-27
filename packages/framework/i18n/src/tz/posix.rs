//! Zero-dependency POSIX TZ string parser and DST rule evaluator
//! (`STDoffset[DST[offset],start[/time],end[/time]]`), shared by the RFC 8536
//! TZif v2/v3 post-2038 footer engine and the pure-Rust builtin IANA table.

use crate::format::{CalendarDate, days_in_month};

/// Seconds in one nominal 24-hour day.
const SECS_PER_DAY: i64 = 86_400;

/// Parsed POSIX transition date specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PosixDateRule {
    /// `Mm.w.d`: month `1..=12`, week `1..=5` (`5` = last), weekday `0..=6` (`0` = Sunday).
    MonthWeekDay { month: u8, week: u8, weekday: u8 },
    /// `Jn`: 1-based Julian day `1..=365` ignoring Feb 29.
    JulianNoLeap(u16),
    /// `n`: 0-based day of year `0..=365` counting Feb 29.
    ZeroBasedDay(u16),
}

/// One annual DST transition boundary (`rule` + local wall-clock seconds offset from midnight).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PosixTransition {
    pub(crate) rule: PosixDateRule,
    /// Transition time in local wall seconds (POSIX allows negative or `>= 86_400`, e.g. `26:00` or `-1:00`).
    pub(crate) time_secs: i32,
}

/// Inline ASCII timezone abbreviation buffer (zero heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TzAbbr {
    bytes: [u8; 8],
    len: u8,
}

impl TzAbbr {
    #[inline]
    pub(crate) const fn from_str(s: &str) -> Self {
        let mut bytes = [0u8; 8];
        let src = s.as_bytes();
        let n = if src.len() < 8 { src.len() } else { 8 };
        let mut i = 0;
        while i < n {
            bytes[i] = src[i];
            i += 1;
        }
        Self { bytes, len: n as u8 }
    }

    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

/// Parsed POSIX TZ specification (`STDoffset[DST[offset],start[/time],end[/time]]`, zero-alloc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PosixTzRule {
    /// Standard-time abbreviation (e.g. `"CET"`, `"EST"`, `"+1030"`).
    pub(crate) std_abbr: TzAbbr,
    /// Standard UTC offset in seconds east of Greenwich (e.g. `+3600` for CET, `-18000` for EST).
    pub(crate) std_offset: i32,
    /// Optional DST specification `(abbr, dst_offset_east, start, end)`.
    pub(crate) dst: Option<PosixDstSpec>,
}

/// Optional Daylight Saving Time portion of a [`PosixTzRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PosixDstSpec {
    pub(crate) dst_abbr: TzAbbr,
    pub(crate) dst_offset: i32,
    pub(crate) start: PosixTransition,
    pub(crate) end: PosixTransition,
}

impl PosixTzRule {
    /// Parses a POSIX.1-2017 / RFC 8536 TZ rule string (e.g. `"CET-1CEST,M3.5.0,M10.5.0/3"`,
    /// `"<+1030>-10:30<+11>-11,M10.1.0,M4.1.0"`, `"EST5EDT,M3.2.0,M11.1.0"`, `"UTC0"`).
    pub(crate) fn parse(input: &str) -> Option<Self> {
        let s = input.trim();
        if s.is_empty() {
            return None;
        }
        let (std_abbr, rest) = parse_abbr(s)?;
        // POSIX offsets have inverted sign: `EST5` means UTC-5 (`-18000` east), `CET-1` means UTC+1 (`+3600` east).
        let (std_posix_west, rest) = parse_offset(rest, false)?;
        let std_offset = std_posix_west.checked_neg()?;

        if rest.is_empty() {
            return Some(Self {
                std_abbr: TzAbbr::from_str(std_abbr),
                std_offset,
                dst: None,
            });
        }

        let (dst_abbr, rest) = parse_abbr(rest)?;
        let (dst_offset, rest) = if rest.is_empty() || rest.starts_with(',') {
            // Default DST offset is standard offset + 1 hour east.
            (std_offset.checked_add(3_600)?, rest)
        } else {
            let (dst_west, rem) = parse_offset(rest, false)?;
            (dst_west.checked_neg()?, rem)
        };

        let rest = rest.strip_prefix(',')?;
        let (start_str, end_str) = rest.split_once(',')?;
        let start = parse_transition(start_str)?;
        let end = parse_transition(end_str)?;

        Some(Self {
            std_abbr: TzAbbr::from_str(std_abbr),
            std_offset,
            dst: Some(PosixDstSpec {
                dst_abbr: TzAbbr::from_str(dst_abbr),
                dst_offset,
                start,
                end,
            }),
        })
    }

    /// Evaluates `(utc_offset_seconds, is_dst, abbreviation)` at Unix `epoch_s`.
    pub(crate) fn evaluate(&self, epoch_s: i64) -> (i32, bool, &str) {
        let Some(dst) = &self.dst else {
            return (self.std_offset, false, self.std_abbr.as_str());
        };

        // Determine Gregorian year near `epoch_s` using standard offset, then verify against
        // transition instants in that year (handling both Northern and Southern hemispheres).
        let approx_days = (epoch_s.saturating_add(i64::from(self.std_offset))).div_euclid(SECS_PER_DAY);
        let (year_i128, _, _) = super::civil_ymd_from_unix_days(i128::from(approx_days));
        let year = year_i128.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32;

        // Compute UTC instants of start (interpreted in standard offset) and end (interpreted in DST offset).
        let start_utc = transition_epoch_utc(year, dst.start, self.std_offset);
        let end_utc = transition_epoch_utc(year, dst.end, dst.dst_offset);

        let is_dst = if start_utc < end_utc {
            // Northern Hemisphere: DST active on [start_utc, end_utc).
            epoch_s >= start_utc && epoch_s < end_utc
        } else {
            // Southern Hemisphere (e.g. Australia/Sydney, Australia/Lord_Howe, Pacific/Auckland):
            // DST wraps across Dec 31 -> Jan 1, active when epoch_s < end_utc OR epoch_s >= start_utc.
            epoch_s < end_utc || epoch_s >= start_utc
        };

        if is_dst {
            (dst.dst_offset, true, dst.dst_abbr.as_str())
        } else {
            (self.std_offset, false, self.std_abbr.as_str())
        }
    }
}

fn parse_abbr(s: &str) -> Option<(&str, &str)> {
    if let Some(after_lt) = s.strip_prefix('<') {
        let end = after_lt.find('>')?;
        let abbr = &after_lt[..end];
        if abbr.is_empty() {
            return None;
        }
        return Some((abbr, &after_lt[end + 1..]));
    }
    let end = s
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(s.len());
    if end == 0 {
        return None;
    }
    Some((&s[..end], &s[end..]))
}

/// Parses `[+|-]hh[:mm[:ss]]`. When `allow_wide_hours` is `true` (transition times per RFC 8536),
/// hours up to `167` are accepted; otherwise hours up to `24`.
fn parse_offset(s: &str, allow_wide_hours: bool) -> Option<(i32, &str)> {
    let (sign, rest) = if let Some(r) = s.strip_prefix('-') {
        (-1i32, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (1i32, r)
    } else {
        (1i32, s)
    };

    let (hours, rest) = take_digits(rest, if allow_wide_hours { 3 } else { 2 })?;
    let max_hours = if allow_wide_hours { 167 } else { 24 };
    if hours > max_hours {
        return None;
    }
    let (mins, rest) = if let Some(after_colon) = rest.strip_prefix(':') {
        let (m, r) = take_digits(after_colon, 2)?;
        if m >= 60 {
            return None;
        }
        (m, r)
    } else {
        (0, rest)
    };
    let (secs, rest) = if let Some(after_colon) = rest.strip_prefix(':') {
        let (sc, r) = take_digits(after_colon, 2)?;
        if sc >= 60 {
            return None;
        }
        (sc, r)
    } else {
        (0, rest)
    };

    let total = hours
        .checked_mul(3_600)?
        .checked_add(mins.checked_mul(60)?)?
        .checked_add(secs)?;
    Some((total.checked_mul(sign)?, rest))
}

fn take_digits(s: &str, max_len: usize) -> Option<(i32, &str)> {
    let bytes = s.as_bytes();
    let mut len = 0usize;
    while len < bytes.len() && len < max_len && bytes[len].is_ascii_digit() {
        len += 1;
    }
    if len == 0 {
        return None;
    }
    let val = s[..len].parse::<i32>().ok()?;
    Some((val, &s[len..]))
}

fn parse_transition(s: &str) -> Option<PosixTransition> {
    let (date_str, time_str) = match s.split_once('/') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let rule = parse_date_rule(date_str)?;
    let time_secs = match time_str {
        Some(t) => {
            let (secs, rem) = parse_offset(t, true)?;
            if !rem.is_empty() {
                return None;
            }
            secs
        }
        None => 2 * 3_600, // POSIX default transition wall time is 02:00:00.
    };
    Some(PosixTransition { rule, time_secs })
}

fn parse_date_rule(s: &str) -> Option<PosixDateRule> {
    if let Some(m_rest) = s.strip_prefix('M') {
        let mut parts = m_rest.split('.');
        let month = parts.next()?.parse::<u8>().ok()?;
        let week = parts.next()?.parse::<u8>().ok()?;
        let weekday = parts.next()?.parse::<u8>().ok()?;
        if parts.next().is_some()
            || !(1..=12).contains(&month)
            || !(1..=5).contains(&week)
            || weekday > 6
        {
            return None;
        }
        return Some(PosixDateRule::MonthWeekDay {
            month,
            week,
            weekday,
        });
    }
    if let Some(j_rest) = s.strip_prefix('J') {
        let day = j_rest.parse::<u16>().ok()?;
        if !(1..=365).contains(&day) {
            return None;
        }
        return Some(PosixDateRule::JulianNoLeap(day));
    }
    let day = s.parse::<u16>().ok()?;
    if day > 365 {
        return None;
    }
    Some(PosixDateRule::ZeroBasedDay(day))
}

/// Converts a [`PosixTransition`] in `year` (evaluated in local offset `offset_before_secs`)
/// to a Unix epoch timestamp in UTC seconds.
fn transition_epoch_utc(year: i32, tr: PosixTransition, offset_before_secs: i32) -> i64 {
    let unix_days = match tr.rule {
        PosixDateRule::MonthWeekDay {
            month,
            week,
            weekday,
        } => {
            let first = CalendarDate {
                year,
                month,
                day: 1,
            };
            let first_wd = first.weekday().index_from_sunday() as u8;
            let delta = (7 + weekday - first_wd) % 7;
            let mut day = 1 + delta + (week - 1) * 7;
            let max_day = days_in_month(year, month);
            while day > max_day {
                day -= 7;
            }
            CalendarDate { year, month, day }.days_since_unix_epoch()
        }
        PosixDateRule::JulianNoLeap(j) => {
            let jan1 = CalendarDate {
                year,
                month: 1,
                day: 1,
            }
            .days_since_unix_epoch();
            let leap_extra = i64::from(CalendarDate::is_leap_year(year) && j >= 60);
            jan1 + i64::from(j - 1) + leap_extra
        }
        PosixDateRule::ZeroBasedDay(d) => {
            let jan1 = CalendarDate {
                year,
                month: 1,
                day: 1,
            }
            .days_since_unix_epoch();
            jan1 + i64::from(d)
        }
    };
    unix_days
        .saturating_mul(SECS_PER_DAY)
        .saturating_add(i64::from(tr.time_secs))
        .saturating_sub(i64::from(offset_before_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_evaluates_berlin_new_york_and_lord_howe_30m_dst() {
        let berlin = PosixTzRule::parse("CET-1CEST,M3.5.0,M10.5.0/3").expect("berlin");
        // 2026-03-29 00:59:59Z -> CET (+3600), 01:00:00Z -> CEST (+7200)
        let spring_start = CalendarDate::new(2026, 3, 29).expect("valid date").days_since_unix_epoch() * 86_400 + 3600;
        assert_eq!(berlin.evaluate(spring_start - 1), (3600, false, "CET"));
        assert_eq!(berlin.evaluate(spring_start), (7200, true, "CEST"));

        // Australia/Lord_Howe: +10:30 standard, +11:00 DST (30-minute shift, Southern Hemisphere!)
        let lord_howe =
            PosixTzRule::parse("<+1030>-10:30<+11>-11,M10.1.0,M4.1.0").expect("lord howe");
        // Jan 15 (Southern summer) -> DST +11:00 (+39600)
        let jan15 = CalendarDate::new(2026, 1, 15).expect("valid date").days_since_unix_epoch() * 86_400;
        assert_eq!(lord_howe.evaluate(jan15), (39_600, true, "+11"));
        // Jul 15 (Southern winter) -> Standard +10:30 (+37800)
        let jul15 = CalendarDate::new(2026, 7, 15).expect("valid date").days_since_unix_epoch() * 86_400;
        assert_eq!(lord_howe.evaluate(jul15), (37_800, false, "+1030"));
    }
}
