//! Full IANA timezone identifiers, OS/browser discovery (`system_time_zone`,
//! `list_time_zones`), and [`ZonedDateTime`] with RFC 5545 / TC39 Temporal
//! `"compatible"` DST gap & fold disambiguation.

pub(crate) mod builtin;
pub(crate) mod posix;
#[cfg(any(unix, test))]
pub(crate) mod tzif;
mod zoned;

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use crate::error::I18nError;
use crate::format::{CalendarDate, CalendarTime};

pub use zoned::{Disambiguation, ZonedDateTime};

const SECS_PER_DAY: i64 = 86_400;

/// Validated IANA timezone identifier (e.g. `"Europe/Berlin"`, `"America/New_York"`,
/// `"Australia/Lord_Howe"`, `"UTC"`) or fixed UTC offset (e.g. `"+05:30"`, `"-04:00"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeZoneId {
    id: String,
    fixed_offset: Option<i32>,
}

impl TimeZoneId {
    /// Constructs the canonical `"UTC"` timezone.
    #[inline]
    pub fn utc() -> Self {
        Self {
            id: "UTC".to_owned(),
            fixed_offset: Some(0),
        }
    }

    /// Parses and validates an IANA timezone identifier or fixed ISO-8601 UTC offset
    /// (`"Z"`, `"UTC"`, `"GMT"`, `"+05:30"`, `"-04:00"`, `"Europe/Berlin"`, `"Australia/Lord_Howe"`).
    pub fn parse(input: &str) -> Result<Self, I18nError> {
        let trimmed = input.trim();
        if trimmed.is_empty() || trimmed.len() > 128 || !trimmed.is_ascii() {
            return Err(I18nError::InvalidTimeZone {
                input: input.to_owned(),
            });
        }
        if trimmed.eq_ignore_ascii_case("Z") || trimmed.eq_ignore_ascii_case("UTC") {
            return Ok(Self::utc());
        }
        if let Some(secs) = parse_fixed_offset(trimmed) {
            return Self::from_offset_seconds(secs);
        }
        if !is_valid_iana_syntax(trimmed) || !is_known_time_zone(trimmed) {
            return Err(I18nError::InvalidTimeZone {
                input: input.to_owned(),
            });
        }
        Ok(Self {
            id: trimmed.to_owned(),
            fixed_offset: None,
        })
    }

    /// Constructs a fixed-offset [`TimeZoneId`] from signed seconds east of UTC
    /// (`-86_399..=86_399`). Zero returns `"UTC"`.
    pub fn from_offset_seconds(offset_seconds: i32) -> Result<Self, I18nError> {
        if offset_seconds <= -86_400 || offset_seconds >= 86_400 {
            return Err(I18nError::InvalidTimeZone {
                input: format!("{offset_seconds}s"),
            });
        }
        if offset_seconds == 0 {
            return Ok(Self::utc());
        }
        Ok(Self {
            id: format_iso_offset_seconds(offset_seconds),
            fixed_offset: Some(offset_seconds),
        })
    }

    /// Returns the timezone identifier string (e.g. `"Europe/Berlin"`, `"UTC"`, `"+05:30"`).
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.id
    }

    /// Returns `true` when this timezone is UTC (zero fixed offset).
    #[inline]
    pub fn is_utc(&self) -> bool {
        self.fixed_offset == Some(0) || self.id == "UTC" || self.id == "Etc/UTC" || self.id == "GMT"
    }

    /// Returns the fixed UTC offset in seconds if this is a fixed-offset timezone.
    #[inline]
    pub const fn fixed_offset_seconds(&self) -> Option<i32> {
        self.fixed_offset
    }

    /// Resolves the UTC offset, DST flag, and abbreviation active at Unix `epoch_s`.
    pub fn offset_at_epoch(&self, epoch_s: i64) -> TimeZoneOffset {
        if let Some(secs) = self.fixed_offset {
            let abbr = if secs == 0 {
                "UTC".to_owned()
            } else {
                self.id.clone()
            };
            return TimeZoneOffset {
                total_seconds: secs,
                is_dst: false,
                abbreviation: abbr,
            };
        }
        resolve_iana_offset(&self.id, epoch_s)
    }

    /// Returns the UTC offset in seconds east of Greenwich at Unix `epoch_s`.
    ///
    /// Uses the exact same authoritative resolution order as [`Self::offset_at_epoch`], performing
    /// zero heap allocations for fixed offsets, warm cached Unix TZif zones, and builtin rules.
    #[inline]
    pub fn offset_seconds_at_epoch(&self, epoch_s: i64) -> i32 {
        if let Some(secs) = self.fixed_offset {
            return secs;
        }
        resolve_iana_offset_seconds(&self.id, epoch_s)
    }
}

impl Default for TimeZoneId {
    fn default() -> Self {
        Self::utc()
    }
}

impl FromStr for TimeZoneId {
    type Err = I18nError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for TimeZoneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id)
    }
}

/// Resolved UTC offset, Daylight Saving Time flag, and display abbreviation at one instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeZoneOffset {
    /// Signed offset east of UTC in seconds (e.g. `+7200` for `UTC+02:00`, `-18000` for `UTC-05:00`).
    pub total_seconds: i32,
    /// `true` when Daylight Saving Time is in effect at the queried instant.
    pub is_dst: bool,
    /// Short zone abbreviation (e.g. `"CET"`, `"CEST"`, `"EST"`, `"EDT"`, `"+1030"`, `"+11"`).
    pub abbreviation: String,
}

impl TimeZoneOffset {
    /// Formats this offset as ISO-8601 (`"Z"` for `0`, `"+02:00"`, `"-05:00"`, `"+10:30"`).
    pub fn format_iso(&self) -> String {
        if self.total_seconds == 0 {
            "Z".to_owned()
        } else {
            format_iso_offset_seconds(self.total_seconds)
        }
    }
}

/// Queries the active OS or browser IANA timezone (`CFTimeZoneCopySystem` on macOS/iOS,
/// `ucal_getDefaultTimeZone` via `icu.dll` on Windows, `android.icu.util.TimeZone.getDefault`
/// on Android, `$TZ` / `/etc/localtime` / `/etc/timezone` on Linux/Unix, and
/// `Intl.DateTimeFormat().resolvedOptions().timeZone` on browser `wasm32`).
pub fn system_time_zone() -> Option<TimeZoneId> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Some(raw) = crate::backend::apple_cf::system_time_zone()
        && let Ok(tz) = TimeZoneId::parse(&raw)
    {
        return Some(tz);
    }
    #[cfg(target_os = "windows")]
    if let Some(raw) = crate::backend::icu_capi::system_time_zone()
        && let Ok(tz) = TimeZoneId::parse(&raw)
    {
        return Some(tz);
    }
    #[cfg(target_os = "android")]
    if let Some(raw) = crate::backend::android_icu::system_time_zone()
        && let Ok(tz) = TimeZoneId::parse(&raw)
    {
        return Some(tz);
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
    if let Some(raw) = crate::backend::wasm_intl_ext::system_time_zone()
        && let Ok(tz) = TimeZoneId::parse(&raw)
    {
        return Some(tz);
    }
    #[cfg(unix)]
    if let Some(raw) = tzif::unix_system_time_zone()
        && let Ok(tz) = TimeZoneId::parse(&raw)
    {
        return Some(tz);
    }
    None
}

/// Returns a sorted, deduplicated list of available IANA timezone identifiers supported by the
/// active OS/browser timezone database (falling back to the curated builtin IANA table).
pub fn list_time_zones() -> Vec<String> {
    let zones: Option<Vec<String>> = platform_list_time_zones();

    let mut set: BTreeSet<String> = zones
        .unwrap_or_else(builtin::builtin_zone_list)
        .into_iter()
        .filter(|s| is_valid_iana_syntax(s))
        .collect();
    set.insert("UTC".to_owned());
    set.into_iter().collect()
}

fn platform_list_time_zones() -> Option<Vec<String>> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        crate::backend::apple_cf::list_time_zones()
    }
    #[cfg(target_os = "windows")]
    {
        crate::backend::icu_capi::list_time_zones()
    }
    #[cfg(target_os = "android")]
    {
        crate::backend::android_icu::list_time_zones()
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
    {
        crate::backend::wasm_intl_ext::list_time_zones()
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
    {
        tzif::unix_list_time_zones()
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android",
        unix,
        all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib"))
    )))]
    {
        None
    }
}

/// Formats signed `offset_seconds` (`|s| < 86_400`) as `±HH:MM` (or `±HH:MM:SS` if sub-minute).
pub(crate) fn format_iso_offset_seconds(offset_seconds: i32) -> String {
    let sign = if offset_seconds < 0 { '-' } else { '+' };
    let abs = offset_seconds.unsigned_abs();
    let hours = abs / 3_600;
    let mins = (abs % 3_600) / 60;
    let secs = abs % 60;
    if secs == 0 {
        format!("{sign}{hours:02}:{mins:02}")
    } else {
        format!("{sign}{hours:02}:{mins:02}:{secs:02}")
    }
}

fn parse_fixed_offset(s: &str) -> Option<i32> {
    if !s.is_ascii() {
        return None;
    }
    let (sign, rest) = if let Some(r) = s.strip_prefix('+') {
        (1i32, r)
    } else {
        (-1i32, s.strip_prefix('-')?)
    };
    let (h_str, m_str, sec_str) = if rest.contains(':') {
        let mut parts = rest.split(':');
        let h = parts.next()?;
        let m = parts.next()?;
        let sec = parts.next();
        if parts.next().is_some() {
            return None;
        }
        (h, m, sec)
    } else if rest.len() == 4 {
        (&rest[0..2], &rest[2..4], None)
    } else {
        return None;
    };
    let all_digits = |p: &str| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit());
    if !all_digits(h_str) || !all_digits(m_str) {
        return None;
    }
    let h = h_str.parse::<i32>().ok()?;
    let m = m_str.parse::<i32>().ok()?;
    let sec = match sec_str {
        Some(sc) if all_digits(sc) => sc.parse::<i32>().ok()?,
        Some(_) => return None,
        None => 0,
    };
    if !(0..=23).contains(&h) || !(0..=59).contains(&m) || !(0..=59).contains(&sec) {
        return None;
    }
    Some(sign * (h * 3_600 + m * 60 + sec))
}

fn is_valid_iana_syntax(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 || id.starts_with('/') || id.ends_with('/') {
        return false;
    }
    let mut segments = 0usize;
    for seg in id.split('/') {
        segments += 1;
        if seg.is_empty() || seg == "." || seg == ".." || segments > 4 {
            return false;
        }
        if !seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.'))
        {
            return false;
        }
    }
    segments >= 1
}

fn is_known_time_zone(id: &str) -> bool {
    if builtin::is_builtin_zone(id) {
        return true;
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if crate::backend::apple_cf::time_zone_exists(id) {
        return true;
    }
    #[cfg(target_os = "windows")]
    if crate::backend::icu_capi::time_zone_offset_at(id, 0).is_some() {
        return true;
    }
    #[cfg(target_os = "android")]
    if crate::backend::android_icu::time_zone_offset_at(id, 0).is_some() {
        return true;
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
    if crate::backend::wasm_intl_ext::time_zone_offset_at(id, 0).is_some() {
        return true;
    }
    #[cfg(unix)]
    if tzif::zoneinfo_exists(id) {
        return true;
    }
    false
}

fn resolve_iana_offset_seconds(id: &str, epoch_s: i64) -> i32 {
    #[cfg(unix)]
    if let Some(secs) = tzif::evaluate_zoneinfo_seconds(id, epoch_s) {
        return secs;
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Some((total_seconds, _, _)) = crate::backend::apple_cf::time_zone_offset_at(id, epoch_s) {
        return total_seconds;
    }
    #[cfg(target_os = "windows")]
    if let Some(total_seconds) = crate::backend::icu_capi::time_zone_offset_seconds_at(id, epoch_s) {
        return total_seconds;
    }
    #[cfg(target_os = "android")]
    if let Some(total_seconds) =
        crate::backend::android_icu::time_zone_offset_seconds_at(id, epoch_s)
    {
        return total_seconds;
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
    if let Some(total_seconds) =
        crate::backend::wasm_intl_ext::time_zone_offset_seconds_at(id, epoch_s)
    {
        return total_seconds;
    }
    if let Some(rule) = builtin::lookup_builtin_rule(id) {
        return rule.evaluate(epoch_s).0;
    }
    0
}

fn resolve_iana_offset(id: &str, epoch_s: i64) -> TimeZoneOffset {
    #[cfg(unix)]
    if let Some((total_seconds, is_dst, abbreviation)) = tzif::evaluate_zoneinfo(id, epoch_s) {
        return TimeZoneOffset {
            total_seconds,
            is_dst,
            abbreviation: abbreviation.to_string(),
        };
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Some((total_seconds, is_dst, abbreviation)) =
        crate::backend::apple_cf::time_zone_offset_at(id, epoch_s)
    {
        return TimeZoneOffset {
            total_seconds,
            is_dst,
            abbreviation,
        };
    }
    #[cfg(target_os = "windows")]
    if let Some((total_seconds, is_dst, abbreviation)) =
        crate::backend::icu_capi::time_zone_offset_at(id, epoch_s)
    {
        return TimeZoneOffset {
            total_seconds,
            is_dst,
            abbreviation,
        };
    }
    #[cfg(target_os = "android")]
    if let Some((total_seconds, is_dst, abbreviation)) =
        crate::backend::android_icu::time_zone_offset_at(id, epoch_s)
    {
        return TimeZoneOffset {
            total_seconds,
            is_dst,
            abbreviation,
        };
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
    if let Some((total_seconds, is_dst, abbreviation)) =
        crate::backend::wasm_intl_ext::time_zone_offset_at(id, epoch_s)
    {
        return TimeZoneOffset {
            total_seconds,
            is_dst,
            abbreviation,
        };
    }
    if let Some(rule) = builtin::lookup_builtin_rule(id) {
        let (total_seconds, is_dst, abbr) = rule.evaluate(epoch_s);
        return TimeZoneOffset {
            total_seconds,
            is_dst,
            abbreviation: abbr.to_owned(),
        };
    }
    TimeZoneOffset {
        total_seconds: 0,
        is_dst: false,
        abbreviation: "UTC".to_owned(),
    }
}

/// Converts Unix epoch seconds (as `i128` to stay overflow-free around `i64::MIN..=i64::MAX`)
/// to proleptic Gregorian `(CalendarDate, CalendarTime)` (single shared inverse Gregorian formula).
pub(crate) fn civil_from_epoch_i128(
    epoch_s: i128,
) -> Result<(CalendarDate, CalendarTime), I18nError> {
    let days = epoch_s.div_euclid(i128::from(SECS_PER_DAY));
    let secs_of_day = epoch_s.rem_euclid(i128::from(SECS_PER_DAY)) as u32;
    let hour = (secs_of_day / 3_600) as u8;
    let minute = ((secs_of_day % 3_600) / 60) as u8;
    let second = (secs_of_day % 60) as u8;

    Ok((
        date_from_unix_days(days)?,
        CalendarTime {
            hour,
            minute,
            second,
        },
    ))
}

/// The date `days` after 1970-01-01, unless its year does not fit an `i32`.
pub(crate) fn date_from_unix_days(days: i128) -> Result<CalendarDate, I18nError> {
    let (year_i128, month, day) = civil_ymd_from_unix_days(days);
    let year = i32::try_from(year_i128).map_err(|_| I18nError::InvalidDate {
        year: if year_i128 < 0 { i32::MIN } else { i32::MAX },
        month,
        day,
    })?;
    Ok(CalendarDate { year, month, day })
}

/// Howard Hinnant's exact civil-from-days conversion (shared by `ZonedDateTime`, `posix`, and `wasm_intl_ext`).
#[inline]
pub(crate) const fn civil_ymd_from_unix_days(days: i128) -> (i128, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i128) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = y + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

/// Classifies whether an instant at `total_secs` with English `Intl.DateTimeFormat` `long`
/// timezone name `long_name` is in DST, given seasonal quarter samples `(offset_secs, long_name)`.
///
/// Precedence:
/// 1. Explicit evidence on the queried instant (`"Daylight"`/`"Summer"` -> `true`, `"Standard"` -> `false`).
/// 2. Explicit evidence across seasonal samples (e.g. `Europe/London` `"British Summer Time"` ->
///    positive DST so Jan `"Greenwich Mean Time"` is `false`; `Europe/Dublin` `"Irish Standard Time"`
///    at the larger offset -> negative DST so winter `"Greenwich Mean Time"` is `true`).
/// 3. Numeric-only fallback (`GMT+...` across all samples): temporary drop below a 3-or-4-quarter
///    majority larger offset (e.g. `Africa/Casablanca` Ramadan UTC+0 vs UTC+1) -> negative DST;
///    otherwise larger offset is positive DST.
#[cfg(any(
    test,
    all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib"))
))]
pub(crate) fn classify_intl_dst(
    total_secs: i32,
    long_name: &str,
    samples: &[(i32, &str)],
) -> bool {
    if long_name.contains("Daylight") || long_name.contains("Summer") {
        return true;
    }
    if long_name.contains("Standard") {
        return false;
    }
    let mut min_off = total_secs;
    let mut max_off = total_secs;
    for &(off, _) in samples {
        if off < min_off {
            min_off = off;
        }
        if off > max_off {
            max_off = off;
        }
    }
    if min_off == max_off {
        return false;
    }
    let any_max_is_dst = samples
        .iter()
        .any(|&(off, ln)| off == max_off && (ln.contains("Daylight") || ln.contains("Summer")));
    if any_max_is_dst {
        return total_secs > min_off;
    }
    let any_max_is_std = samples
        .iter()
        .any(|&(off, ln)| off == max_off && ln.contains("Standard"));
    let any_min_is_std = samples
        .iter()
        .any(|&(off, ln)| off == min_off && ln.contains("Standard"));
    if any_max_is_std && !any_min_is_std {
        return total_secs < max_off;
    }
    if any_min_is_std && !any_max_is_std {
        return total_secs > min_off;
    }
    let sample_at_max = samples.iter().filter(|&&(off, _)| off == max_off).count();
    let sample_at_min = samples.iter().filter(|&&(off, _)| off == min_off).count();
    if sample_at_max >= 3 && sample_at_min <= 1 {
        total_secs < max_off
    } else {
        total_secs > min_off
    }
}

#[cfg(test)]
mod intl_dst_tests {
    use super::classify_intl_dst;

    #[test]
    fn classifies_london_dublin_casablanca_and_numeric_positive_dst() {
        // Europe/London 2026: Jan 1 = GMT (0), Apr/Jul/Oct 1 = British Summer Time (+3600).
        let london_samples = [
            (0, "Greenwich Mean Time"),
            (3_600, "British Summer Time"),
            (3_600, "British Summer Time"),
            (3_600, "British Summer Time"),
        ];
        assert!(!classify_intl_dst(0, "Greenwich Mean Time", &london_samples));
        assert!(classify_intl_dst(3_600, "British Summer Time", &london_samples));

        // Europe/Dublin 2026: winter = GMT (0, negative DST), Apr/Jul/Oct = Irish Standard Time (+3600).
        let dublin_samples = [
            (0, "Greenwich Mean Time"),
            (3_600, "Irish Standard Time"),
            (3_600, "Irish Standard Time"),
            (3_600, "Irish Standard Time"),
        ];
        assert!(classify_intl_dst(0, "Greenwich Mean Time", &dublin_samples));
        assert!(!classify_intl_dst(3_600, "Irish Standard Time", &dublin_samples));

        // Africa/Casablanca 2026: normal quarters = GMT+01:00 (+3600), Ramadan drops to GMT (0).
        let casablanca_samples = [
            (3_600, "GMT+01:00"),
            (3_600, "GMT+01:00"),
            (3_600, "GMT+01:00"),
            (3_600, "GMT+01:00"),
        ];
        assert!(classify_intl_dst(0, "GMT", &casablanca_samples));
        assert!(!classify_intl_dst(3_600, "GMT+01:00", &casablanca_samples));

        // Pure numeric positive-DST zone (2 quarters standard, 2 quarters DST).
        let numeric_pos = [
            (3_600, "GMT+01:00"),
            (7_200, "GMT+02:00"),
            (7_200, "GMT+02:00"),
            (3_600, "GMT+01:00"),
        ];
        assert!(!classify_intl_dst(3_600, "GMT+01:00", &numeric_pos));
        assert!(classify_intl_dst(7_200, "GMT+02:00", &numeric_pos));

        // Mixed-name zone: smaller offset explicitly "Standard", larger offset numeric (3 quarters).
        let mixed = [
            (0, "Example Standard Time"),
            (3_600, "GMT+01:00"),
            (3_600, "GMT+01:00"),
            (3_600, "GMT+01:00"),
        ];
        assert!(!classify_intl_dst(0, "Example Standard Time", &mixed));
        assert!(classify_intl_dst(3_600, "GMT+01:00", &mixed));
    }
}
