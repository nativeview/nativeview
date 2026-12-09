//! Thread-local bounded FIFO cache for ICU4C `UNumberFormat`, `UDateFormat`,
//! `UPluralRules`, `URelativeDateTimeFormatter`, and first-day-of-week lookups.

use std::cell::RefCell;
use std::ffi::{CString, c_char};
use std::ptr;

use crate::format::Weekday;
use crate::locale::{LocaleId, UnicodeHourCycle};
use crate::plural::PluralKind;

use super::super::icu_common::{
    BoundedCache, IcuLocaleKey, InlineKey, effective_max_fraction_digits, icu_locale_key,
    is_proleptic_gregorian,
};
use super::ffi::{
    IcuApi, IcuHandle, U_ZERO_ERROR, UCAL_FIRST_DAY_OF_WEEK, UCAL_GREGORIAN, UChar, UDAT_MEDIUM,
    UDAT_NONE, UDAT_PATTERN, UDAT_SHORT, UDAT_STYLE_LONG, UDISPCTX_CAPITALIZATION_NONE,
    UDateFormat, UNumberFormat, UPLURAL_TYPE_CARDINAL, UPLURAL_TYPE_ORDINAL, UPluralRules,
    URelativeDateTimeFormatter, UNUM_CURRENCY, UNUM_CURRENCY_CODE, UNUM_GROUPING_USED,
    UNUM_MAX_FRACTION_DIGITS, UNUM_MIN_FRACTION_DIGITS, UNUM_PERCENT, UNUM_ROUNDING_MODE, api,
    u_success,
};

/// UTC timezone identifier in UTF-16 (`"UTC"`).
const UTC_TZ_U16: [UChar; 3] = [b'U' as u16, b'T' as u16, b'C' as u16];

/// Distant-past millisecond `UDate` (`-1e20` ms ≈ `-3.17e9` years) for proleptic Gregorian
/// dates before `1582-10-15`, matching `CalendarDate` and ECMAScript `Intl.DateTimeFormat`.
const PROLEPTIC_GREGORIAN_START_MS: f64 = -1.0e20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct NumFmtKey {
    pub(super) style: i32,
    pub(super) rounding: i32,
    pub(super) min_frac: i8,
    pub(super) max_frac: i8,
    pub(super) use_grouping: bool,
    pub(super) currency: InlineKey<8>,
    pub(super) locale: IcuLocaleKey,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DateFmtKey {
    pub(super) date_style: i32,
    pub(super) time_style: i32,
    pub(super) proleptic_gregorian: bool,
    pub(super) locale: IcuLocaleKey,
}

struct IcuCache {
    num_formatters: BoundedCache<NumFmtKey, IcuHandle<UNumberFormat>>,
    date_formatters: BoundedCache<DateFmtKey, IcuHandle<UDateFormat>>,
    plural_rules: BoundedCache<(PluralKind, IcuLocaleKey), IcuHandle<UPluralRules>>,
    rel_formatters: BoundedCache<IcuLocaleKey, IcuHandle<URelativeDateTimeFormatter>>,
    first_weekdays: BoundedCache<IcuLocaleKey, Weekday>,
}

impl IcuCache {
    fn new() -> Self {
        Self {
            num_formatters: BoundedCache::new(),
            date_formatters: BoundedCache::new(),
            plural_rules: BoundedCache::new(),
            rel_formatters: BoundedCache::new(),
            first_weekdays: BoundedCache::new(),
        }
    }
}

thread_local! {
    static ICU_CACHE: RefCell<IcuCache> = RefCell::new(IcuCache::new());
}

fn uncached_locale_cstring(locale: &LocaleId) -> Option<CString> {
    let mut s = String::with_capacity(64);
    locale.write_icu_identifier(&mut s).ok()?;
    CString::new(s).ok()
}

fn create_number_formatter(
    icu: &'static IcuApi,
    locale_cstr: *const c_char,
    key: NumFmtKey,
) -> Option<IcuHandle<UNumberFormat>> {
    let mut status = U_ZERO_ERROR;
    // SAFETY: `locale_cstr` is a valid NUL-terminated ICU locale string; `pattern` is null/0.
    let raw = unsafe {
        (icu.unum_open)(
            key.style,
            ptr::null(),
            0,
            locale_cstr,
            ptr::null_mut(),
            &mut status,
        )
    };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close partially-initialized handle if ICU returned non-null with error status.
            unsafe { (icu.unum_close)(raw) };
        }
        return None;
    }
    let nf = IcuHandle::new(raw, icu.unum_close)?;

    if key.style == UNUM_CURRENCY && key.currency.len == 3 {
        let b = key.currency.as_bytes();
        let cur_u16 = [u16::from(b[0]), u16::from(b[1]), u16::from(b[2])];
        let mut st = U_ZERO_ERROR;
        // SAFETY: `nf` is a valid `UNumberFormat*` and `cur_u16` has 3 UTF-16 code units.
        unsafe {
            (icu.unum_set_text_attribute)(
                nf.as_ptr(),
                UNUM_CURRENCY_CODE,
                cur_u16.as_ptr(),
                3,
                &mut st,
            );
        }
        if !u_success(st) {
            return None;
        }
    }

    // SAFETY: `nf` is a valid `UNumberFormat*`; attribute constants are from `<unicode/unum.h>`.
    unsafe {
        (icu.unum_set_attribute)(nf.as_ptr(), UNUM_GROUPING_USED, i32::from(key.use_grouping));
        if let Some(max_f) =
            effective_max_fraction_digits(key.min_frac, key.max_frac, key.style == UNUM_PERCENT)
        {
            (icu.unum_set_attribute)(nf.as_ptr(), UNUM_MAX_FRACTION_DIGITS, i32::from(max_f));
        }
        if key.min_frac >= 0 {
            (icu.unum_set_attribute)(nf.as_ptr(), UNUM_MIN_FRACTION_DIGITS, i32::from(key.min_frac));
        }
        (icu.unum_set_attribute)(nf.as_ptr(), UNUM_ROUNDING_MODE, key.rounding);
    }

    Some(nf)
}

fn resolve_hour_cycle_time_pattern(
    icu: &'static IcuApi,
    locale_cstr: *const c_char,
    time_style: i32,
    hour_cycle: UnicodeHourCycle,
    out: &mut [UChar; 64],
) -> Option<i32> {
    let (pg_open, pg_close, pg_best) =
        (icu.udatpg_open?, icu.udatpg_close?, icu.udatpg_get_best_pattern?);
    let hour_ch = match hour_cycle {
        UnicodeHourCycle::H11 => b'K' as u16,
        UnicodeHourCycle::H12 => b'h' as u16,
        UnicodeHourCycle::H23 => b'H' as u16,
        UnicodeHourCycle::H24 => b'k' as u16,
    };
    let (skel_buf, skel_len): ([UChar; 3], i32) = match time_style {
        UDAT_SHORT => ([hour_ch, b'm' as u16, 0], 2),
        UDAT_MEDIUM => ([hour_ch, b'm' as u16, b's' as u16], 3),
        _ => return None,
    };
    let mut status = U_ZERO_ERROR;
    // SAFETY: `locale_cstr` is a valid NUL-terminated ICU locale identifier.
    let raw_pg = unsafe { pg_open(locale_cstr, &mut status) };
    if !u_success(status) {
        if !raw_pg.is_null() {
            // SAFETY: Close partially-initialized generator handle.
            unsafe { pg_close(raw_pg) };
        }
        return None;
    }
    let pg = IcuHandle::new(raw_pg, pg_close)?;
    status = U_ZERO_ERROR;
    // SAFETY: `pg` is valid, `skel_buf[..skel_len]` and `out` are valid UTF-16 buffers.
    let pat_len = unsafe {
        pg_best(
            pg.as_ptr(),
            skel_buf.as_ptr(),
            skel_len,
            out.as_mut_ptr(),
            out.len() as i32,
            &mut status,
        )
    };
    if !u_success(status) || pat_len <= 0 || (pat_len as usize) > out.len() {
        return None;
    }
    Some(pat_len)
}

fn create_date_formatter(
    icu: &'static IcuApi,
    locale_cstr: *const c_char,
    date_style: i32,
    time_style: i32,
    proleptic_gregorian: bool,
    hour_cycle: Option<UnicodeHourCycle>,
) -> Option<IcuHandle<UDateFormat>> {
    let mut pat_buf = [0u16; 64];
    let explicit_pat_len = if date_style == UDAT_NONE && time_style != UDAT_NONE {
        hour_cycle.and_then(|hc| {
            resolve_hour_cycle_time_pattern(icu, locale_cstr, time_style, hc, &mut pat_buf)
        })
    } else {
        None
    };

    let mut status = U_ZERO_ERROR;
    // SAFETY: `locale_cstr` is a valid NUL-terminated C string; `UTC_TZ_U16` has 3 UTF-16 units;
    // when `explicit_pat_len` is `Some(n)`, `pat_buf[..n]` is a valid UTF-16 pattern.
    let raw = unsafe {
        if let Some(pat_len) = explicit_pat_len {
            (icu.udat_open)(
                UDAT_PATTERN,
                UDAT_PATTERN,
                locale_cstr,
                UTC_TZ_U16.as_ptr(),
                UTC_TZ_U16.len() as i32,
                pat_buf.as_ptr(),
                pat_len,
                &mut status,
            )
        } else {
            (icu.udat_open)(
                time_style,
                date_style,
                locale_cstr,
                UTC_TZ_U16.as_ptr(),
                UTC_TZ_U16.len() as i32,
                ptr::null(),
                0,
                &mut status,
            )
        }
    };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close non-null handle returned alongside error status.
            unsafe { (icu.udat_close)(raw) };
        }
        return None;
    }
    let df = IcuHandle::new(raw, icu.udat_close)?;

    if proleptic_gregorian && date_style != UDAT_NONE {
        // SAFETY: `df` is a valid `UDateFormat*`; `udat_getCalendar` returns its internal calendar.
        let cal = unsafe { (icu.udat_get_calendar)(df.as_const_ptr()) };
        if !cal.is_null() {
            let mut st = U_ZERO_ERROR;
            // SAFETY: Configuring the Greg/Julian cutover on the owned formatter's Gregorian calendar
            // before publishing it in the thread-local cache matches ICU's documented pattern.
            unsafe {
                (icu.ucal_set_gregorian_change)(
                    cal.cast_mut(),
                    PROLEPTIC_GREGORIAN_START_MS,
                    &mut st,
                );
            }
        }
    }

    Some(df)
}

fn create_plural_rules(
    icu: &'static IcuApi,
    locale_cstr: *const c_char,
    kind: PluralKind,
) -> Option<IcuHandle<UPluralRules>> {
    let ty = match kind {
        PluralKind::Cardinal => UPLURAL_TYPE_CARDINAL,
        PluralKind::Ordinal => UPLURAL_TYPE_ORDINAL,
    };
    let mut status = U_ZERO_ERROR;
    // SAFETY: `locale_cstr` is a valid NUL-terminated ICU locale identifier.
    let raw = unsafe { (icu.uplrules_open_for_type)(locale_cstr, ty, &mut status) };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close non-null handle returned alongside error status.
            unsafe { (icu.uplrules_close)(raw) };
        }
        return None;
    }
    IcuHandle::new(raw, icu.uplrules_close)
}

fn create_rel_formatter(
    icu: &'static IcuApi,
    locale_cstr: *const c_char,
) -> Option<IcuHandle<URelativeDateTimeFormatter>> {
    let mut status = U_ZERO_ERROR;
    // SAFETY: `locale_cstr` is a valid NUL-terminated ICU locale identifier; `nfToAdopt` is null.
    let raw = unsafe {
        (icu.ureldatefmt_open)(
            locale_cstr,
            ptr::null_mut(),
            UDAT_STYLE_LONG,
            UDISPCTX_CAPITALIZATION_NONE,
            &mut status,
        )
    };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close non-null handle returned alongside error status.
            unsafe { (icu.ureldatefmt_close)(raw) };
        }
        return None;
    }
    IcuHandle::new(raw, icu.ureldatefmt_close)
}

fn query_first_weekday_raw(icu: &'static IcuApi, locale_cstr: *const c_char) -> Option<Weekday> {
    let mut status = U_ZERO_ERROR;
    // SAFETY: `UTC_TZ_U16` has 3 UTF-16 units and `locale_cstr` is a valid NUL-terminated C string.
    let raw = unsafe {
        (icu.ucal_open)(
            UTC_TZ_U16.as_ptr(),
            UTC_TZ_U16.len() as i32,
            locale_cstr,
            UCAL_GREGORIAN,
            &mut status,
        )
    };
    if !u_success(status) {
        if !raw.is_null() {
            // SAFETY: Close non-null handle returned alongside error status.
            unsafe { (icu.ucal_close)(raw) };
        }
        return None;
    }
    let cal = IcuHandle::new(raw, icu.ucal_close)?;
    // SAFETY: `cal` is a valid `UCalendar*`; `UCAL_FIRST_DAY_OF_WEEK` returns 1 = Sunday .. 7 = Saturday.
    let idx = unsafe { (icu.ucal_get_attribute)(cal.as_const_ptr(), UCAL_FIRST_DAY_OF_WEEK) };
    let zero_based = usize::try_from(idx.checked_sub(1)?).ok()?;
    Weekday::ALL_FROM_SUNDAY.get(zero_based).copied()
}

pub(super) fn with_number_formatter(
    locale: &LocaleId,
    key_base: NumFmtKey,
    f: impl FnOnce(&'static IcuApi, *const UNumberFormat) -> bool,
) -> bool {
    let Some(icu) = api() else {
        return false;
    };
    let mut f = Some(f);
    if let Some(loc_key) = icu_locale_key(locale) {
        let key = NumFmtKey {
            locale: loc_key,
            ..key_base
        };
        if let Ok(ok) = ICU_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            let ptr = if let Some(pos) = cache.num_formatters.position(&key) {
                cache.num_formatters.get_at(pos).as_const_ptr()
            } else {
                let Some(nf) = create_number_formatter(icu, key.locale.as_cstr_ptr(), key) else {
                    return false;
                };
                cache.num_formatters.insert(key, nf).as_const_ptr()
            };
            f.take().is_some_and(|cb| cb(icu, ptr))
        }) {
            return ok;
        }
    }
    let Some(cstr) = uncached_locale_cstring(locale) else {
        return false;
    };
    let Some(nf) = create_number_formatter(icu, cstr.as_ptr(), key_base) else {
        return false;
    };
    f.take().is_some_and(|cb| cb(icu, nf.as_const_ptr()))
}

fn with_date_time_formatter(
    locale: &LocaleId,
    date_style: i32,
    time_style: i32,
    proleptic_gregorian: bool,
    f: impl FnOnce(&'static IcuApi, *const UDateFormat) -> bool,
) -> bool {
    let Some(icu) = api() else {
        return false;
    };
    let mut f = Some(f);
    if let Some(loc_key) = icu_locale_key(locale) {
        let key = DateFmtKey {
            date_style,
            time_style,
            proleptic_gregorian,
            locale: loc_key,
        };
        if let Ok(ok) = ICU_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            let ptr = if let Some(pos) = cache.date_formatters.position(&key) {
                cache.date_formatters.get_at(pos).as_const_ptr()
            } else {
                let Some(df) = create_date_formatter(
                    icu,
                    key.locale.as_cstr_ptr(),
                    date_style,
                    time_style,
                    proleptic_gregorian,
                    locale.hour_cycle(),
                ) else {
                    return false;
                };
                cache.date_formatters.insert(key, df).as_const_ptr()
            };
            f.take().is_some_and(|cb| cb(icu, ptr))
        }) {
            return ok;
        }
    }
    let Some(cstr) = uncached_locale_cstring(locale) else {
        return false;
    };
    let Some(df) = create_date_formatter(
        icu,
        cstr.as_ptr(),
        date_style,
        time_style,
        proleptic_gregorian,
        locale.hour_cycle(),
    ) else {
        return false;
    };
    f.take().is_some_and(|cb| cb(icu, df.as_const_ptr()))
}

pub(super) fn with_date_formatter(
    locale: &LocaleId,
    date_style: i32,
    f: impl FnOnce(&'static IcuApi, *const UDateFormat) -> bool,
) -> bool {
    with_date_time_formatter(locale, date_style, UDAT_NONE, is_proleptic_gregorian(locale), f)
}

pub(super) fn with_time_formatter(
    locale: &LocaleId,
    time_style: i32,
    f: impl FnOnce(&'static IcuApi, *const UDateFormat) -> bool,
) -> bool {
    with_date_time_formatter(locale, UDAT_NONE, time_style, false, f)
}

pub(super) fn with_plural_rules<R>(
    locale: &LocaleId,
    kind: PluralKind,
    f: impl FnOnce(&'static IcuApi, *const UPluralRules) -> Option<R>,
) -> Option<R> {
    let icu = api()?;
    let mut f = Some(f);
    if let Some(loc_key) = icu_locale_key(locale) {
        let key = (kind, loc_key);
        if let Ok(res) = ICU_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            let ptr = if let Some(pos) = cache.plural_rules.position(&key) {
                cache.plural_rules.get_at(pos).as_const_ptr()
            } else {
                let pr = create_plural_rules(icu, loc_key.as_cstr_ptr(), kind)?;
                cache.plural_rules.insert(key, pr).as_const_ptr()
            };
            f.take().and_then(|cb| cb(icu, ptr))
        }) {
            return res;
        }
    }
    let cstr = uncached_locale_cstring(locale)?;
    let pr = create_plural_rules(icu, cstr.as_ptr(), kind)?;
    f.take().and_then(|cb| cb(icu, pr.as_const_ptr()))
}

pub(super) fn with_rel_formatter(
    locale: &LocaleId,
    f: impl FnOnce(&'static IcuApi, *const URelativeDateTimeFormatter) -> bool,
) -> bool {
    let Some(icu) = api() else {
        return false;
    };
    let mut f = Some(f);
    if let Some(loc_key) = icu_locale_key(locale)
        && let Ok(ok) = ICU_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            let ptr = if let Some(pos) = cache.rel_formatters.position(&loc_key) {
                cache.rel_formatters.get_at(pos).as_const_ptr()
            } else {
                let Some(rf) = create_rel_formatter(icu, loc_key.as_cstr_ptr()) else {
                    return false;
                };
                cache.rel_formatters.insert(loc_key, rf).as_const_ptr()
            };
            f.take().is_some_and(|cb| cb(icu, ptr))
        })
    {
        return ok;
    }
    let Some(cstr) = uncached_locale_cstring(locale) else {
        return false;
    };
    let Some(rf) = create_rel_formatter(icu, cstr.as_ptr()) else {
        return false;
    };
    f.take().is_some_and(|cb| cb(icu, rf.as_const_ptr()))
}

pub(super) fn first_day_of_week(locale: &LocaleId) -> Option<Weekday> {
    let icu = api()?;
    if let Some(loc_key) = icu_locale_key(locale)
        && let Ok(res) = ICU_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            if let Some(&day) = cache.first_weekdays.get(&loc_key) {
                return Some(day);
            }
            let day = query_first_weekday_raw(icu, loc_key.as_cstr_ptr())?;
            cache.first_weekdays.insert(loc_key, day);
            Some(day)
        })
    {
        return res;
    }
    let cstr = uncached_locale_cstring(locale)?;
    query_first_weekday_raw(icu, cstr.as_ptr())
}
