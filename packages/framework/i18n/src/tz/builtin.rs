//! Curated pure-Rust IANA timezone rule table backed by modern proleptic POSIX TZ strings.
//!
//! Used **only** as the fallback when OS/browser timezone databases (Apple CoreFoundation,
//! Windows `icu.dll`, Android `android.icu`, browser `Intl`, or Unix `/usr/share/zoneinfo`
//! TZif historical tables) are unavailable (for example minimal containers, SSR without
//! zoneinfo, or `wasm32` without `web-dom`). Historical pre-modern rule changes are served
//! by the OS/TZif databases whenever present.

use super::posix::{PosixTzRule, TzAbbr};

/// `(canonical_iana_id, posix_tz_rule)` table sorted alphabetically by IANA ID.
///
/// Note: `Africa/Casablanca` observes annual Ramadan UTC+0/UTC+1 shifts which cannot be expressed
/// in a static POSIX rule; OS TZif / CoreFoundation / ICU / `Intl` serve those historical/annual
/// shifts whenever available, with `<+01>-1` used only in minimal-container fallback mode.
const BUILTIN_ZONES: &[(&str, &str)] = &[
    ("Africa/Accra", "GMT0"),
    ("Africa/Addis_Ababa", "EAT-3"),
    ("Africa/Algiers", "CET-1"),
    ("Africa/Cairo", "EET-2EEST,M4.5.5/0,M10.5.4/24"),
    ("Africa/Casablanca", "<+01>-1"),
    ("Africa/Johannesburg", "SAST-2"),
    ("Africa/Lagos", "WAT-1"),
    ("Africa/Nairobi", "EAT-3"),
    ("Africa/Tunis", "CET-1"),
    ("America/Anchorage", "AKST9AKDT,M3.2.0,M11.1.0"),
    ("America/Argentina/Buenos_Aires", "<-03>3"),
    ("America/Bogota", "<-05>5"),
    ("America/Caracas", "<-04>4"),
    ("America/Chicago", "CST6CDT,M3.2.0,M11.1.0"),
    ("America/Denver", "MST7MDT,M3.2.0,M11.1.0"),
    ("America/Halifax", "AST4ADT,M3.2.0,M11.1.0"),
    ("America/Havana", "CST5CDT,M3.2.0/0,M11.1.0/1"),
    ("America/Lima", "<-05>5"),
    ("America/Los_Angeles", "PST8PDT,M3.2.0,M11.1.0"),
    ("America/Mexico_City", "CST6"),
    ("America/New_York", "EST5EDT,M3.2.0,M11.1.0"),
    ("America/Phoenix", "MST7"),
    ("America/Santiago", "<-04>4<-03>,M9.1.6/24,M4.1.6/24"),
    ("America/Sao_Paulo", "<-03>3"),
    ("America/St_Johns", "NST3:30NDT,M3.2.0,M11.1.0"),
    ("America/Toronto", "EST5EDT,M3.2.0,M11.1.0"),
    ("America/Vancouver", "PST8PDT,M3.2.0,M11.1.0"),
    ("Asia/Almaty", "<+05>-5"),
    ("Asia/Amman", "<+03>-3"),
    ("Asia/Baghdad", "<+03>-3"),
    ("Asia/Bahrain", "<+03>-3"),
    ("Asia/Bangkok", "<+07>-7"),
    ("Asia/Beirut", "EET-2EEST,M3.5.0/0,M10.5.0/0"),
    ("Asia/Colombo", "<+0530>-5:30"),
    ("Asia/Dhaka", "<+06>-6"),
    ("Asia/Dubai", "<+04>-4"),
    ("Asia/Ho_Chi_Minh", "<+07>-7"),
    ("Asia/Hong_Kong", "HKT-8"),
    ("Asia/Jakarta", "WIB-7"),
    ("Asia/Jerusalem", "IST-2IDT,M3.4.4/26,M10.5.0"),
    ("Asia/Karachi", "PKT-5"),
    ("Asia/Kathmandu", "<+0545>-5:45"),
    ("Asia/Kolkata", "IST-5:30"),
    ("Asia/Kuwait", "<+03>-3"),
    ("Asia/Manila", "PST-8"),
    ("Asia/Riyadh", "<+03>-3"),
    ("Asia/Seoul", "KST-9"),
    ("Asia/Shanghai", "CST-8"),
    ("Asia/Singapore", "<+08>-8"),
    ("Asia/Taipei", "CST-8"),
    ("Asia/Tehran", "<+0330>-3:30"),
    ("Asia/Tokyo", "JST-9"),
    ("Atlantic/Azores", "<-01>1<+00>,M3.5.0/0,M10.5.0/1"),
    ("Atlantic/Reykjavik", "GMT0"),
    ("Australia/Adelaide", "ACST-9:30ACDT,M10.1.0,M4.1.0/3"),
    ("Australia/Brisbane", "AEST-10"),
    ("Australia/Darwin", "ACST-9:30"),
    ("Australia/Hobart", "AEST-10AEDT,M10.1.0,M4.1.0/3"),
    ("Australia/Lord_Howe", "<+1030>-10:30<+11>-11,M10.1.0,M4.1.0"),
    ("Australia/Melbourne", "AEST-10AEDT,M10.1.0,M4.1.0/3"),
    ("Australia/Perth", "AWST-8"),
    ("Australia/Sydney", "AEST-10AEDT,M10.1.0,M4.1.0/3"),
    ("Etc/GMT", "GMT0"),
    ("Etc/UTC", "UTC0"),
    ("Europe/Amsterdam", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Athens", "EET-2EEST,M3.5.0/3,M10.5.0/4"),
    ("Europe/Berlin", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Brussels", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Bucharest", "EET-2EEST,M3.5.0/3,M10.5.0/4"),
    ("Europe/Budapest", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Copenhagen", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Dublin", "IST-1GMT0,M10.5.0,M3.5.0/1"),
    ("Europe/Helsinki", "EET-2EEST,M3.5.0/3,M10.5.0/4"),
    ("Europe/Istanbul", "<+03>-3"),
    ("Europe/Kyiv", "EET-2EEST,M3.5.0/3,M10.5.0/4"),
    ("Europe/Lisbon", "WET0WEST,M3.5.0/1,M10.5.0"),
    ("Europe/London", "GMT0BST,M3.5.0/1,M10.5.0"),
    ("Europe/Madrid", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Moscow", "MSK-3"),
    ("Europe/Oslo", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Paris", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Prague", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Rome", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Stockholm", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Vienna", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Warsaw", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("Europe/Zurich", "CET-1CEST,M3.5.0,M10.5.0/3"),
    ("GMT", "GMT0"),
    ("Pacific/Auckland", "NZST-12NZDT,M9.5.0,M4.1.0/3"),
    ("Pacific/Chatham", "<+1245>-12:45<+1345>,M9.5.0/2:45,M4.1.0/3:45"),
    ("Pacific/Fiji", "<+12>-12"),
    ("Pacific/Honolulu", "HST10"),
    ("Pacific/Kiritimati", "<+14>-14"),
    ("Pacific/Midway", "SST11"),
    ("Pacific/Samoa", "SST11"),
    ("UTC", "UTC0"),
];

/// Resolves well-known IANA aliases (`US/Eastern`, `Asia/Calcutta`, `Europe/Kiev`, ...)
/// to their canonical IANA identifier.
pub(crate) fn canonical_alias(id: &str) -> &str {
    match id {
        "US/Eastern" => "America/New_York",
        "US/Central" => "America/Chicago",
        "US/Mountain" => "America/Denver",
        "US/Pacific" => "America/Los_Angeles",
        "US/Hawaii" => "Pacific/Honolulu",
        "US/Alaska" => "America/Anchorage",
        "Asia/Calcutta" => "Asia/Kolkata",
        "Asia/Saigon" => "Asia/Ho_Chi_Minh",
        "Asia/Katmandu" => "Asia/Kathmandu",
        "Europe/Kiev" => "Europe/Kyiv",
        "Australia/ACT" | "Australia/Canberra" => "Australia/Sydney",
        "Australia/LHI" => "Australia/Lord_Howe",
        "NZ" => "Pacific/Auckland",
        "Japan" => "Asia/Tokyo",
        "PRC" => "Asia/Shanghai",
        "ROK" => "Asia/Seoul",
        "GB" | "GB-Eire" => "Europe/London",
        "Z" | "Zulu" | "Etc/UCT" | "UCT" => "UTC",
        "Etc/GMT+0" | "Etc/GMT-0" | "Etc/GMT0" | "Greenwich" => "GMT",
        other => other,
    }
}

/// Evaluates `Etc/GMT+N` / `Etc/GMT-N` (note POSIX inverted sign: `Etc/GMT-5` = UTC+5, `Etc/GMT+5` = UTC-5).
pub(crate) fn etc_gmt_offset(id: &str) -> Option<(i32, TzAbbr)> {
    let rest = id.strip_prefix("Etc/GMT")?;
    if rest.is_empty() {
        return Some((0, TzAbbr::from_str("GMT")));
    }
    let (sign_east, digits) = if let Some(d) = rest.strip_prefix('+') {
        (-1i32, d)
    } else {
        (1i32, rest.strip_prefix('-')?)
    };
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours = digits.parse::<i32>().ok()?;
    if (sign_east < 0 && hours > 12) || (sign_east > 0 && hours > 14) {
        return None;
    }
    let secs = hours * 3_600 * sign_east;
    let abbr = if hours == 0 {
        TzAbbr::from_str("GMT")
    } else {
        let mut buf = *b"+00";
        if sign_east < 0 {
            buf[0] = b'-';
        }
        buf[1] = b'0' + (hours / 10) as u8;
        buf[2] = b'0' + (hours % 10) as u8;
        TzAbbr::from_str(core::str::from_utf8(&buf).unwrap_or("GMT"))
    };
    Some((secs, abbr))
}

/// Looks up the builtin POSIX TZ rule for an IANA timezone ID (zero heap allocations).
pub(crate) fn lookup_builtin_rule(id: &str) -> Option<PosixTzRule> {
    if let Some((secs, abbr)) = etc_gmt_offset(id) {
        return Some(PosixTzRule {
            std_abbr: abbr,
            std_offset: secs,
            dst: None,
        });
    }
    let canon = canonical_alias(id);
    let idx = BUILTIN_ZONES.binary_search_by_key(&canon, |&(k, _)| k).ok()?;
    PosixTzRule::parse(BUILTIN_ZONES[idx].1)
}

/// Returns `true` when `id` is present in the builtin IANA table (or is a valid `Etc/GMT±N` zone).
pub(crate) fn is_builtin_zone(id: &str) -> bool {
    if etc_gmt_offset(id).is_some() {
        return true;
    }
    let canon = canonical_alias(id);
    BUILTIN_ZONES.binary_search_by_key(&canon, |&(k, _)| k).is_ok()
}

/// Returns a sorted list of all builtin canonical IANA timezone identifiers.
pub(crate) fn builtin_zone_list() -> Vec<String> {
    BUILTIN_ZONES
        .iter()
        .map(|&(id, _)| id.to_owned())
        .collect()
}
