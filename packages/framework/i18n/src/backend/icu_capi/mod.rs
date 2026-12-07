//! Zero-dependency native OS ICU4C C-ABI backend (`icu.dll` on Windows 10 1903+/11;
//! live-tested on macOS against `/usr/lib/libicucore.dylib` under `#[cfg(test)]`).
//!
//! Uses bounded thread-local formatter caching and stack-resident `[u16; 128]`
//! formatting buffers so steady-state `*_into` formatting performs zero Rust
//! heap allocations, degrading cleanly to [`crate::BuiltinI18nBackend`] if `icu.dll`
//! is unavailable on older Windows builds.

mod cache;
mod ffi;

use std::ffi::{CStr, CString};
use std::ptr;

use crate::format::{
    CalendarDate, CalendarTime, DateStyle, LocaleMetadata, MeasurementSystem, NumberFormatOptions,
    NumberStyle, RelativeUnit, RoundingMode, TimeStyle, Weekday,
};
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};

use super::icu_common::{
    IcuLocaleKey, InlineKey, clamp_fraction_digits, icu_locale_key, parse_icu_locale_identifier,
};
use cache::{
    NumFmtKey, with_date_formatter, with_number_formatter, with_plural_rules, with_rel_formatter,
    with_time_formatter,
};
use ffi::{
    U_ZERO_ERROR, UDAT_LONG, UDAT_MEDIUM, UDAT_REL_UNIT_DAY, UDAT_REL_UNIT_HOUR,
    UDAT_REL_UNIT_MINUTE, UDAT_REL_UNIT_MONTH, UDAT_REL_UNIT_SECOND, UDAT_REL_UNIT_WEEK,
    UDAT_REL_UNIT_YEAR, UDAT_SHORT, UMS_SI, UMS_UK, UMS_US, UNUM_CURRENCY, UNUM_CURRENCY_SYMBOL,
    UNUM_DECIMAL, UNUM_DECIMAL_SEPARATOR_SYMBOL, UNUM_GROUPING_SEPARATOR_SYMBOL,
    UNUM_INTL_CURRENCY_SYMBOL, UNUM_PERCENT, UNUM_ROUND_CEILING, UNUM_ROUND_DOWN, UNUM_ROUND_FLOOR,
    UNUM_ROUND_HALFEVEN, UNUM_ROUND_HALFUP, UNUM_SCIENTIFIC, api, format_u16_into, u_success,
};

const MILLIS_PER_DAY: f64 = 86_400_000.0;

#[inline]
fn icu_rounding_mode(mode: RoundingMode) -> i32 {
    match mode {
        RoundingMode::HalfAwayFromZero => UNUM_ROUND_HALFUP,
        RoundingMode::HalfEven => UNUM_ROUND_HALFEVEN,
        RoundingMode::Floor => UNUM_ROUND_FLOOR,
        RoundingMode::Ceiling => UNUM_ROUND_CEILING,
        RoundingMode::Truncate => UNUM_ROUND_DOWN,
    }
}

#[inline]
fn icu_number_style(style: NumberStyle) -> i32 {
    match style {
        NumberStyle::Decimal => UNUM_DECIMAL,
        NumberStyle::Percent => UNUM_PERCENT,
        NumberStyle::Scientific => UNUM_SCIENTIFIC,
    }
}

#[inline]
fn icu_date_style(style: DateStyle) -> i32 {
    match style {
        DateStyle::Short => UDAT_SHORT,
        DateStyle::Medium => UDAT_MEDIUM,
        DateStyle::Long => UDAT_LONG,
    }
}

#[inline]
fn icu_time_style(style: TimeStyle) -> i32 {
    match style {
        TimeStyle::Short => UDAT_SHORT,
        TimeStyle::Medium => UDAT_MEDIUM,
    }
}

#[inline]
fn icu_relative_unit(unit: RelativeUnit) -> i32 {
    match unit {
        RelativeUnit::Year => UDAT_REL_UNIT_YEAR,
        RelativeUnit::Month => UDAT_REL_UNIT_MONTH,
        RelativeUnit::Week => UDAT_REL_UNIT_WEEK,
        RelativeUnit::Day => UDAT_REL_UNIT_DAY,
        RelativeUnit::Hour => UDAT_REL_UNIT_HOUR,
        RelativeUnit::Minute => UDAT_REL_UNIT_MINUTE,
        RelativeUnit::Second => UDAT_REL_UNIT_SECOND,
    }
}

/// Queries the active OS default locale via `uloc_getDefault`.
pub(crate) fn system_locale() -> Option<LocaleId> {
    let icu = api()?;
    // SAFETY: `uloc_getDefault` returns a valid NUL-terminated static/process-owned C string.
    let raw_ptr = unsafe { (icu.uloc_get_default)() };
    if raw_ptr.is_null() {
        return None;
    }
    // SAFETY: `raw_ptr` is non-null and NUL-terminated per ICU4C `uloc_getDefault` contract.
    let raw = unsafe { CStr::from_ptr(raw_ptr) }.to_str().ok()?;
    parse_icu_locale_identifier(raw)
}

/// Evaluates CLDR plural category via `uplrules_select` for exact integer operands (`v == 0`).
///
/// For fractional operands (`v > 0`, e.g. `"1.0"` vs `"1"`), returns `None` so
/// [`crate::NativeI18nBackend`] falls through to exact CLDR `PluralOperands` rules
/// because `uplrules_select(double)` cannot represent trailing fraction zeros.
pub(crate) fn plural_category(
    locale: &LocaleId,
    kind: PluralKind,
    operands: PluralOperands,
) -> Option<PluralCategory> {
    if operands.v != 0 {
        return None;
    }
    let val = operands.n;
    with_plural_rules(locale, kind, |icu, pr| {
        let mut buf = [0u16; 16];
        let mut status = U_ZERO_ERROR;
        // SAFETY: `pr` is a valid `UPluralRules*` and `buf` has capacity 16 UTF-16 code units.
        let len = unsafe {
            (icu.uplrules_select)(pr, val, buf.as_mut_ptr(), buf.len() as i32, &mut status)
        };
        if !u_success(status) || len <= 0 || (len as usize) > buf.len() {
            return None;
        }
        let mut ascii = [0u8; 16];
        for (i, &u) in buf[..len as usize].iter().enumerate() {
            if u > 0x7f {
                return None;
            }
            ascii[i] = u as u8;
        }
        let kw = std::str::from_utf8(&ascii[..len as usize]).ok()?;
        match kw {
            "zero" => Some(PluralCategory::Zero),
            "one" => Some(PluralCategory::One),
            "two" => Some(PluralCategory::Two),
            "few" => Some(PluralCategory::Few),
            "many" => Some(PluralCategory::Many),
            "other" => Some(PluralCategory::Other),
            _ => None,
        }
    })
}

/// Formats `value` into `out` via `unum_formatDouble` with cached `UNumberFormat`.
pub(crate) fn format_number_into(
    locale: &LocaleId,
    value: f64,
    opts: NumberFormatOptions,
    out: &mut String,
) -> bool {
    let (min_frac, max_frac) = clamp_fraction_digits(opts);
    let key_base = NumFmtKey {
        style: icu_number_style(opts.style),
        rounding: icu_rounding_mode(opts.rounding_mode),
        min_frac,
        max_frac,
        use_grouping: opts.use_grouping,
        currency: InlineKey::empty(),
        locale: IcuLocaleKey::empty(),
    };
    let normalized = if value == 0.0 { 0.0 } else { value };
    with_number_formatter(locale, key_base, |icu, nf| {
        format_u16_into(out, |buf, cap, status| {
            // SAFETY: `nf` is a valid `UNumberFormat*` and `buf` has `cap` UTF-16 units.
            unsafe { (icu.unum_format_double)(nf, normalized, buf, cap, ptr::null_mut(), status) }
        })
    })
}

/// Formats a signed 64-bit integer with full 64-bit precision via `unum_formatInt64`.
pub(crate) fn format_integer_into(locale: &LocaleId, value: i64, out: &mut String) -> bool {
    let key_base = NumFmtKey {
        style: UNUM_DECIMAL,
        rounding: UNUM_ROUND_HALFUP,
        min_frac: 0,
        max_frac: 0,
        use_grouping: true,
        currency: InlineKey::empty(),
        locale: IcuLocaleKey::empty(),
    };
    with_number_formatter(locale, key_base, |icu, nf| {
        format_u16_into(out, |buf, cap, status| {
            // SAFETY: `nf` is a valid `UNumberFormat*` and `buf` has `cap` UTF-16 units.
            unsafe { (icu.unum_format_int64)(nf, value, buf, cap, ptr::null_mut(), status) }
        })
    })
}

/// Formats a monetary amount via `UNUM_CURRENCY` + `UNUM_CURRENCY_CODE` + `unum_formatDouble`.
pub(crate) fn format_currency_into(
    locale: &LocaleId,
    amount: f64,
    currency: &str,
    out: &mut String,
) -> bool {
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    let Some(cur_key) = InlineKey::<8>::from_bytes_upper(currency.as_bytes()) else {
        return false;
    };
    let key_base = NumFmtKey {
        style: UNUM_CURRENCY,
        rounding: UNUM_ROUND_HALFUP,
        min_frac: -1,
        max_frac: -1,
        use_grouping: true,
        currency: cur_key,
        locale: IcuLocaleKey::empty(),
    };
    let normalized = if amount == 0.0 { 0.0 } else { amount };
    with_number_formatter(locale, key_base, |icu, nf| {
        format_u16_into(out, |buf, cap, status| {
            // SAFETY: `nf` is a valid `UNUM_CURRENCY` `UNumberFormat*` configured with `cur_key`.
            unsafe { (icu.unum_format_double)(nf, normalized, buf, cap, ptr::null_mut(), status) }
        })
    })
}

/// Formats `date` into `out` via `udat_format` in UTC (proleptic Gregorian when Gregorian).
pub(crate) fn format_date_into(
    locale: &LocaleId,
    date: CalendarDate,
    style: DateStyle,
    out: &mut String,
) -> bool {
    let millis = (date.days_since_unix_epoch() as f64) * MILLIS_PER_DAY;
    with_date_formatter(locale, icu_date_style(style), |icu, df| {
        format_u16_into(out, |buf, cap, status| {
            // SAFETY: `df` is a valid `UDateFormat*` and `buf` has `cap` UTF-16 units.
            unsafe { (icu.udat_format)(df, millis, buf, cap, ptr::null_mut(), status) }
        })
    })
}

/// Formats wall-clock `time` into `out` via `udat_format` in UTC honoring `-u-hc-*` / `-u-nu-*`.
pub(crate) fn format_time_into(
    locale: &LocaleId,
    time: CalendarTime,
    style: TimeStyle,
    out: &mut String,
) -> bool {
    let secs = i32::from(time.hour) * 3600 + i32::from(time.minute) * 60 + i32::from(time.second);
    let millis = f64::from(secs) * 1000.0;
    with_time_formatter(locale, icu_time_style(style), |icu, df| {
        format_u16_into(out, |buf, cap, status| {
            // SAFETY: `df` is a valid `UDateFormat*` and `buf` has `cap` UTF-16 units.
            unsafe { (icu.udat_format)(df, millis, buf, cap, ptr::null_mut(), status) }
        })
    })
}

/// Formats a numeric relative time offset via `ureldatefmt_formatNumeric`.
pub(crate) fn format_relative_time_into(
    locale: &LocaleId,
    value: i64,
    unit: RelativeUnit,
    out: &mut String,
) -> bool {
    let icu_unit = icu_relative_unit(unit);
    let offset = value as f64;
    with_rel_formatter(locale, |icu, rf| {
        format_u16_into(out, |buf, cap, status| {
            // SAFETY: `rf` is a valid `URelativeDateTimeFormatter*` and `buf` has `cap` UTF-16 units.
            unsafe { (icu.ureldatefmt_format_numeric)(rf, offset, icu_unit, buf, cap, status) }
        })
    })
}

/// Returns `locale`'s first day of the week via `ucal_open` + `ucal_getAttribute`.
pub(crate) fn first_day_of_week(locale: &LocaleId) -> Option<Weekday> {
    cache::first_day_of_week(locale)
}

/// Queries OS locale metadata via `unum_getSymbol` and `ulocdata_getMeasurementSystem`.
pub(crate) fn locale_metadata(locale: &LocaleId) -> Option<LocaleMetadata> {
    let icu = api()?;
    let key_base = NumFmtKey {
        style: UNUM_DECIMAL,
        rounding: UNUM_ROUND_HALFUP,
        min_frac: -1,
        max_frac: -1,
        use_grouping: true,
        currency: InlineKey::empty(),
        locale: IcuLocaleKey::empty(),
    };

    let mut decimal_separator = String::new();
    let mut grouping_separator = String::new();
    let mut currency_symbol = String::new();
    let mut currency_code = String::new();

    let got_symbols = with_number_formatter(locale, key_base, |icu_ref, nf| {
        let ok_dec = format_u16_into(&mut decimal_separator, |buf, cap, status| {
            // SAFETY: `nf` is a valid `UNumberFormat*`.
            unsafe { (icu_ref.unum_get_symbol)(nf, UNUM_DECIMAL_SEPARATOR_SYMBOL, buf, cap, status) }
        });
        let _ = format_u16_into(&mut grouping_separator, |buf, cap, status| {
            // SAFETY: `nf` is a valid `UNumberFormat*`.
            unsafe { (icu_ref.unum_get_symbol)(nf, UNUM_GROUPING_SEPARATOR_SYMBOL, buf, cap, status) }
        });
        let _ = format_u16_into(&mut currency_symbol, |buf, cap, status| {
            // SAFETY: `nf` is a valid `UNumberFormat*`.
            unsafe { (icu_ref.unum_get_symbol)(nf, UNUM_CURRENCY_SYMBOL, buf, cap, status) }
        });
        let _ = format_u16_into(&mut currency_code, |buf, cap, status| {
            // SAFETY: `nf` is a valid `UNumberFormat*`.
            unsafe { (icu_ref.unum_get_symbol)(nf, UNUM_INTL_CURRENCY_SYMBOL, buf, cap, status) }
        });
        ok_dec
    });
    if !got_symbols {
        return None;
    }

    let measurement_system = query_measurement_system(icu, locale).unwrap_or_else(|| {
        match locale.region() {
            Some("US") => MeasurementSystem::Us,
            Some("GB" | "UK") => MeasurementSystem::Uk,
            _ => MeasurementSystem::Metric,
        }
    });

    Some(LocaleMetadata {
        decimal_separator,
        grouping_separator,
        currency_symbol: (!currency_symbol.is_empty()).then_some(currency_symbol),
        currency_code: (currency_code.len() == 3 && currency_code != "XXX")
            .then_some(currency_code),
        measurement_system,
    })
}

fn query_measurement_system(icu: &'static ffi::IcuApi, locale: &LocaleId) -> Option<MeasurementSystem> {
    let get_ms = icu.ulocdata_get_measurement_system?;
    let mut status = U_ZERO_ERROR;
    let raw = if let Some(loc_key) = icu_locale_key(locale) {
        // SAFETY: `loc_key.as_cstr_ptr()` is a valid NUL-terminated ICU locale identifier.
        unsafe { get_ms(loc_key.as_cstr_ptr(), &mut status) }
    } else {
        let mut s = String::with_capacity(64);
        locale.write_icu_identifier(&mut s).ok()?;
        let cstr = CString::new(s).ok()?;
        // SAFETY: `cstr` is a valid NUL-terminated ICU locale identifier.
        unsafe { get_ms(cstr.as_ptr(), &mut status) }
    };
    if !u_success(status) {
        return None;
    }
    match raw {
        UMS_US => Some(MeasurementSystem::Us),
        UMS_UK => Some(MeasurementSystem::Uk),
        UMS_SI => Some(MeasurementSystem::Metric),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::CalendarDate;

    fn loc(tag: &str) -> LocaleId {
        LocaleId::parse(tag).expect("valid test locale")
    }

    #[test]
    fn icu_capi_formats_all_capabilities_live() {
        assert!(
            system_locale().is_some(),
            "uloc_getDefault should return a valid LocaleId"
        );

        // Plurals (cardinal & ordinal, integer exactness, fractional falls back with None)
        assert_eq!(
            plural_category(&loc("en-US"), PluralKind::Cardinal, PluralOperands::from_int(1)),
            Some(PluralCategory::One)
        );
        assert_eq!(
            plural_category(&loc("en-US"), PluralKind::Cardinal, PluralOperands::from_int(2)),
            Some(PluralCategory::Other)
        );
        assert_eq!(
            plural_category(&loc("en-US"), PluralKind::Ordinal, PluralOperands::from_int(3)),
            Some(PluralCategory::Few)
        );
        assert_eq!(
            plural_category(&loc("pl-PL"), PluralKind::Cardinal, PluralOperands::from_int(3)),
            Some(PluralCategory::Few)
        );
        assert_eq!(
            plural_category(&loc("ar-EG"), PluralKind::Cardinal, PluralOperands::from_int(15)),
            Some(PluralCategory::Many)
        );
        assert_eq!(
            plural_category(
                &loc("en-US"),
                PluralKind::Cardinal,
                PluralOperands::parse("1.0").expect("1.0")
            ),
            None,
            "fractional operands must fall back to exact PluralOperands rules"
        );

        // Exact 64-bit integer + negative zero + styles
        let mut buf = String::new();
        assert!(format_integer_into(&loc("en-US"), i64::MIN, &mut buf));
        assert_eq!(buf, "-9,223,372,036,854,775,808");

        buf.clear();
        assert!(format_number_into(
            &loc("en-US"),
            -0.0,
            NumberFormatOptions::default(),
            &mut buf
        ));
        assert_eq!(buf, "0");

        buf.clear();
        assert!(format_number_into(
            &loc("ar-EG-u-nu-arab"),
            1234.56,
            NumberFormatOptions::default(),
            &mut buf
        ));
        assert!(buf.contains('١') && buf.contains('٢'), "got {buf}");

        buf.clear();
        assert!(format_currency_into(&loc("en-US"), 1234.5, "USD", &mut buf));
        assert_eq!(buf, "$1,234.50");

        // Date (proleptic Gregorian + Japanese calendar) & Time (`-u-hc-h12`)
        let d = CalendarDate::new(2026, 3, 5).expect("valid date");
        buf.clear();
        assert!(format_date_into(&loc("ja-JP-u-ca-japanese"), d, DateStyle::Long, &mut buf));
        assert!(buf.contains("令和") && buf.contains('8'), "got {buf}");

        let old = CalendarDate::new(1500, 1, 1).expect("valid pre-1582 date");
        buf.clear();
        assert!(format_date_into(&loc("en-US"), old, DateStyle::Long, &mut buf));
        assert!(buf.contains("1500") && buf.contains("January"), "got {buf}");

        let t = CalendarTime::new(14, 30, 5).expect("valid time");
        buf.clear();
        assert!(format_time_into(&loc("de-DE-u-hc-h12"), t, TimeStyle::Short, &mut buf));
        assert!(buf.contains("2:30") && !buf.contains("14:30"), "got {buf}");

        // Relative time
        buf.clear();
        assert!(format_relative_time_into(&loc("en-US"), -3, RelativeUnit::Day, &mut buf));
        assert!(buf.contains('3') && (buf.contains("day") || buf.contains("Day")), "got {buf}");

        // First day of week
        assert_eq!(first_day_of_week(&loc("en-US")), Some(Weekday::Sunday));
        assert_eq!(first_day_of_week(&loc("de-DE")), Some(Weekday::Monday));
        assert_eq!(first_day_of_week(&loc("ar-EG")), Some(Weekday::Saturday));

        // Locale metadata
        let us = locale_metadata(&loc("en-US")).expect("en-US metadata");
        assert_eq!(us.decimal_separator, ".");
        assert_eq!(us.grouping_separator, ",");
        assert_eq!(us.currency_code.as_deref(), Some("USD"));
        assert_eq!(us.measurement_system, MeasurementSystem::Us);

        let gb = locale_metadata(&loc("en-GB")).expect("en-GB metadata");
        assert_eq!(gb.measurement_system, MeasurementSystem::Uk);

        let de = locale_metadata(&loc("de-DE")).expect("de-DE metadata");
        assert_eq!(de.decimal_separator, ",");
        assert_eq!(de.measurement_system, MeasurementSystem::Metric);

        // Cache eviction stress across > CACHE_CAPACITY (32) distinct locales/keys
        let tags = [
            "en-US", "de-DE", "fr-FR", "ja-JP", "zh-CN", "ar-EG", "es-ES", "it-IT", "pt-BR",
            "ko-KR", "ru-RU", "pl-PL", "sv-SE", "th-TH", "he-IL", "uk-UA", "hi-IN", "cs-CZ",
            "nl-NL", "tr-TR", "vi-VN", "id-ID", "da-DK", "fi-FI", "nb-NO", "el-GR", "hu-HU",
            "ro-RO", "sk-SK", "bg-BG", "hr-HR", "lt-LT", "lv-LV", "et-EE", "sl-SI", "ca-ES",
        ];
        for i in 0..200 {
            let l = loc(tags[i % tags.len()]);
            buf.clear();
            assert!(format_integer_into(&l, i as i64 * 1_000, &mut buf));
            buf.clear();
            assert!(format_date_into(&l, d, DateStyle::Short, &mut buf));
            assert!(first_day_of_week(&l).is_some());
        }
    }
}
