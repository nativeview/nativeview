//! Packed `YYYYMMDD` civil date helpers, ISO-8601 zero-alloc formatting/parsing, and
//! [`DatePickerEvent`] ABI for [`crate::DatePicker`].

use nativeview_abi::{EventEnum, NvAbi};

/// Packed civil date sentinel meaning unset / no date selected (`0`).
pub const DATE_NONE: i32 = 0;

/// Minimum supported Gregorian civil year (`1`).
pub const MIN_YEAR: i32 = 1;

/// Maximum supported Gregorian civil year (`9999`).
pub const MAX_YEAR: i32 = 9999;

/// Events emitted by the [`crate::DatePicker`] table (`nv.date_picker`).
///
/// Inline payload word `payload[0]` carries the packed `YYYYMMDD` date encoded via
/// [`encode_date_payload`] (`0` = cleared / unset).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvDatePickerEvent", c_prefix = "NV_DATE_PICKER_EVENT_")]
pub enum DatePickerEvent {
    /// Selected date changed or cleared (`0`).
    Change = 0,
}

/// Returns `true` when Gregorian `year` is a leap year.
#[inline]
pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Returns the number of days in `(year, month)`, or `0` when `month` is outside `1..=12`.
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
        _ => 0,
    }
}

/// Packs a validated Gregorian civil date `(year, month, day)` into `YYYYMMDD`, returning `None`
/// if `year` is outside `[1, 9999]`, `month` outside `[1, 12]`, or `day` outside
/// `[1, days_in_month(year, month)]`.
#[inline]
pub const fn pack_date(year: i32, month: u8, day: u8) -> Option<i32> {
    if year < MIN_YEAR || year > MAX_YEAR || month < 1 || month > 12 {
        return None;
    }
    let dim = days_in_month(year, month);
    if day < 1 || day > dim {
        return None;
    }
    Some(year * 10_000 + (month as i32) * 100 + (day as i32))
}

/// Unpacks a validated `YYYYMMDD` integer into `(year, month, day)`, rejecting [`DATE_NONE`] (`0`)
/// and any out-of-range year/month/day.
#[inline]
pub const fn unpack_date(packed: i32) -> Option<(i32, u8, u8)> {
    if packed <= 0 {
        return None;
    }
    let year = packed / 10_000;
    let month = ((packed / 100) % 100) as u8;
    let day = (packed % 100) as u8;
    match pack_date(year, month, day) {
        Some(canonical) if canonical == packed => Some((year, month, day)),
        _ => None,
    }
}

/// Normalizes `(min, max)` into valid ordered bounds `(lo, hi)`, replacing invalid non-zero inputs
/// with [`DATE_NONE`] (`0` = unbounded) and swapping inverted bounds.
#[inline]
pub const fn normalize_date_bounds(min: i32, max: i32) -> (i32, i32) {
    let lo = if unpack_date(min).is_some() { min } else { DATE_NONE };
    let hi = if unpack_date(max).is_some() { max } else { DATE_NONE };
    if lo != DATE_NONE && hi != DATE_NONE && lo > hi {
        (hi, lo)
    } else {
        (lo, hi)
    }
}

/// Clamps `val` to normalized `[min, max]` bounds, returning [`DATE_NONE`] if `val` is unset or
/// invalid.
#[inline]
pub const fn clamp_date(val: i32, min: i32, max: i32) -> i32 {
    if unpack_date(val).is_none() {
        return DATE_NONE;
    }
    let (lo, hi) = normalize_date_bounds(min, max);
    let mut out = val;
    if lo != DATE_NONE && out < lo {
        out = lo;
    }
    if hi != DATE_NONE && out > hi {
        out = hi;
    }
    out
}

/// Converts a Gregorian civil date `(year, month, day)` to signed days since `1970-01-01`.
#[inline]
pub const fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Returns ISO weekday (`0 = Monday ..= 6 = Sunday`) for a valid Gregorian civil date.
#[inline]
pub const fn iso_weekday(year: i32, month: u8, day: u8) -> u8 {
    // 1970-01-01 was Thursday (ISO weekday index 3 in 0=Mon..6=Sun).
    (days_from_civil(year, month, day) + 3).rem_euclid(7) as u8
}

/// Converts signed days since `1970-01-01` to Gregorian `(year, month, day)`.
#[inline]
pub(crate) const fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u8, d as u8)
}

/// Shifts a valid packed `YYYYMMDD` date by `delta` days, returning `None` if `packed` is invalid
/// or the result leaves `[0001-01-01, 9999-12-31]`.
#[inline]
pub const fn add_days_packed(packed: i32, delta: i32) -> Option<i32> {
    let Some((y, m, d)) = unpack_date(packed) else {
        return None;
    };
    let Some(days) = days_from_civil(y, m, d).checked_add(delta as i64) else {
        return None;
    };
    let (ny, nm, nd) = civil_from_days(days);
    pack_date(ny, nm, nd)
}

/// Shifts a valid packed `YYYYMMDD` date by `delta` months (clamping the day of month to the target
/// month's length, e.g. `2024-01-31 + 1 month -> 2024-02-29`), returning `None` if `packed` is
/// invalid or the result leaves years `[1, 9999]`.
#[inline]
pub const fn add_months_packed(packed: i32, delta: i32) -> Option<i32> {
    let Some((y, m, d)) = unpack_date(packed) else {
        return None;
    };
    let total_months = (y as i64) * 12 + ((m as i64) - 1) + (delta as i64);
    let ny = total_months.div_euclid(12);
    let nm = (total_months.rem_euclid(12) + 1) as u8;
    if ny < MIN_YEAR as i64 || ny > MAX_YEAR as i64 {
        return None;
    }
    let ny32 = ny as i32;
    let dim = days_in_month(ny32, nm);
    let nd = if d > dim { dim } else { d };
    pack_date(ny32, nm, nd)
}

/// Formats a valid packed `YYYYMMDD` date into `buf` as ISO-8601 `"YYYY-MM-DD"` with zero heap
/// allocations, returning `None` when `packed` is unset (`0`) or invalid.
#[inline]
pub fn format_iso_date(packed: i32, buf: &mut [u8; 10]) -> Option<&str> {
    let (y, m, d) = unpack_date(packed)?;
    let y = y as u32;
    buf[0] = b'0' + ((y / 1000) % 10) as u8;
    buf[1] = b'0' + ((y / 100) % 10) as u8;
    buf[2] = b'0' + ((y / 10) % 10) as u8;
    buf[3] = b'0' + (y % 10) as u8;
    buf[4] = b'-';
    buf[5] = b'0' + (m / 10);
    buf[6] = b'0' + (m % 10);
    buf[7] = b'-';
    buf[8] = b'0' + (d / 10);
    buf[9] = b'0' + (d % 10);
    core::str::from_utf8(buf).ok()
}

/// Parses a strict ISO-8601 `"YYYY-MM-DD"` string into a validated packed `YYYYMMDD` integer with
/// zero heap allocations.
#[inline]
pub fn parse_iso_date(s: &str) -> Option<i32> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digit = |idx: usize| -> Option<i32> {
        let c = b[idx];
        c.is_ascii_digit().then(|| (c - b'0') as i32)
    };
    let year = digit(0)? * 1000 + digit(1)? * 100 + digit(2)? * 10 + digit(3)?;
    let month = (digit(5)? * 10 + digit(6)?) as u8;
    let day = (digit(8)? * 10 + digit(9)?) as u8;
    pack_date(year, month, day)
}

/// Encodes a packed civil date into an inline event payload word (`0` for unset/invalid, else the
/// validated `YYYYMMDD as u32`).
#[inline]
pub const fn encode_date_payload(packed: i32) -> u32 {
    if unpack_date(packed).is_some() {
        packed as u32
    } else {
        0
    }
}

/// Decodes an inline event payload word into `Some(0)` (cleared), `Some(valid_yyyymmdd)` (valid
/// date), or `None` (corrupt/invalid date word).
#[inline]
pub const fn decode_date_payload(word: u32) -> Option<i32> {
    if word == 0 {
        Some(DATE_NONE)
    } else if word <= i32::MAX as u32 && unpack_date(word as i32).is_some() {
        Some(word as i32)
    } else {
        None
    }
}
