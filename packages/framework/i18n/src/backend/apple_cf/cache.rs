//! Thread-local bounded FIFO cache for Apple `CoreFoundation` locales,
//! `CFNumberFormatter`, `CFDateFormatter`, and `CFCalendar` week-start metadata.
//!
//! Uses fixed-size inline keys so steady-state lookups perform zero Rust heap
//! allocations and zero `CFRetain`/`CFRelease` traffic on cache hits, and drops
//! evicted [`CfRef`] entries immediately (`CFRelease`).

use std::cell::RefCell;

use crate::format::Weekday;
use crate::locale::LocaleId;

use super::super::icu_common::{
    BoundedCache, IcuLocaleKey, InlineKey, effective_max_fraction_digits, icu_locale_key,
    is_proleptic_gregorian,
};
use super::ffi::{
    CF_DATE_STYLE_NONE, CF_NUMBER_STYLE_CURRENCY, CF_NUMBER_STYLE_PERCENT,
    CFCalendarCreateWithIdentifier, CFDateFormatterCreate,
    CFDateFormatterSetProperty, CFLocaleCreate, CFNumberFormatterCreate,
    CFNumberFormatterSetProperty, CFTimeZoneCreateWithTimeIntervalFromGMT, CfIndex, CfRef,
    cf_date_from_absolute_time, cf_number_i32, cf_string_from_bytes, kCFAllocatorDefault,
    kCFBooleanFalse, kCFBooleanTrue, kCFDateFormatterCalendar,
    kCFDateFormatterGregorianStartDate, kCFDateFormatterTimeZone, kCFGregorianCalendar,
    kCFNumberFormatterCurrencyCode, kCFNumberFormatterMaxFractionDigits,
    kCFNumberFormatterMinFractionDigits, kCFNumberFormatterRoundingMode,
    kCFNumberFormatterUseGroupingSeparator,
};

/// Distant-past `CFAbsoluteTime` (`-1e17` s ≈ `-3.17e9` years, covering the full `i32`
/// year range while staying finite in ICU's millisecond `UDate`) used to configure
/// `kCFDateFormatterGregorianStartDate` for proleptic Gregorian formatting.
const PROLEPTIC_GREGORIAN_START_AT: f64 = -1.0e17;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct NumFmtKey {
    pub(super) style: CfIndex,
    pub(super) rounding: i32,
    pub(super) min_frac: i8,
    pub(super) max_frac: i8,
    pub(super) use_grouping: bool,
    pub(super) currency: InlineKey<8>,
    pub(super) locale: IcuLocaleKey,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DateFmtKey {
    pub(super) date_style: CfIndex,
    pub(super) time_style: CfIndex,
    pub(super) proleptic_gregorian: bool,
    /// The locale names the Gregorian calendar itself (`-u-ca-gregory`).
    pub(super) names_gregorian: bool,
    pub(super) locale: IcuLocaleKey,
}

fn create_utc_timezone() -> Option<CfRef> {
    // SAFETY: Passing `kCFAllocatorDefault` and `0.0` GMT offset creates an owned `+1` UTC timezone.
    unsafe { CfRef::from_create(CFTimeZoneCreateWithTimeIntervalFromGMT(kCFAllocatorDefault, 0.0)) }
}

fn get_or_create_utc_tz(slot: &mut Option<CfRef>) -> Option<&CfRef> {
    if slot.is_none() {
        *slot = Some(create_utc_timezone()?);
    }
    slot.as_ref()
}

fn get_or_create_proleptic_start(slot: &mut Option<CfRef>) -> Option<&CfRef> {
    if slot.is_none() {
        *slot = Some(cf_date_from_absolute_time(PROLEPTIC_GREGORIAN_START_AT)?);
    }
    slot.as_ref()
}

fn get_or_create_locale_in(
    locales: &mut BoundedCache<IcuLocaleKey, CfRef>,
    key: IcuLocaleKey,
) -> Option<&CfRef> {
    if let Some(pos) = locales.position(&key) {
        return Some(locales.get_at(pos));
    }
    let cf_id = cf_string_from_bytes(key.as_bytes())?;
    // SAFETY: `cf_id` is a valid non-null `CFStringRef` containing an ICU locale identifier;
    // `CFLocaleCreate` returns an owned `+1` `CFLocaleRef` (or NULL).
    let cf_loc =
        unsafe { CfRef::from_create(CFLocaleCreate(kCFAllocatorDefault, cf_id.as_ptr())) }?;
    Some(locales.insert(key, cf_loc))
}

pub(super) struct AppleCfCache {
    utc_tz: Option<CfRef>,
    proleptic_start: Option<CfRef>,
    locales: BoundedCache<IcuLocaleKey, CfRef>,
    num_formatters: BoundedCache<NumFmtKey, CfRef>,
    date_formatters: BoundedCache<DateFmtKey, CfRef>,
    first_weekdays: BoundedCache<IcuLocaleKey, Weekday>,
}

impl AppleCfCache {
    fn new() -> Self {
        Self {
            utc_tz: None,
            proleptic_start: None,
            locales: BoundedCache::new(),
            num_formatters: BoundedCache::new(),
            date_formatters: BoundedCache::new(),
            first_weekdays: BoundedCache::new(),
        }
    }

    fn get_or_create_number_formatter(&mut self, key: NumFmtKey) -> Option<&CfRef> {
        if let Some(pos) = self.num_formatters.position(&key) {
            return Some(self.num_formatters.get_at(pos));
        }
        let cf_loc = get_or_create_locale_in(&mut self.locales, key.locale)?;
        let nf = create_number_formatter(cf_loc, key)?;
        Some(self.num_formatters.insert(key, nf))
    }

    fn get_or_create_date_formatter(&mut self, key: DateFmtKey) -> Option<&CfRef> {
        if let Some(pos) = self.date_formatters.position(&key) {
            return Some(self.date_formatters.get_at(pos));
        }
        let cf_loc = get_or_create_locale_in(&mut self.locales, key.locale)?;
        let utc_tz = get_or_create_utc_tz(&mut self.utc_tz)?;
        let proleptic = if key.proleptic_gregorian && key.date_style != CF_DATE_STYLE_NONE {
            get_or_create_proleptic_start(&mut self.proleptic_start)
        } else {
            None
        };
        let df = create_date_formatter(cf_loc, utc_tz, proleptic, key.names_gregorian, key.date_style, key.time_style)?;
        Some(self.date_formatters.insert(key, df))
    }
}

thread_local! {
    static CF_CACHE: RefCell<AppleCfCache> = RefCell::new(AppleCfCache::new());
}

fn create_uncached_locale(locale: &LocaleId) -> Option<CfRef> {
    let mut id_str = String::with_capacity(64);
    locale.write_icu_identifier(&mut id_str).ok()?;
    let cf_id = cf_string_from_bytes(id_str.as_bytes())?;
    // SAFETY: `cf_id` is a valid `CFStringRef`; `CFLocaleCreate` returns an owned `+1` ref.
    unsafe { CfRef::from_create(CFLocaleCreate(kCFAllocatorDefault, cf_id.as_ptr())) }
}

/// Runs `f` with a borrowed cached (or uncached fallback) `CFNumberFormatterRef`,
/// avoiding per-hit `CFRetain`/`CFRelease` and degrading cleanly during TLS teardown.
pub(super) fn with_number_formatter(
    locale: &LocaleId,
    key_base: NumFmtKey,
    f: impl FnOnce(&CfRef) -> bool,
) -> bool {
    let mut f = Some(f);
    if let Some(loc_key) = icu_locale_key(locale) {
        let key = NumFmtKey {
            locale: loc_key,
            ..key_base
        };
        if let Ok(ok) = CF_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            let Some(nf) = cache.get_or_create_number_formatter(key) else {
                return false;
            };
            f.take().is_some_and(|cb| cb(nf))
        }) {
            return ok;
        }
    }

    let Some(cf_loc) = create_uncached_locale(locale) else {
        return false;
    };
    let Some(nf) = create_number_formatter(&cf_loc, key_base) else {
        return false;
    };
    f.take().is_some_and(|cb| cb(&nf))
}

fn with_date_time_formatter(
    locale: &LocaleId,
    date_style: CfIndex,
    time_style: CfIndex,
    proleptic_gregorian: bool,
    f: impl FnOnce(&CfRef) -> bool,
) -> bool {
    let mut f = Some(f);
    let names_gregorian = locale.calendar().is_some() && is_proleptic_gregorian(locale);
    if let Some(loc_key) = icu_locale_key(locale) {
        let key = DateFmtKey {
            date_style,
            time_style,
            proleptic_gregorian,
            names_gregorian,
            locale: loc_key,
        };
        if let Ok(ok) = CF_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            let Some(df) = cache.get_or_create_date_formatter(key) else {
                return false;
            };
            f.take().is_some_and(|cb| cb(df))
        }) {
            return ok;
        }
    }

    let Some(cf_loc) = create_uncached_locale(locale) else {
        return false;
    };
    let Some(utc_tz) = create_utc_timezone() else {
        return false;
    };
    let proleptic = if proleptic_gregorian && date_style != CF_DATE_STYLE_NONE {
        cf_date_from_absolute_time(PROLEPTIC_GREGORIAN_START_AT)
    } else {
        None
    };
    let Some(df) = create_date_formatter(
        &cf_loc,
        &utc_tz,
        proleptic.as_ref(),
        names_gregorian,
        date_style,
        time_style,
    ) else {
        return false;
    };
    f.take().is_some_and(|cb| cb(&df))
}

/// Runs `f` with a borrowed cached (or uncached fallback) date-only `CFDateFormatterRef`.
pub(super) fn with_date_formatter(
    locale: &LocaleId,
    date_style: CfIndex,
    f: impl FnOnce(&CfRef) -> bool,
) -> bool {
    with_date_time_formatter(
        locale,
        date_style,
        CF_DATE_STYLE_NONE,
        is_proleptic_gregorian(locale),
        f,
    )
}

/// Runs `f` with a borrowed cached (or uncached fallback) time-only `CFDateFormatterRef`.
pub(super) fn with_time_formatter(
    locale: &LocaleId,
    time_style: CfIndex,
    f: impl FnOnce(&CfRef) -> bool,
) -> bool {
    with_date_time_formatter(locale, CF_DATE_STYLE_NONE, time_style, false, f)
}

/// Runs `f` with a borrowed cached (or uncached fallback) `CFLocaleRef`.
pub(super) fn with_locale<R>(locale: &LocaleId, f: impl FnOnce(&CfRef) -> Option<R>) -> Option<R> {
    let mut f = Some(f);
    if let Some(loc_key) = icu_locale_key(locale)
        && let Ok(res) = CF_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            let cf_loc = get_or_create_locale_in(&mut cache.locales, loc_key)?;
            f.take().and_then(|cb| cb(cf_loc))
        })
    {
        return res;
    }
    let cf_loc = create_uncached_locale(locale)?;
    f.take().and_then(|cb| cb(&cf_loc))
}

/// Looks up or computes `locale`'s cached first day of the week via `query`.
pub(super) fn get_or_insert_first_weekday(
    locale: &LocaleId,
    query: impl FnOnce(&CfRef) -> Option<Weekday>,
) -> Option<Weekday> {
    let mut query = Some(query);
    if let Some(loc_key) = icu_locale_key(locale)
        && let Ok(res) = CF_CACHE.try_with(|cell| {
            let mut cache = cell.borrow_mut();
            if let Some(&day) = cache.first_weekdays.get(&loc_key) {
                return Some(day);
            }
            let cf_loc = get_or_create_locale_in(&mut cache.locales, loc_key)?;
            let day = query.take().and_then(|cb| cb(cf_loc))?;
            cache.first_weekdays.insert(loc_key, day);
            Some(day)
        })
    {
        return res;
    }
    let cf_loc = create_uncached_locale(locale)?;
    query.take().and_then(|cb| cb(&cf_loc))
}

fn create_number_formatter(cf_loc: &CfRef, key: NumFmtKey) -> Option<CfRef> {
    // SAFETY: `cf_loc` is a valid `CFLocaleRef` and `key.style` is a valid `CFNumberFormatterStyle`.
    let nf = unsafe {
        CfRef::from_create(CFNumberFormatterCreate(
            kCFAllocatorDefault,
            cf_loc.as_ptr(),
            key.style,
        ))
    }?;

    if key.style == CF_NUMBER_STYLE_CURRENCY && key.currency.len > 0 {
        let cf_cur = cf_string_from_bytes(key.currency.as_bytes())?;
        // SAFETY: `nf` is a valid `CFNumberFormatterRef` and `cf_cur` is a valid `CFStringRef`.
        unsafe {
            CFNumberFormatterSetProperty(nf.as_ptr(), kCFNumberFormatterCurrencyCode, cf_cur.as_ptr());
        }
    }

    // SAFETY: `kCFBooleanTrue`/`kCFBooleanFalse` are CoreFoundation boolean singletons.
    let grp_bool = unsafe {
        if key.use_grouping {
            kCFBooleanTrue
        } else {
            kCFBooleanFalse
        }
    };
    // SAFETY: `nf` is a valid `CFNumberFormatterRef` and `grp_bool` is a valid `CFBooleanRef`.
    unsafe {
        CFNumberFormatterSetProperty(nf.as_ptr(), kCFNumberFormatterUseGroupingSeparator, grp_bool);
    }

    // Set MaxFractionDigits before MinFractionDigits so `min <= max` holds at every step.
    if let Some(max_f) =
        effective_max_fraction_digits(key.min_frac, key.max_frac, key.style == CF_NUMBER_STYLE_PERCENT)
    {
        let n = cf_number_i32(i32::from(max_f))?;
        // SAFETY: `nf` is valid and `n` is a valid `CFNumberRef`.
        unsafe {
            CFNumberFormatterSetProperty(
                nf.as_ptr(),
                kCFNumberFormatterMaxFractionDigits,
                n.as_ptr(),
            );
        }
    }

    if key.min_frac >= 0 {
        let n = cf_number_i32(i32::from(key.min_frac))?;
        // SAFETY: `nf` is valid and `n` is a valid `CFNumberRef`.
        unsafe {
            CFNumberFormatterSetProperty(
                nf.as_ptr(),
                kCFNumberFormatterMinFractionDigits,
                n.as_ptr(),
            );
        }
    }

    let round_num = cf_number_i32(key.rounding)?;
    // SAFETY: `nf` is valid and `round_num` holds a valid `CFNumberFormatterRoundingMode`.
    unsafe {
        CFNumberFormatterSetProperty(nf.as_ptr(), kCFNumberFormatterRoundingMode, round_num.as_ptr());
    }

    Some(nf)
}

fn create_date_formatter(
    cf_loc: &CfRef,
    utc_tz: &CfRef,
    proleptic_start: Option<&CfRef>,
    names_gregorian: bool,
    date_style: CfIndex,
    time_style: CfIndex,
) -> Option<CfRef> {
    // SAFETY: `cf_loc` is a valid `CFLocaleRef`; `date_style` and `time_style` are valid style enums.
    let df = unsafe {
        CfRef::from_create(CFDateFormatterCreate(
            kCFAllocatorDefault,
            cf_loc.as_ptr(),
            date_style,
            time_style,
        ))
    }?;
    // SAFETY: `df` is a valid `CFDateFormatterRef` and `utc_tz` is a valid `CFTimeZoneRef`.
    unsafe {
        CFDateFormatterSetProperty(df.as_ptr(), kCFDateFormatterTimeZone, utc_tz.as_ptr());
    }
    if names_gregorian {
        // Some releases of macOS keep the calendar of the region for some locales (Buddhist for `th_TH`)
        // although the identifier says `calendar=gregorian`.
        // SAFETY: `kCFGregorianCalendar` is a valid calendar identifier; the call returns an owned
        // `+1` calendar, and `df` retains the property it is given.
        unsafe {
            let calendar = CfRef::from_create(CFCalendarCreateWithIdentifier(
                kCFAllocatorDefault,
                kCFGregorianCalendar,
            ))?;
            CFDateFormatterSetProperty(df.as_ptr(), kCFDateFormatterCalendar, calendar.as_ptr());
        }
    }
    if let Some(start) = proleptic_start {
        // SAFETY: `df` is a valid `CFDateFormatterRef` and `start` is a valid `CFDateRef`.
        unsafe {
            CFDateFormatterSetProperty(
                df.as_ptr(),
                kCFDateFormatterGregorianStartDate,
                start.as_ptr(),
            );
        }
    }
    Some(df)
}
