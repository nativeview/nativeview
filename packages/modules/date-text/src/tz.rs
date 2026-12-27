//! Lightweight, zero-`wasm-bindgen` timezone and DST offset resolution for `nativeview-date-text`.
//!
//! Resolves:
//! - UTC (`""`, `"UTC"`, `"Z"`, `"Etc/UTC"`, `"GMT"`),
//! - Fixed offsets (`±HH:MM`, `±HHMM`, `±HH`, `UTC±HH:MM`, `Etc/GMT±N`),
//! - `"local"` / `"system"` (Unix `$TZ` / `/etc/localtime` TZif, falling back to UTC),
//! - IANA zone names via Unix `/usr/share/zoneinfo/<id>` TZif v1/v2/v3 (including POSIX TZ footer
//!   evaluation beyond the last explicit transition, cached in memory for zero-alloc steady state)
//!   plus an overflow-safe pure-Rust fallback table for non-Unix / `wasm32` hosts.

use crate::utc_components;

/// Resolved UTC offset, DST flag, and inline short timezone abbreviation (0 heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedOffset {
    /// Offset east of UTC in seconds (`+7200` for `UTC+02:00`, `-14400` for `UTC-04:00`).
    pub offset_seconds: i32,
    /// `true` when daylight saving time is active at the evaluated instant.
    pub is_dst: bool,
    abbr: [u8; 8],
    abbr_len: u8,
}

/// Returns `true` when `s` is a non-canonical numeric offset label (`GMT+2`, `GMT+10:30`,
/// `UTC-4`) or exceeds the 8-byte inline abbreviation buffer (in which case callers should emit
/// the exact ISO offset `±HH:MM` rather than truncating).
#[cfg(any(test, target_arch = "wasm32"))]
#[inline]
pub(crate) fn is_non_canonical_abbr(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 8 {
        return true;
    }
    b.len() > 3
        && (b[..3].eq_ignore_ascii_case(b"GMT") || b[..3].eq_ignore_ascii_case(b"UTC"))
        && (b[3] == b'+' || b[3] == b'-')
}

impl ResolvedOffset {
    /// UTC (`+00:00`, `"UTC"`).
    pub const UTC: Self = Self::from_static(0, false, "UTC");

    /// Builds an offset with a short UTF-8 abbreviation (`<= 8` bytes). Labels longer than 8 bytes
    /// (such as `"GMT+10:30"` / `"GMT+12:45"`) are stored empty so formatters emit the exact
    /// untruncated ISO offset (`+10:30`, `+12:45`) instead of truncating.
    #[inline]
    pub const fn from_static(offset_seconds: i32, is_dst: bool, s: &str) -> Self {
        let mut abbr = [0u8; 8];
        let bytes = s.as_bytes();
        if bytes.len() > 8 {
            return Self {
                offset_seconds,
                is_dst,
                abbr,
                abbr_len: 0,
            };
        }
        let mut i = 0;
        while i < bytes.len() {
            abbr[i] = bytes[i];
            i += 1;
        }
        Self {
            offset_seconds,
            is_dst,
            abbr,
            abbr_len: bytes.len() as u8,
        }
    }

    /// Returns the short abbreviation (`"UTC"`, `"CEST"`, `"EDT"`, ...), if present.
    #[inline]
    pub fn abbr_str(&self) -> &str {
        core::str::from_utf8(&self.abbr[..usize::from(self.abbr_len)]).unwrap_or("")
    }

    /// Writes `±HH:MM` (or `±HH:MM:SS` when sub-minute offsets exist) into `out`.
    pub fn write_iso_offset(&self, out: &mut impl core::fmt::Write) {
        let sign = if self.offset_seconds < 0 { '-' } else { '+' };
        let mag = self.offset_seconds.unsigned_abs();
        let h = mag / 3_600;
        let m = (mag % 3_600) / 60;
        let s = mag % 60;
        if s == 0 {
            let _ = write!(out, "{sign}{h:02}:{m:02}");
        } else {
            let _ = write!(out, "{sign}{h:02}:{m:02}:{s:02}");
        }
    }
}

/// Returns `true` when `time_zone` denotes UTC or is empty (unset).
#[inline]
pub fn is_utc_time_zone(time_zone: &str) -> bool {
    let tz = time_zone.trim();
    tz.is_empty()
        || tz.eq_ignore_ascii_case("UTC")
        || tz.eq_ignore_ascii_case("Z")
        || tz.eq_ignore_ascii_case("Etc/UTC")
        || tz.eq_ignore_ascii_case("Etc/GMT")
        || tz.eq_ignore_ascii_case("GMT")
}

/// Parses fixed offset strings (`+02:00`, `-0400`, `+05`, `UTC+05:30`, `Etc/GMT-2`).
pub fn parse_fixed_offset(raw: &str) -> Option<ResolvedOffset> {
    let s = raw.trim();
    if s.is_empty() || !s.is_ascii() {
        return None;
    }
    if is_utc_time_zone(s) {
        return Some(ResolvedOffset::UTC);
    }
    if let Some(rest) = s
        .strip_prefix("Etc/GMT")
        .or_else(|| s.strip_prefix("etc/gmt"))
    {
        if rest.is_empty() || rest == "0" || rest == "+0" || rest == "-0" {
            return Some(ResolvedOffset::UTC);
        }
        let (sign, digits) = if let Some(d) = rest.strip_prefix('+') {
            (-1i32, d)
        } else {
            (1i32, rest.strip_prefix('-')?)
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let h: i32 = digits.parse().ok()?;
        if h > 14 {
            return None;
        }
        return Some(ResolvedOffset::from_static(sign * h * 3_600, false, ""));
    }

    let body = s
        .strip_prefix("UTC")
        .or_else(|| s.strip_prefix("utc"))
        .or_else(|| s.strip_prefix("GMT"))
        .or_else(|| s.strip_prefix("gmt"))
        .unwrap_or(s);
    if body.len() < 2 {
        return None;
    }
    let sign = match body.as_bytes()[0] {
        b'+' => 1i32,
        b'-' => -1i32,
        _ => return None,
    };
    let rest = &body[1..];
    let (h, m, sec) = if let Some((hs, ms)) = rest.split_once(':') {
        let (ms, ss) = match ms.split_once(':') {
            Some((m_part, s_part)) => (m_part, Some(s_part)),
            None => (ms, None),
        };
        if !(1..=2).contains(&hs.len())
            || ms.len() != 2
            || !hs.bytes().all(|b| b.is_ascii_digit())
            || !ms.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let sec = if let Some(sp) = ss {
            if sp.len() != 2 || !sp.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            sp.parse::<i32>().ok()?
        } else {
            0
        };
        (hs.parse::<i32>().ok()?, ms.parse::<i32>().ok()?, sec)
    } else if rest.len() == 4 && rest.bytes().all(|b| b.is_ascii_digit()) {
        (rest[..2].parse::<i32>().ok()?, rest[2..].parse::<i32>().ok()?, 0)
    } else if (1..=2).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_digit()) {
        (rest.parse::<i32>().ok()?, 0, 0)
    } else {
        return None;
    };
    if h > 18 || m >= 60 || sec >= 60 {
        return None;
    }
    let total = sign * (h * 3_600 + m * 60 + sec);
    if total.abs() > 18 * 3_600 {
        return None;
    }
    Some(ResolvedOffset::from_static(total, false, ""))
}

/// Browser timezone hooks registered by `nativeview-date-text-web` on `wasm32`, keeping core
/// `nativeview-date-text` completely `wasm-bindgen`-free:
/// - `offset_seconds`: zero-string-allocation numeric UTC offset resolver for calendar/boundary math.
/// - `rich`: optional DST/abbreviation resolver consulted only for tooltips on non-builtin zones.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Clone, Copy)]
pub struct WasmTimeZoneResolver {
    /// Zero-string-allocation numeric offset resolver in seconds east of UTC (`|off| <= 18h`).
    pub offset_seconds: fn(&str, i64) -> Option<i32>,
    /// Rich DST/abbreviation resolver consulted only when formatting tooltips for non-builtin zones.
    pub rich: fn(&str, i64) -> Option<ResolvedOffset>,
}

#[cfg(target_arch = "wasm32")]
static WASM_TZ_RESOLVER: std::sync::OnceLock<WasmTimeZoneResolver> = std::sync::OnceLock::new();

#[cfg(all(test, not(target_arch = "wasm32")))]
std::thread_local! {
    static TEST_TZ_RESOLVER: core::cell::Cell<Option<WasmTimeZoneResolver>> = const { core::cell::Cell::new(None) };
}

/// Registers the process-wide browser timezone resolver on `wasm32` (idempotent; first registration wins).
#[cfg(target_arch = "wasm32")]
pub fn register_wasm_time_zone_resolver(resolver: WasmTimeZoneResolver) {
    let _ = WASM_TZ_RESOLVER.set(resolver);
}

#[cfg(any(target_arch = "wasm32", test))]
#[inline]
fn active_external_resolver() -> Option<WasmTimeZoneResolver> {
    #[cfg(target_arch = "wasm32")]
    {
        WASM_TZ_RESOLVER.get().copied()
    }
    #[cfg(all(test, not(target_arch = "wasm32")))]
    {
        TEST_TZ_RESOLVER.with(core::cell::Cell::get)
    }
}

/// Fast-path UTC offset resolution in seconds east of UTC (zero JS string allocation on `wasm32`).
#[inline]
pub(crate) fn resolve_time_zone_offset_seconds(time_zone: &str, epoch_s: i64) -> i32 {
    let tz = time_zone.trim();
    if is_utc_time_zone(tz) {
        return 0;
    }
    if let Some(fixed) = parse_fixed_offset(tz) {
        return fixed.offset_seconds;
    }
    #[cfg(unix)]
    {
        if tz.eq_ignore_ascii_case("local") || tz.eq_ignore_ascii_case("system") {
            if let Some(off) = crate::tz_unix::resolve_local(epoch_s) {
                return off.offset_seconds;
            }
            return 0;
        }
        if let Some(off) = crate::tz_unix::resolve_iana(tz, epoch_s) {
            return off.offset_seconds;
        }
    }
    #[cfg(any(target_arch = "wasm32", test))]
    if let Some(resolver) = active_external_resolver()
        && let Some(off) = (resolver.offset_seconds)(tz, epoch_s)
        && off.abs() <= 18 * 3_600
    {
        return off;
    }
    if let Some(off) = builtin_iana_offset(tz, epoch_s) {
        return off.offset_seconds;
    }
    0
}

/// Classifies whether an instant at `total_secs` with English `Intl.DateTimeFormat` `long`
/// timezone name `long_name` is in DST, given seasonal quarter samples `(offset_secs, long_name)`.
///
/// Mirrors `nativeview_i18n`'s classification precedence across positive DST (`London`),
/// negative DST (`Dublin`), Ramadan numeric reductions (`Casablanca`), and numeric positive DST.
pub fn classify_intl_dst(total_secs: i32, long_name: &str, samples: &[(i32, &str)]) -> bool {
    if long_name.contains("Daylight") || long_name.contains("Summer") {
        return true;
    }
    if long_name.contains("Standard") {
        return false;
    }
    let mut min_off = total_secs;
    let mut max_off = total_secs;
    for &(off, _) in samples {
        min_off = min_off.min(off);
        max_off = max_off.max(off);
    }
    if min_off == max_off {
        return false;
    }
    if samples.iter().any(|&(off, ln)| off == max_off && (ln.contains("Daylight") || ln.contains("Summer"))) {
        return total_secs > min_off;
    }
    let any_max_std = samples.iter().any(|&(off, ln)| off == max_off && ln.contains("Standard"));
    let any_min_std = samples.iter().any(|&(off, ln)| off == min_off && ln.contains("Standard"));
    if any_max_std && !any_min_std {
        return total_secs < max_off;
    }
    if any_min_std && !any_max_std {
        return total_secs > min_off;
    }
    let at_max = samples.iter().filter(|&&(off, _)| off == max_off).count();
    let at_min = samples.iter().filter(|&&(off, _)| off == min_off).count();
    if at_max >= 3 && at_min <= 1 {
        total_secs < max_off
    } else {
        total_secs > min_off
    }
}

/// Resolves `time_zone` at Unix `epoch_s` including DST flag and short abbreviation.
///
/// Resolution order:
/// 1. UTC aliases (`""`, `"UTC"`, `"Z"`, `"Etc/UTC"`, `"GMT"`).
/// 2. Fixed ISO-8601 offsets (`"+05:30"`, `"-04:00"`, `"UTC+2"`).
/// 3. On Unix (`#[cfg(unix)]`): host `/etc/localtime` for `"local"`/`"system"` and system TZif
///    database (`/usr/share/zoneinfo`) with full historical transitions and POSIX continuation rules.
/// 4. On Web/WASM (`#[cfg(target_arch = "wasm32")]`): registered browser `Intl.DateTimeFormat` /
///    `Date.getTimezoneOffset` resolver (`register_wasm_time_zone_resolver`) when present, preserving
///    matching builtin canonical abbreviations (`CEST`, `EDT`, ...) over numeric `GMT±...` strings.
/// 5. Builtin curated IANA rules (EU, US/Canada, Australia/Lord Howe, NZ, India/Nepal, East Asia).
pub fn resolve_time_zone_offset(time_zone: &str, epoch_s: i64) -> ResolvedOffset {
    let tz = time_zone.trim();
    if is_utc_time_zone(tz) {
        return ResolvedOffset::UTC;
    }
    if let Some(fixed) = parse_fixed_offset(tz) {
        return fixed;
    }
    #[cfg(unix)]
    {
        if tz.eq_ignore_ascii_case("local") || tz.eq_ignore_ascii_case("system") {
            if let Some(off) = crate::tz_unix::resolve_local(epoch_s) {
                return off;
            }
            return ResolvedOffset::UTC;
        }
        if let Some(off) = crate::tz_unix::resolve_iana(tz, epoch_s) {
            return off;
        }
    }
    #[cfg(any(target_arch = "wasm32", test))]
    if let Some(resolver) = active_external_resolver()
        && let Some(off_s) = (resolver.offset_seconds)(tz, epoch_s)
        && off_s.abs() <= 18 * 3_600
    {
        // Zero-string-alloc path for all builtin IANA zones whose offset matches browser Intl
        // (e.g. Berlin June `+7200` -> `CEST`, `is_dst: true`, never overridden by `GMT+2`).
        if let Some(builtin) = builtin_iana_offset(tz, epoch_s)
            && builtin.offset_seconds == off_s
        {
            return builtin;
        }
        if let Some(rich) = (resolver.rich)(tz, epoch_s)
            && rich.offset_seconds == off_s
        {
            if is_non_canonical_abbr(rich.abbr_str()) {
                return ResolvedOffset::from_static(off_s, rich.is_dst, "");
            }
            return rich;
        }
        return ResolvedOffset::from_static(off_s, false, "");
    }
    if let Some(off) = builtin_iana_offset(tz, epoch_s) {
        return off;
    }
    ResolvedOffset::UTC
}

/// Converts Unix `epoch_s` into local civil components `(year, month, day, hour, minute, second)`
/// using the zero-string-alloc numeric offset path (for callers that discard DST/abbr metadata).
#[inline]
pub(crate) fn zoned_civil_components(epoch_s: i64, time_zone: &str) -> (i64, u32, u32, u32, u32, u32) {
    let off_s = resolve_time_zone_offset_seconds(time_zone, epoch_s);
    utc_components(epoch_s.saturating_add(i64::from(off_s)))
}

/// Converts Unix `epoch_s` into local civil components `(year, month, day, hour, minute, second, offset)`
/// in `time_zone` without signed overflow across the full `i64` range.
#[inline]
pub fn zoned_components(epoch_s: i64, time_zone: &str) -> (i64, u32, u32, u32, u32, u32, ResolvedOffset) {
    let off = resolve_time_zone_offset(time_zone, epoch_s);
    let local_s = epoch_s.saturating_add(i64::from(off.offset_seconds));
    let (y, m, d, h, min, s) = utc_components(local_s);
    (y, m, d, h, min, s, off)
}

/// Converts `(year, month, day, hour, minute, second)` in UTC to Unix epoch seconds using `i128`
/// intermediate math so extreme proleptic years never overflow.
pub(crate) const fn epoch_from_utc_ymd_hms_i128(
    year: i128,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> i128 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i128;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + (day as i128) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + (hour as i128) * 3_600 + (minute as i128) * 60 + (second as i128)
}

/// Returns local civil days since Unix epoch (`floor((epoch_s + offset) / 86400)`).
#[inline]
pub(crate) fn local_unix_days(epoch_s: i64, time_zone: &str) -> i128 {
    let off_s = resolve_time_zone_offset_seconds(time_zone, epoch_s);
    (i128::from(epoch_s) + i128::from(off_s)).div_euclid(86_400)
}

/// Finds the first UTC epoch second of civil `(year, month, day)` in `time_zone` without
/// oscillation even across midnight-skipping DST transitions (e.g. spring-forward at `00:00`).
pub(crate) fn local_midnight_epoch_s(year: i64, month: u32, day: u32, time_zone: &str) -> i128 {
    let wall_utc = epoch_from_utc_ymd_hms_i128(i128::from(year), month, day, 0, 0, 0);
    let target_day = wall_utc.div_euclid(86_400);
    let clamped1 = wall_utc.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
    let off1 = resolve_time_zone_offset_seconds(time_zone, clamped1);
    let cand1 = wall_utc - i128::from(off1);
    let clamped2 = cand1.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
    let off2 = resolve_time_zone_offset_seconds(time_zone, clamped2);
    if off1 == off2 {
        return cand1;
    }
    let cand2 = wall_utc - i128::from(off2);
    let clamped3 = cand2.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
    if local_unix_days(clamped3, time_zone) == target_day {
        cand2
    } else if local_unix_days(clamped2, time_zone) == target_day {
        // Midnight (`00:00`) itself was skipped by a spring-forward gap: `cand1` is the first
        // existing instant on `target_day`.
        cand1
    } else {
        cand2
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DstSpec {
    pub(crate) start_m: u8,
    pub(crate) start_w: u8,
    pub(crate) start_d: u8,
    pub(crate) start_sec: i32,
    pub(crate) end_m: u8,
    pub(crate) end_w: u8,
    pub(crate) end_d: u8,
    pub(crate) end_sec: i32,
    /// `true` when transitions are specified in UTC (EU); `false` when in local wall clock.
    pub(crate) utc_anchored: bool,
}

#[derive(Clone, Copy)]
struct BuiltinRule {
    id: &'static str,
    std_off: i32,
    std_abbr: &'static str,
    dst_off: i32,
    dst_abbr: &'static str,
    dst: Option<DstSpec>,
}

const EU_DST: Option<DstSpec> = Some(DstSpec {
    start_m: 3, start_w: 5, start_d: 0, start_sec: 3_600,
    end_m: 10, end_w: 5, end_d: 0, end_sec: 3_600,
    utc_anchored: true,
});
const US_DST: Option<DstSpec> = Some(DstSpec {
    start_m: 3, start_w: 2, start_d: 0, start_sec: 7_200,
    end_m: 11, end_w: 1, end_d: 0, end_sec: 7_200,
    utc_anchored: false,
});
/// Australia mainland (Sydney, Melbourne, Adelaide, Hobart): Oct 1st Sun 02:00 STD -> Apr 1st Sun 03:00 DST.
const AU_MAINLAND_DST: Option<DstSpec> = Some(DstSpec {
    start_m: 10, start_w: 1, start_d: 0, start_sec: 7_200,
    end_m: 4, end_w: 1, end_d: 0, end_sec: 10_800,
    utc_anchored: false,
});
/// Australia/Lord_Howe (30m DST): Oct 1st Sun 02:00 STD -> Apr 1st Sun 02:00 DST.
const AU_LORD_HOWE_DST: Option<DstSpec> = Some(DstSpec {
    start_m: 10, start_w: 1, start_d: 0, start_sec: 7_200,
    end_m: 4, end_w: 1, end_d: 0, end_sec: 7_200,
    utc_anchored: false,
});
const NZ_DST: Option<DstSpec> = Some(DstSpec {
    start_m: 9, start_w: 5, start_d: 0, start_sec: 7_200,
    end_m: 4, end_w: 1, end_d: 0, end_sec: 10_800,
    utc_anchored: false,
});

const BUILTIN_ZONES: &[BuiltinRule] = &[
    BuiltinRule { id: "Europe/London", std_off: 0, std_abbr: "GMT", dst_off: 3_600, dst_abbr: "BST", dst: EU_DST },
    BuiltinRule { id: "Europe/Berlin", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Paris", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Zurich", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Amsterdam", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Madrid", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Rome", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Stockholm", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Warsaw", std_off: 3_600, std_abbr: "CET", dst_off: 7_200, dst_abbr: "CEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Athens", std_off: 7_200, std_abbr: "EET", dst_off: 10_800, dst_abbr: "EEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Helsinki", std_off: 7_200, std_abbr: "EET", dst_off: 10_800, dst_abbr: "EEST", dst: EU_DST },
    BuiltinRule { id: "Europe/Istanbul", std_off: 10_800, std_abbr: "TRT", dst_off: 10_800, dst_abbr: "TRT", dst: None },
    BuiltinRule { id: "America/St_Johns", std_off: -12_600, std_abbr: "NST", dst_off: -9_000, dst_abbr: "NDT", dst: US_DST },
    BuiltinRule { id: "America/New_York", std_off: -18_000, std_abbr: "EST", dst_off: -14_400, dst_abbr: "EDT", dst: US_DST },
    BuiltinRule { id: "America/Toronto", std_off: -18_000, std_abbr: "EST", dst_off: -14_400, dst_abbr: "EDT", dst: US_DST },
    BuiltinRule { id: "America/Chicago", std_off: -21_600, std_abbr: "CST", dst_off: -18_000, dst_abbr: "CDT", dst: US_DST },
    BuiltinRule { id: "America/Denver", std_off: -25_200, std_abbr: "MST", dst_off: -21_600, dst_abbr: "MDT", dst: US_DST },
    BuiltinRule { id: "America/Los_Angeles", std_off: -28_800, std_abbr: "PST", dst_off: -25_200, dst_abbr: "PDT", dst: US_DST },
    BuiltinRule { id: "America/Vancouver", std_off: -28_800, std_abbr: "PST", dst_off: -25_200, dst_abbr: "PDT", dst: US_DST },
    BuiltinRule { id: "America/Phoenix", std_off: -25_200, std_abbr: "MST", dst_off: -25_200, dst_abbr: "MST", dst: None },
    BuiltinRule { id: "America/Sao_Paulo", std_off: -10_800, std_abbr: "BRT", dst_off: -10_800, dst_abbr: "BRT", dst: None },
    BuiltinRule { id: "Asia/Dubai", std_off: 14_400, std_abbr: "GST", dst_off: 14_400, dst_abbr: "GST", dst: None },
    BuiltinRule { id: "Asia/Kolkata", std_off: 19_800, std_abbr: "IST", dst_off: 19_800, dst_abbr: "IST", dst: None },
    BuiltinRule { id: "Asia/Kathmandu", std_off: 20_700, std_abbr: "NPT", dst_off: 20_700, dst_abbr: "NPT", dst: None },
    BuiltinRule { id: "Asia/Singapore", std_off: 28_800, std_abbr: "SGT", dst_off: 28_800, dst_abbr: "SGT", dst: None },
    BuiltinRule { id: "Asia/Shanghai", std_off: 28_800, std_abbr: "CST", dst_off: 28_800, dst_abbr: "CST", dst: None },
    BuiltinRule { id: "Asia/Hong_Kong", std_off: 28_800, std_abbr: "HKT", dst_off: 28_800, dst_abbr: "HKT", dst: None },
    BuiltinRule { id: "Asia/Tokyo", std_off: 32_400, std_abbr: "JST", dst_off: 32_400, dst_abbr: "JST", dst: None },
    BuiltinRule { id: "Asia/Seoul", std_off: 32_400, std_abbr: "KST", dst_off: 32_400, dst_abbr: "KST", dst: None },
    BuiltinRule { id: "Australia/Sydney", std_off: 36_000, std_abbr: "AEST", dst_off: 39_600, dst_abbr: "AEDT", dst: AU_MAINLAND_DST },
    BuiltinRule { id: "Australia/Melbourne", std_off: 36_000, std_abbr: "AEST", dst_off: 39_600, dst_abbr: "AEDT", dst: AU_MAINLAND_DST },
    BuiltinRule { id: "Australia/Adelaide", std_off: 34_200, std_abbr: "ACST", dst_off: 37_800, dst_abbr: "ACDT", dst: AU_MAINLAND_DST },
    BuiltinRule { id: "Australia/Lord_Howe", std_off: 37_800, std_abbr: "+1030", dst_off: 39_600, dst_abbr: "+11", dst: AU_LORD_HOWE_DST },
    BuiltinRule { id: "Pacific/Auckland", std_off: 43_200, std_abbr: "NZST", dst_off: 46_800, dst_abbr: "NZDT", dst: NZ_DST },
];

fn nth_dow_day_i128(year: i128, month: u8, week: u8, dow: u8) -> u32 {
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let dim: u32 = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap { 29 } else { 28 },
        _ => 30,
    };
    let first_days = epoch_from_utc_ymd_hms_i128(year, u32::from(month), 1, 0, 0, 0).div_euclid(86_400);
    let first_dow = (first_days + 4).rem_euclid(7) as u32;
    let target_dow = u32::from(dow);
    let offset = (target_dow + 7 - first_dow) % 7;
    if week >= 5 {
        let mut d = 1 + offset;
        while d + 7 <= dim {
            d += 7;
        }
        d
    } else {
        1 + offset + u32::from(week.saturating_sub(1)) * 7
    }
}

pub(crate) fn eval_dst_spec(spec: DstSpec, std_off: i32, dst_off: i32, epoch_s: i64) -> bool {
    let (year_i64, _, _, _, _, _) = utc_components(epoch_s);
    let year = i128::from(year_i64);
    let s_day = nth_dow_day_i128(year, spec.start_m, spec.start_w, spec.start_d);
    let e_day = nth_dow_day_i128(year, spec.end_m, spec.end_w, spec.end_d);
    let start_base = epoch_from_utc_ymd_hms_i128(year, u32::from(spec.start_m), s_day, 0, 0, 0)
        + i128::from(spec.start_sec);
    let end_base = epoch_from_utc_ymd_hms_i128(year, u32::from(spec.end_m), e_day, 0, 0, 0)
        + i128::from(spec.end_sec);
    let start_utc = if spec.utc_anchored { start_base } else { start_base - i128::from(std_off) };
    let end_utc = if spec.utc_anchored { end_base } else { end_base - i128::from(dst_off) };
    let ep = i128::from(epoch_s);
    if start_utc < end_utc {
        ep >= start_utc && ep < end_utc
    } else {
        ep >= start_utc || ep < end_utc
    }
}

fn builtin_iana_offset(id: &str, epoch_s: i64) -> Option<ResolvedOffset> {
    let rule = BUILTIN_ZONES.iter().find(|r| r.id == id)?;
    let Some(spec) = rule.dst else {
        return Some(ResolvedOffset::from_static(rule.std_off, false, rule.std_abbr));
    };
    if eval_dst_spec(spec, rule.std_off, rule.dst_off, epoch_s) {
        Some(ResolvedOffset::from_static(rule.dst_off, true, rule.dst_abbr))
    } else {
        Some(ResolvedOffset::from_static(rule.std_off, false, rule.std_abbr))
    }
}

#[cfg(test)]
mod abbr_tests {
    use super::{ResolvedOffset, classify_intl_dst, is_non_canonical_abbr};

    #[test]
    fn rejects_non_canonical_numeric_and_overlong_abbreviations_without_truncation() {
        assert!(is_non_canonical_abbr("") && is_non_canonical_abbr("GMT+2"));
        assert!(is_non_canonical_abbr("GMT+10:30") && is_non_canonical_abbr("GMT+12:45"));
        assert!(is_non_canonical_abbr("UTC-04:00"));
        assert!(!is_non_canonical_abbr("CEST") && !is_non_canonical_abbr("GMT") && !is_non_canonical_abbr("UTC"));
        assert_eq!(ResolvedOffset::from_static(37_800, false, "GMT+10:30").abbr_str(), "");
        assert_eq!(ResolvedOffset::from_static(45_900, false, "GMT+12:45").abbr_str(), "");
        assert_eq!(ResolvedOffset::from_static(7_200, true, "CEST").abbr_str(), "CEST");
    }

    #[test]
    fn classifies_london_dublin_casablanca_and_numeric_dst_consistently() {
        let london = [(0, "Greenwich Mean Time"), (3_600, "British Summer Time"), (3_600, "British Summer Time"), (3_600, "British Summer Time")];
        assert!(!classify_intl_dst(0, "Greenwich Mean Time", &london) && classify_intl_dst(3_600, "British Summer Time", &london));
        let dublin = [(0, "Greenwich Mean Time"), (3_600, "Irish Standard Time"), (3_600, "Irish Standard Time"), (3_600, "Irish Standard Time")];
        assert!(classify_intl_dst(0, "Greenwich Mean Time", &dublin) && !classify_intl_dst(3_600, "Irish Standard Time", &dublin));
        let casa = [(3_600, "GMT+01:00"), (3_600, "GMT+01:00"), (3_600, "GMT+01:00"), (3_600, "GMT+01:00")];
        assert!(classify_intl_dst(0, "GMT", &casa) && !classify_intl_dst(3_600, "GMT+01:00", &casa));
        let num_pos = [(3_600, "GMT+01:00"), (7_200, "GMT+02:00"), (7_200, "GMT+02:00"), (3_600, "GMT+01:00")];
        assert!(!classify_intl_dst(3_600, "GMT+01:00", &num_pos) && classify_intl_dst(7_200, "GMT+02:00", &num_pos));
        let mixed = [(0, "Example Standard Time"), (3_600, "GMT+01:00"), (3_600, "GMT+01:00"), (3_600, "GMT+01:00")];
        assert!(!classify_intl_dst(0, "Example Standard Time", &mixed) && classify_intl_dst(3_600, "GMT+01:00", &mixed));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn calendar_and_scheduling_callers_use_numeric_offset_hook_never_rich_hook() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use super::{WasmTimeZoneResolver, resolve_time_zone_offset};
        static OFF_CALLS: AtomicUsize = AtomicUsize::new(0);
        static RICH_CALLS: AtomicUsize = AtomicUsize::new(0);
        fn mock_off(tz: &str, _ep: i64) -> Option<i32> {
            (tz == "Test/Dublin").then(|| { OFF_CALLS.fetch_add(1, Ordering::Relaxed); 3_600 })
        }
        fn mock_rich(tz: &str, _ep: i64) -> Option<ResolvedOffset> {
            (tz == "Test/Dublin").then(|| {
                RICH_CALLS.fetch_add(1, Ordering::Relaxed);
                ResolvedOffset::from_static(3_600, false, "IST")
            })
        }
        super::TEST_TZ_RESOLVER.with(|c| c.set(Some(WasmTimeZoneResolver { offset_seconds: mock_off, rich: mock_rich })));
        let mut buf = crate::StackTextBuf::new();
        crate::DateText::format_into_with_options(0, 1_781_526_600, crate::DateTextMode::Time, crate::RelativeTimestampStyle::Compact, "Test/Dublin", "en-US", "", 1_781_526_600, &mut buf);
        assert_eq!(buf.as_str(), "13:30");
        buf.clear();
        crate::DateText::format_into_with_options(0, 1_781_526_600, crate::DateTextMode::Date, crate::RelativeTimestampStyle::Compact, "Test/Dublin", "en-US", "", 1_781_526_600, &mut buf);
        assert_eq!(buf.as_str(), "2026-06-15");
        buf.clear();
        crate::format_natural_relative_into(1_781_526_600 - 5 * 86_400, 1_781_526_600, "Test/Dublin", "en-US", &mut buf);
        assert_eq!(buf.as_str(), "Jun 10");
        let _ = crate::next_date_text_change_ms_with_options(0, 1_781_526_600 - 5 * 86_400, crate::DateTextMode::Relative, crate::RelativeTimestampStyle::Natural, "Test/Dublin", true, 1_781_526_600 * 1_000);
        assert!(OFF_CALLS.load(Ordering::Relaxed) >= 4 && RICH_CALLS.load(Ordering::Relaxed) == 0);
        // Tooltip & public `resolve_time_zone_offset` DO consult the rich hook for non-builtin zones.
        let resolved = resolve_time_zone_offset("Test/Dublin", 1_781_526_600);
        assert_eq!((resolved.offset_seconds, resolved.abbr_str()), (3_600, "IST"));
        assert_eq!(RICH_CALLS.load(Ordering::Relaxed), 1);
        super::TEST_TZ_RESOLVER.with(|c| c.set(None));
    }
}
