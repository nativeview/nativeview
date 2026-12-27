//! ICU4C C-ABI timezone discovery, DST offset resolution, zoned date-time formatting,
//! UTS #35 custom skeletons, and `ucol_*` collation (`icu.dll` on Windows).

use std::cmp::Ordering;
use std::ffi::CString;
use std::ptr;
use std::sync::OnceLock;

use crate::collate::{CaseFirst, CollationOptions, CollationSensitivity};
use crate::format::{DateStyle, TimeStyle};
use crate::locale::LocaleId;
use crate::tz::{ZonedDateTime, format_iso_offset_seconds};

use super::super::icu_common::append_utf16_into;
use super::ffi::{
    IcuHandle, U_ZERO_ERROR, UCAL_DST_OFFSET, UCAL_GREGORIAN, UCAL_ZONE_OFFSET, UCOL_ALTERNATE_HANDLING,
    UCOL_CASE_FIRST, UCOL_LOWER_FIRST, UCOL_NUMERIC_COLLATION, UCOL_OFF, UCOL_ON, UCOL_PRIMARY,
    UCOL_SECONDARY, UCOL_SHIFTED, UCOL_STRENGTH, UCOL_TERTIARY, UCOL_UPPER_FIRST, UDAT_LONG,
    UDAT_MEDIUM, UDAT_NONE, UDAT_PATTERN, UDAT_SHORT, api, format_u16_into, u_success,
};

/// Queries the active OS default IANA timezone via `ucal_getDefaultTimeZone`.
pub(crate) fn system_time_zone() -> Option<String> {
    let icu = api()?;
    let get_default = icu.ucal_get_default_time_zone?;
    let mut out = String::with_capacity(32);
    format_u16_into(&mut out, |buf, cap, status| {
        // SAFETY: `buf` has capacity `cap` UTF-16 code units.
        unsafe { get_default(buf, cap, status) }
    })
    .then_some(out)
    .filter(|s| !s.is_empty())
}

/// Lists all available IANA timezone identifiers via `ucal_openTimeZones` + `uenum_unext`.
pub(crate) fn list_time_zones() -> Option<Vec<String>> {
    let icu = api()?;
    let open_tz = icu.ucal_open_time_zones?;
    let unext = icu.uenum_unext?;
    let close = icu.uenum_close?;

    let mut status = U_ZERO_ERROR;
    // SAFETY: `ucal_openTimeZones` returns a new `UEnumeration*` owned by caller.
    let raw = unsafe { open_tz(&mut status) };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close partially-initialized handle.
            unsafe { close(raw) };
        }
        return None;
    }
    let en = IcuHandle::new(raw, close)?;
    let mut out = Vec::new();
    loop {
        let mut len: i32 = 0;
        let mut st = U_ZERO_ERROR;
        // SAFETY: `en` is a valid `UEnumeration*`.
        let ptr_u16 = unsafe { unext(en.as_ptr(), &mut len, &mut st) };
        if !u_success(st) || ptr_u16.is_null() || len <= 0 {
            break;
        }
        // SAFETY: `ptr_u16` points to `len` valid UTF-16 code units until the next `uenum_unext`.
        let slice = unsafe { std::slice::from_raw_parts(ptr_u16, len as usize) };
        let mut s = String::with_capacity(len as usize);
        append_utf16_into(slice, &mut s);
        if !s.is_empty() {
            out.push(s);
        }
    }
    (!out.is_empty()).then_some(out)
}

static KNOWN_ICU_ZONES: OnceLock<Option<Vec<String>>> = OnceLock::new();

fn cached_icu_zones() -> Option<&'static [String]> {
    KNOWN_ICU_ZONES.get_or_init(list_time_zones).as_deref()
}

/// Evaluates `(utc_offset_seconds, is_dst)` at Unix `epoch_s` via `ucal_open` using a stack UTF-16
/// buffer for standard IANA identifiers (zero Rust heap allocations in steady state).
fn query_icu_offset(id: &str, epoch_s: i64) -> Option<(i32, bool)> {
    if id.eq_ignore_ascii_case("Etc/Unknown") {
        return None;
    }
    let known = crate::tz::builtin::is_builtin_zone(id)
        || cached_icu_zones().is_some_and(|zones| zones.iter().any(|z| z == id));
    if !known {
        return None;
    }
    let icu = api()?;
    let set_millis = icu.ucal_set_millis?;
    let ucal_get = icu.ucal_get?;
    let mut stack_u16 = [0u16; 64];
    let mut heap_u16 = Vec::new();
    let tz_u16: &[u16] = if id.len() <= stack_u16.len() {
        let mut n = 0usize;
        for u in id.encode_utf16() {
            if n < stack_u16.len() {
                stack_u16[n] = u;
                n += 1;
            }
        }
        &stack_u16[..n]
    } else {
        heap_u16.extend(id.encode_utf16());
        &heap_u16
    };
    if tz_u16.is_empty() {
        return None;
    }
    let mut status = U_ZERO_ERROR;
    // SAFETY: `tz_u16` is valid UTF-16 and `"en_US"` is a valid NUL-terminated C string.
    let raw = unsafe {
        (icu.ucal_open)(
            tz_u16.as_ptr(),
            tz_u16.len() as i32,
            c"en_US".as_ptr(),
            UCAL_GREGORIAN,
            &mut status,
        )
    };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close partially-initialized handle.
            unsafe { (icu.ucal_close)(raw) };
        }
        return None;
    }
    let cal = IcuHandle::new(raw, icu.ucal_close)?;
    let millis = (epoch_s as f64) * 1000.0;
    status = U_ZERO_ERROR;
    // SAFETY: `cal` is a valid `UCalendar*`.
    unsafe { set_millis(cal.as_ptr(), millis, &mut status) };
    if !u_success(status) {
        return None;
    }
    let mut st1 = U_ZERO_ERROR;
    let mut st2 = U_ZERO_ERROR;
    // SAFETY: `cal` is a valid `UCalendar*`.
    let raw_off_ms = unsafe { ucal_get(cal.as_const_ptr(), UCAL_ZONE_OFFSET, &mut st1) };
    // SAFETY: `cal` is a valid `UCalendar*`.
    let dst_off_ms = unsafe { ucal_get(cal.as_const_ptr(), UCAL_DST_OFFSET, &mut st2) };
    if !u_success(st1) || !u_success(st2) {
        return None;
    }
    Some(((raw_off_ms + dst_off_ms) / 1000, dst_off_ms != 0))
}

/// Zero-allocation UTC offset lookup in seconds via `ucal_open`.
pub(crate) fn time_zone_offset_seconds_at(id: &str, epoch_s: i64) -> Option<i32> {
    query_icu_offset(id, epoch_s).map(|(secs, _)| secs)
}

/// Evaluates `(utc_offset_seconds, is_dst, abbreviation)` at Unix `epoch_s` via `ucal_open`.
/// Rejects unrecognized timezone IDs that ICU would otherwise substitute with `"Etc/Unknown"`.
pub(crate) fn time_zone_offset_at(id: &str, epoch_s: i64) -> Option<(i32, bool, String)> {
    let (total_secs, is_dst) = query_icu_offset(id, epoch_s)?;
    let abbr = if total_secs == 0 && id.eq_ignore_ascii_case("UTC") {
        "UTC".to_owned()
    } else {
        format_iso_offset_seconds(total_secs)
    };
    Some((total_secs, is_dst, abbr))
}

/// Formats `zdt` in its associated timezone via `udat_open` + `udat_format`.
pub(crate) fn format_zoned_date_time_into(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    date_style: Option<DateStyle>,
    time_style: Option<TimeStyle>,
    show_time_zone: bool,
    out: &mut String,
) -> bool {
    let Some(icu) = api() else {
        return false;
    };
    let icu_d = match date_style {
        Some(DateStyle::Short) => UDAT_SHORT,
        Some(DateStyle::Medium) => UDAT_MEDIUM,
        Some(DateStyle::Long) => UDAT_LONG,
        None => UDAT_NONE,
    };
    let icu_t = match time_style {
        Some(TimeStyle::Short) => UDAT_SHORT,
        Some(TimeStyle::Medium) => UDAT_MEDIUM,
        None => UDAT_NONE,
    };
    let tz_str = if let Some(fixed) = zdt.time_zone().fixed_offset_seconds() {
        format!("GMT{}", format_iso_offset_seconds(fixed))
    } else {
        zdt.time_zone().as_str().to_owned()
    };
    let tz_u16: Vec<u16> = tz_str.encode_utf16().collect();
    let mut loc_s = String::with_capacity(64);
    if locale.write_icu_identifier(&mut loc_s).is_err() {
        return false;
    }
    let Ok(loc_cstr) = CString::new(loc_s) else {
        return false;
    };

    let mut status = U_ZERO_ERROR;
    // SAFETY: `loc_cstr` is a valid NUL-terminated ICU locale string; `tz_u16` is valid UTF-16.
    let raw = unsafe {
        (icu.udat_open)(
            icu_t,
            icu_d,
            loc_cstr.as_ptr(),
            tz_u16.as_ptr(),
            tz_u16.len() as i32,
            ptr::null(),
            0,
            &mut status,
        )
    };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close partially-initialized handle.
            unsafe { (icu.udat_close)(raw) };
        }
        return false;
    }
    let Some(df) = IcuHandle::new(raw, icu.udat_close) else {
        return false;
    };
    let millis = (zdt.epoch_seconds() as f64) * 1000.0;
    let ok = format_u16_into(out, |buf, cap, st| {
        // SAFETY: `df` is a valid `UDateFormat*`.
        unsafe { (icu.udat_format)(df.as_const_ptr(), millis, buf, cap, ptr::null_mut(), st) }
    });
    if ok && show_time_zone {
        out.push(' ');
        out.push_str(zdt.abbreviation());
    }
    ok
}

/// Formats `zdt` using a UTS #35 custom `skeleton` via `udatpg_getBestPattern` + `udat_open`.
pub(crate) fn format_date_time_skeleton_into(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    skeleton: &str,
    out: &mut String,
) -> bool {
    if skeleton.is_empty() {
        return false;
    }
    let Some(icu) = api() else {
        return false;
    };
    let (Some(pg_open), Some(pg_close), Some(pg_best)) =
        (icu.udatpg_open, icu.udatpg_close, icu.udatpg_get_best_pattern)
    else {
        return false;
    };
    let mut loc_s = String::with_capacity(64);
    if locale.write_icu_identifier(&mut loc_s).is_err() {
        return false;
    }
    let Ok(loc_cstr) = CString::new(loc_s) else {
        return false;
    };
    let mut status = U_ZERO_ERROR;
    // SAFETY: `loc_cstr` is a valid NUL-terminated C string.
    let raw_pg = unsafe { pg_open(loc_cstr.as_ptr(), &mut status) };
    if !u_success(status) {
        if !raw_pg.is_null() {
            // SAFETY: Close partially-initialized generator handle.
            unsafe { pg_close(raw_pg) };
        }
        return false;
    }
    let Some(pg) = IcuHandle::new(raw_pg, pg_close) else {
        return false;
    };
    let skel_u16: Vec<u16> = skeleton.encode_utf16().collect();
    let mut pat = [0u16; 128];
    status = U_ZERO_ERROR;
    // SAFETY: `pg` is valid and `skel_u16`/`pat` are valid UTF-16 buffers.
    let pat_len = unsafe {
        pg_best(
            pg.as_ptr(),
            skel_u16.as_ptr(),
            skel_u16.len() as i32,
            pat.as_mut_ptr(),
            pat.len() as i32,
            &mut status,
        )
    };
    if !u_success(status) || pat_len <= 0 || (pat_len as usize) > pat.len() {
        return false;
    }
    let tz_str = if let Some(fixed) = zdt.time_zone().fixed_offset_seconds() {
        format!("GMT{}", format_iso_offset_seconds(fixed))
    } else {
        zdt.time_zone().as_str().to_owned()
    };
    let tz_u16: Vec<u16> = tz_str.encode_utf16().collect();
    status = U_ZERO_ERROR;
    // SAFETY: All pointers are valid UTF-16 / C strings.
    let raw_df = unsafe {
        (icu.udat_open)(
            UDAT_PATTERN,
            UDAT_PATTERN,
            loc_cstr.as_ptr(),
            tz_u16.as_ptr(),
            tz_u16.len() as i32,
            pat.as_ptr(),
            pat_len,
            &mut status,
        )
    };
    if !u_success(status) {
        if !raw_df.is_null() {
            // SAFETY: Close partially-initialized handle.
            unsafe { (icu.udat_close)(raw_df) };
        }
        return false;
    }
    let Some(df) = IcuHandle::new(raw_df, icu.udat_close) else {
        return false;
    };
    let millis = (zdt.epoch_seconds() as f64) * 1000.0;
    format_u16_into(out, |buf, cap, st| {
        // SAFETY: `df` is a valid `UDateFormat*`.
        unsafe { (icu.udat_format)(df.as_const_ptr(), millis, buf, cap, ptr::null_mut(), st) }
    })
}

/// Compares `a` and `b` via ICU4C `ucol_open` / `ucol_strcoll`.
pub(crate) fn compare_localized(
    locale: &LocaleId,
    a: &str,
    b: &str,
    opts: CollationOptions,
) -> Option<Ordering> {
    if opts.sensitivity == CollationSensitivity::Case {
        return None;
    }
    let icu = api()?;
    let (open, close, set_attr, strcoll) = (
        icu.ucol_open?,
        icu.ucol_close?,
        icu.ucol_set_attribute?,
        icu.ucol_strcoll?,
    );
    let mut loc_s = String::with_capacity(64);
    locale.write_icu_identifier(&mut loc_s).ok()?;
    let loc_cstr = CString::new(loc_s).ok()?;

    let mut status = U_ZERO_ERROR;
    // SAFETY: `loc_cstr` is a valid NUL-terminated ICU locale string.
    let raw = unsafe { open(loc_cstr.as_ptr(), &mut status) };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close partially-initialized collator.
            unsafe { close(raw) };
        }
        return None;
    }
    let coll = IcuHandle::new(raw, close)?;
    let strength = match opts.sensitivity {
        CollationSensitivity::Base => UCOL_PRIMARY,
        CollationSensitivity::Accent => UCOL_SECONDARY,
        CollationSensitivity::Case | CollationSensitivity::Variant => UCOL_TERTIARY,
    };
    let mut st = U_ZERO_ERROR;
    // SAFETY: `coll` is a valid `UCollator*`.
    unsafe {
        set_attr(coll.as_ptr(), UCOL_STRENGTH, strength, &mut st);
        set_attr(
            coll.as_ptr(),
            UCOL_NUMERIC_COLLATION,
            if opts.numeric { UCOL_ON } else { UCOL_OFF },
            &mut st,
        );
        if opts.ignore_punctuation {
            set_attr(coll.as_ptr(), UCOL_ALTERNATE_HANDLING, UCOL_SHIFTED, &mut st);
        }
        match opts.case_first {
            CaseFirst::Upper => set_attr(coll.as_ptr(), UCOL_CASE_FIRST, UCOL_UPPER_FIRST, &mut st),
            CaseFirst::Lower => set_attr(coll.as_ptr(), UCOL_CASE_FIRST, UCOL_LOWER_FIRST, &mut st),
            CaseFirst::Default => {}
        }
    }
    let a_u16: Vec<u16> = a.encode_utf16().collect();
    let b_u16: Vec<u16> = b.encode_utf16().collect();
    // SAFETY: `coll`, `a_u16`, and `b_u16` are valid.
    let res = unsafe {
        strcoll(
            coll.as_const_ptr(),
            a_u16.as_ptr(),
            a_u16.len() as i32,
            b_u16.as_ptr(),
            b_u16.len() as i32,
        )
    };
    Some(match res {
        r if r < 0 => Ordering::Less,
        r if r > 0 => Ordering::Greater,
        _ => Ordering::Equal,
    })
}
