//! Canonical overflow-safe proleptic Gregorian civil calendar arithmetic shared across
//! `nativeview-primitives` and `nativeview-ui` (`date::input`).

/// Minimum representable proleptic Gregorian year for overflow-safe civil arithmetic.
pub const MIN_CIVIL_YEAR: i32 = -999_999;
/// Maximum representable proleptic Gregorian year for overflow-safe civil arithmetic.
pub const MAX_CIVIL_YEAR: i32 = 999_999;

/// Proleptic Gregorian civil calendar date (no timezone / DST ambiguity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilDate {
    /// Full Gregorian year (e.g. `2026`).
    pub year: i32,
    /// Month in `1..=12`.
    pub month: u8,
    /// Day of month in `1..=31`.
    pub day: u8,
}

/// Day of week (`Monday = 0 .. Sunday = 6` ISO ordering).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CivilWeekday {
    /// Monday.
    Mon = 0,
    /// Tuesday.
    Tue = 1,
    /// Wednesday.
    Wed = 2,
    /// Thursday.
    Thu = 3,
    /// Friday.
    Fri = 4,
    /// Saturday.
    Sat = 5,
    /// Sunday.
    Sun = 6,
}

impl CivilWeekday {
    const ALL: [Self; 7] = [
        Self::Mon,
        Self::Tue,
        Self::Wed,
        Self::Thu,
        Self::Fri,
        Self::Sat,
        Self::Sun,
    ];

    /// Monday-based index (`0..=6`).
    #[inline]
    pub const fn index_from_monday(self) -> i64 {
        self as i64
    }

    #[inline]
    const fn from_monday_index(idx: i64) -> Self {
        Self::ALL[idx.rem_euclid(7) as usize]
    }
}

/// Returns `true` if `year` is a proleptic Gregorian leap year.
#[inline]
pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Returns the number of calendar days in `(year, month)`.
#[inline]
pub const fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

#[inline]
const fn clamp_i32(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

#[inline]
const fn clamp_i64(v: i64, lo: i64, hi: i64) -> i64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Sanitizes an arbitrary public [`CivilDate`] (clamping `year` to `MIN_CIVIL_YEAR..=MAX_CIVIL_YEAR`,
/// `month` to `1..=12`, and `day` to `1..=days_in_month`) so arithmetic can never underflow or
/// overflow even on hand-constructed invalid fields.
#[inline]
pub(super) const fn sanitize_civil(date: CivilDate) -> CivilDate {
    let year = clamp_i32(date.year, MIN_CIVIL_YEAR, MAX_CIVIL_YEAR);
    let month = if date.month < 1 {
        1
    } else if date.month > 12 {
        12
    } else {
        date.month
    };
    let max_d = days_in_month(year, month);
    let day = if date.day < 1 {
        1
    } else if date.day > max_d {
        max_d
    } else {
        date.day
    };
    CivilDate { year, month, day }
}

/// Howard Hinnant's exact civil-to-days conversion (`1970-01-01 == 0`), overflow-safe on all
/// public [`CivilDate`] inputs.
#[inline]
pub const fn days_from_civil(date: CivilDate) -> i64 {
    let d = sanitize_civil(date);
    let y = (d.year as i64) - if d.month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = d.month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + (d.day as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

const MIN_CIVIL_DAYS: i64 = days_from_civil(CivilDate {
    year: MIN_CIVIL_YEAR,
    month: 1,
    day: 1,
});
const MAX_CIVIL_DAYS: i64 = days_from_civil(CivilDate {
    year: MAX_CIVIL_YEAR,
    month: 12,
    day: 31,
});

/// Howard Hinnant's exact days-to-civil inverse (`0 == 1970-01-01`), saturating safely to
/// `MIN_CIVIL_YEAR..=MAX_CIVIL_YEAR` so extreme `i64::MIN` / `i64::MAX` values never overflow.
#[inline]
pub const fn civil_from_days(days_since_epoch: i64) -> CivilDate {
    let clamped = clamp_i64(days_since_epoch, MIN_CIVIL_DAYS, MAX_CIVIL_DAYS);
    let z = clamped + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    CivilDate {
        year: (y + if m <= 2 { 1 } else { 0 }) as i32,
        month: m as u8,
        day: d as u8,
    }
}

impl CivilDate {
    /// Creates a validated [`CivilDate`], returning `None` if year, month, or day is out of range.
    #[inline]
    pub const fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        if year < MIN_CIVIL_YEAR
            || year > MAX_CIVIL_YEAR
            || month < 1
            || month > 12
            || day < 1
            || day > days_in_month(year, month)
        {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// Returns the day of week (`1970-01-01` was Thursday = index 3 from Monday).
    #[inline]
    pub const fn weekday(self) -> CivilWeekday {
        CivilWeekday::from_monday_index(days_from_civil(self) + 3)
    }

    /// Adds `delta_days` in pure saturating civil arithmetic (never overflows on `i64::MAX`).
    #[inline]
    pub const fn add_days(self, delta_days: i64) -> Self {
        civil_from_days(days_from_civil(self).saturating_add(delta_days))
    }

    /// Adds `delta_months`, clamping day to the target month's length (never underflows when
    /// `month == 0` or overflows on extreme years).
    #[inline]
    pub const fn add_months_clamped(self, delta_months: i32) -> Self {
        let d = sanitize_civil(self);
        let total = (d.year as i64)
            .saturating_mul(12)
            .saturating_add((d.month - 1) as i64)
            .saturating_add(delta_months as i64);
        let min_total = (MIN_CIVIL_YEAR as i64) * 12;
        let max_total = (MAX_CIVIL_YEAR as i64) * 12 + 11;
        let clamped = clamp_i64(total, min_total, max_total);
        let year = clamped.div_euclid(12) as i32;
        let month = (clamped.rem_euclid(12) + 1) as u8;
        let max_day = days_in_month(year, month);
        Self {
            year,
            month,
            day: if d.day > max_day { max_day } else { d.day },
        }
    }
}
