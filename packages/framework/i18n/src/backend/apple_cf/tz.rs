//! Apple `CoreFoundation` timezone, DST offset, zoned date-time, skeleton, and
//! locale-aware collation helpers (`CFTimeZone`, `CFDateFormatter`, `CFStringCompare`).

use std::cmp::Ordering;

use crate::collate::{CaseFirst, CollationOptions, CollationSensitivity};
use crate::format::{DateStyle, TimeStyle};
use crate::locale::LocaleId;
use crate::tz::ZonedDateTime;

use super::cache::with_locale;
use super::ffi::{
    CF_COMPARE_CASE_INSENSITIVE, CF_COMPARE_DIACRITIC_INSENSITIVE, CF_COMPARE_NUMERICALLY,
    CF_DATE_STYLE_LONG, CF_DATE_STYLE_MEDIUM, CF_DATE_STYLE_NONE, CF_DATE_STYLE_SHORT,
    CFArrayGetCount, CFArrayGetValueAtIndex, CFDateFormatterCreate,
    CFDateFormatterCreateDateFormatFromTemplate, CFDateFormatterCreateStringWithAbsoluteTime,
    CFDateFormatterSetFormat, CFDateFormatterSetProperty, CFStringCompareWithOptionsAndLocale,
    CFStringGetLength, CFTimeZoneCopyAbbreviation, CFTimeZoneCopyKnownNames, CFTimeZoneCopySystem,
    CFTimeZoneCreateWithName, CFTimeZoneCreateWithTimeIntervalFromGMT, CFTimeZoneGetName,
    CFTimeZoneGetSecondsFromGMT, CFTimeZoneIsDaylightSavingTime, CfIndex, CfRange, CfRef,
    append_cf_string, cf_string_from_bytes, kCFAllocatorDefault, kCFDateFormatterTimeZone,
};

/// Seconds between Unix epoch (`1970-01-01`) and Apple CoreFoundation reference date (`2001-01-01`).
const UNIX_TO_APPLE_EPOCH_SECS: f64 = 978_307_200.0;

#[inline]
fn unix_to_apple_abs(epoch_s: i64) -> f64 {
    (epoch_s as f64) - UNIX_TO_APPLE_EPOCH_SECS
}

/// Queries the active macOS/iOS system IANA timezone via `CFTimeZoneCopySystem`.
pub(crate) fn system_time_zone() -> Option<String> {
    // SAFETY: `CFTimeZoneCopySystem` returns an owned `+1` `CFTimeZoneRef` per Copy rule.
    let tz = unsafe { CfRef::from_create(CFTimeZoneCopySystem()) }?;
    // SAFETY: `tz` is valid; `CFTimeZoneGetName` returns a borrowed `CFStringRef`.
    let name = unsafe { CfRef::retain_borrowed(CFTimeZoneGetName(tz.as_ptr())) }?;
    let mut out = String::with_capacity(32);
    append_cf_string(&name, &mut out).then_some(out)
}

/// Lists all known IANA timezone identifiers via `CFTimeZoneCopyKnownNames`.
pub(crate) fn list_time_zones() -> Option<Vec<String>> {
    // SAFETY: `CFTimeZoneCopyKnownNames` returns an owned `+1` `CFArrayRef` of `CFStringRef`s.
    let arr = unsafe { CfRef::from_create(CFTimeZoneCopyKnownNames()) }?;
    // SAFETY: `arr` is a valid `CFArrayRef`.
    let count = unsafe { CFArrayGetCount(arr.as_ptr()) };
    if count <= 0 {
        return None;
    }
    let mut out = Vec::with_capacity(count as usize);
    for idx in 0..count {
        // SAFETY: `idx` is within `0..count` for `arr`; value is a borrowed `CFStringRef`.
        let Some(item) = (unsafe { CfRef::retain_borrowed(CFArrayGetValueAtIndex(arr.as_ptr(), idx)) }) else {
            continue;
        };
        let mut s = String::with_capacity(32);
        if append_cf_string(&item, &mut s) && !s.is_empty() {
            out.push(s);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Returns `true` when `id` resolves to a valid `CFTimeZoneRef` via `CFTimeZoneCreateWithName`.
pub(crate) fn time_zone_exists(id: &str) -> bool {
    let Some(cf_name) = cf_string_from_bytes(id.as_bytes()) else {
        return false;
    };
    // SAFETY: `cf_name` is a valid `CFStringRef`; `tryAbbrev = 0` enforces canonical/IANA names.
    unsafe { CfRef::from_create(CFTimeZoneCreateWithName(kCFAllocatorDefault, cf_name.as_ptr(), 0)) }
        .is_some()
}

/// Evaluates `(utc_offset_seconds, is_dst, abbreviation)` for `id` at Unix `epoch_s` via `CFTimeZone`.
pub(crate) fn time_zone_offset_at(id: &str, epoch_s: i64) -> Option<(i32, bool, String)> {
    let cf_name = cf_string_from_bytes(id.as_bytes())?;
    // SAFETY: `cf_name` is a valid `CFStringRef`; returns owned `+1` `CFTimeZoneRef` or NULL.
    let tz = unsafe {
        CfRef::from_create(CFTimeZoneCreateWithName(
            kCFAllocatorDefault,
            cf_name.as_ptr(),
            0,
        ))
    }?;
    let at = unix_to_apple_abs(epoch_s);
    // SAFETY: `tz` is a valid `CFTimeZoneRef`.
    let secs = unsafe { CFTimeZoneGetSecondsFromGMT(tz.as_ptr(), at) };
    // SAFETY: `tz` is a valid `CFTimeZoneRef`.
    let is_dst = unsafe { CFTimeZoneIsDaylightSavingTime(tz.as_ptr(), at) } != 0;
    // SAFETY: `tz` is valid; `CFTimeZoneCopyAbbreviation` returns an owned `+1` `CFStringRef`.
    let abbr = unsafe { CfRef::from_create(CFTimeZoneCopyAbbreviation(tz.as_ptr(), at)) }
        .and_then(|s_ref| {
            let mut s = String::with_capacity(12);
            append_cf_string(&s_ref, &mut s).then_some(s)
        })
        .unwrap_or_else(|| id.to_owned());
    Some((secs.round() as i32, is_dst, abbr))
}

fn create_cf_tz(zdt: &ZonedDateTime) -> Option<CfRef> {
    if let Some(fixed) = zdt.time_zone().fixed_offset_seconds() {
        // SAFETY: `CFTimeZoneCreateWithTimeIntervalFromGMT` returns an owned `+1` `CFTimeZoneRef`.
        return unsafe {
            CfRef::from_create(CFTimeZoneCreateWithTimeIntervalFromGMT(
                kCFAllocatorDefault,
                f64::from(fixed),
            ))
        };
    }
    let cf_name = cf_string_from_bytes(zdt.time_zone().as_str().as_bytes())?;
    // SAFETY: `cf_name` is a valid `CFStringRef`.
    unsafe {
        CfRef::from_create(CFTimeZoneCreateWithName(
            kCFAllocatorDefault,
            cf_name.as_ptr(),
            0,
        ))
    }
}

/// Formats `zdt` in its associated timezone via `CFDateFormatter`.
pub(crate) fn format_zoned_date_time_into(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    date_style: Option<DateStyle>,
    time_style: Option<TimeStyle>,
    show_time_zone: bool,
    out: &mut String,
) -> bool {
    let cf_d = match date_style {
        Some(DateStyle::Short) => CF_DATE_STYLE_SHORT,
        Some(DateStyle::Medium) => CF_DATE_STYLE_MEDIUM,
        Some(DateStyle::Long) => CF_DATE_STYLE_LONG,
        None => CF_DATE_STYLE_NONE,
    };
    let cf_t = match time_style {
        Some(TimeStyle::Short) => CF_DATE_STYLE_SHORT,
        Some(TimeStyle::Medium) => CF_DATE_STYLE_MEDIUM,
        None => CF_DATE_STYLE_NONE,
    };
    let Some(cf_tz) = create_cf_tz(zdt) else {
        return false;
    };
    let at = unix_to_apple_abs(zdt.epoch_seconds());
    let ok = with_locale(locale, |cf_loc| {
        // SAFETY: `cf_loc` is valid; `cf_d`/`cf_t` are valid `CFDateFormatterStyle` constants.
        let df = unsafe {
            CfRef::from_create(CFDateFormatterCreate(
                kCFAllocatorDefault,
                cf_loc.as_ptr(),
                cf_d,
                cf_t,
            ))
        }?;
        // SAFETY: `df` and `cf_tz` are valid CF objects.
        unsafe {
            CFDateFormatterSetProperty(df.as_ptr(), kCFDateFormatterTimeZone, cf_tz.as_ptr());
        }
        // SAFETY: `df` is a valid `CFDateFormatterRef`.
        let cf_str = unsafe {
            CfRef::from_create(CFDateFormatterCreateStringWithAbsoluteTime(
                kCFAllocatorDefault,
                df.as_ptr(),
                at,
            ))
        }?;
        let ok = append_cf_string(&cf_str, out);
        if ok && show_time_zone {
            out.push(' ');
            out.push_str(zdt.abbreviation());
        }
        Some(ok)
    });
    ok.unwrap_or(false)
}

/// Formats `zdt` using a UTS #35 custom `skeleton` via `CFDateFormatterCreateDateFormatFromTemplate`.
pub(crate) fn format_date_time_skeleton_into(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    skeleton: &str,
    out: &mut String,
) -> bool {
    if skeleton.is_empty() {
        return false;
    }
    let Some(cf_tz) = create_cf_tz(zdt) else {
        return false;
    };
    let Some(cf_skel) = cf_string_from_bytes(skeleton.as_bytes()) else {
        return false;
    };
    let at = unix_to_apple_abs(zdt.epoch_seconds());
    with_locale(locale, |cf_loc| {
        // SAFETY: `cf_skel` and `cf_loc` are valid CoreFoundation objects.
        let fmt_str = unsafe {
            CfRef::from_create(CFDateFormatterCreateDateFormatFromTemplate(
                kCFAllocatorDefault,
                cf_skel.as_ptr(),
                0,
                cf_loc.as_ptr(),
            ))
        }?;
        // SAFETY: `cf_loc` is valid.
        let df = unsafe {
            CfRef::from_create(CFDateFormatterCreate(
                kCFAllocatorDefault,
                cf_loc.as_ptr(),
                CF_DATE_STYLE_NONE,
                CF_DATE_STYLE_NONE,
            ))
        }?;
        // SAFETY: `df`, `cf_tz`, and `fmt_str` are valid CoreFoundation objects.
        unsafe {
            CFDateFormatterSetProperty(df.as_ptr(), kCFDateFormatterTimeZone, cf_tz.as_ptr());
            CFDateFormatterSetFormat(df.as_ptr(), fmt_str.as_ptr());
        }
        // SAFETY: `df` is a valid `CFDateFormatterRef`.
        let cf_str = unsafe {
            CfRef::from_create(CFDateFormatterCreateStringWithAbsoluteTime(
                kCFAllocatorDefault,
                df.as_ptr(),
                at,
            ))
        }?;
        Some(append_cf_string(&cf_str, out))
    })
    .unwrap_or(false)
}

/// Compares `a` and `b` using CoreFoundation's locale-aware `CFStringCompareWithOptionsAndLocale`
/// when `opts` maps cleanly to CF flags (falls back to builtin when `ignore_punctuation` or
/// explicit `case_first` is requested).
pub(crate) fn compare_localized(
    locale: &LocaleId,
    a: &str,
    b: &str,
    opts: CollationOptions,
) -> Option<Ordering> {
    if opts.ignore_punctuation || opts.case_first != CaseFirst::Default {
        return None;
    }
    let mut flags = 0usize;
    if opts.numeric {
        flags |= CF_COMPARE_NUMERICALLY;
    }
    match opts.sensitivity {
        CollationSensitivity::Base => {
            flags |= CF_COMPARE_CASE_INSENSITIVE | CF_COMPARE_DIACRITIC_INSENSITIVE;
        }
        CollationSensitivity::Accent => {
            flags |= CF_COMPARE_CASE_INSENSITIVE;
        }
        CollationSensitivity::Case => {
            flags |= CF_COMPARE_DIACRITIC_INSENSITIVE;
        }
        CollationSensitivity::Variant => {}
    }

    let cf_a = cf_string_from_bytes(a.as_bytes())?;
    let cf_b = cf_string_from_bytes(b.as_bytes())?;
    // SAFETY: `cf_a` is a valid `CFStringRef`.
    let len_a = unsafe { CFStringGetLength(cf_a.as_ptr()) };
    let range = CfRange {
        location: 0,
        length: len_a,
    };
    with_locale(locale, |cf_loc| {
        // SAFETY: `cf_a`, `cf_b`, and `cf_loc` are valid CF objects; `range` is within `cf_a`.
        let res: CfIndex = unsafe {
            CFStringCompareWithOptionsAndLocale(
                cf_a.as_ptr(),
                cf_b.as_ptr(),
                range,
                flags,
                cf_loc.as_ptr(),
            )
        };
        Some(match res {
            r if r < 0 => Ordering::Less,
            r if r > 0 => Ordering::Greater,
            _ => Ordering::Equal,
        })
    })
}
