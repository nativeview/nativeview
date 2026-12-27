//! Pure-Rust / minimal-invariant fallback dispatchers used by [`super::NativeI18nBackend`]
//! when no platform-native implementation handles a capability or when a host API fails.

use std::cmp::Ordering;

#[cfg(feature = "builtin-fallback")]
use super::{BuiltinI18nBackend, I18nBackend};
use crate::collate::CollationOptions;
use crate::format::{
    CalendarDate, CalendarTime, CompactDisplay, DateStyle, DurationParts, DurationStyle,
    LocaleMetadata, NumberFormatOptions, RelativeUnit, TimeStyle, Weekday,
};
#[cfg(not(feature = "builtin-fallback"))]
use crate::format::{MeasurementSystem, currency_minor_units};
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};
use crate::tz::ZonedDateTime;

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn plural_category(
    locale: &LocaleId,
    kind: PluralKind,
    operands: PluralOperands,
) -> PluralCategory {
    BuiltinI18nBackend.plural_category(locale, kind, operands)
}

#[cfg(not(feature = "builtin-fallback"))]
#[inline]
pub(super) fn plural_category(
    _locale: &LocaleId,
    kind: PluralKind,
    operands: PluralOperands,
) -> PluralCategory {
    if kind == PluralKind::Cardinal && operands.i == 1 && operands.v == 0 {
        PluralCategory::One
    } else {
        PluralCategory::Other
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_number_into(
    locale: &LocaleId,
    value: f64,
    opts: NumberFormatOptions,
    out: &mut String,
) {
    BuiltinI18nBackend.format_number_into(locale, value, opts, out);
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_number_into(
    _locale: &LocaleId,
    value: f64,
    opts: NumberFormatOptions,
    out: &mut String,
) {
    use std::fmt::Write as _;
    if value.is_nan() {
        out.push_str("NaN");
        return;
    }
    if value.is_infinite() {
        out.push_str(if value.is_sign_negative() { "-∞" } else { "∞" });
        return;
    }
    let normalized = if value == 0.0 { 0.0 } else { value };
    if let Some(max_frac) = opts.max_fraction_digits {
        let p = (max_frac as usize).min(18);
        let _ = write!(out, "{normalized:.p$}");
    } else {
        let _ = write!(out, "{normalized}");
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_integer_into(locale: &LocaleId, value: i64, out: &mut String) {
    BuiltinI18nBackend.format_integer_into(locale, value, out);
}

#[cfg(not(feature = "builtin-fallback"))]
#[inline]
pub(super) fn format_integer_into(_locale: &LocaleId, value: i64, out: &mut String) {
    use std::fmt::Write as _;
    let _ = write!(out, "{value}");
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_currency(locale: &LocaleId, amount: f64, currency: &str) -> String {
    BuiltinI18nBackend.format_currency(locale, amount, currency)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_currency(_locale: &LocaleId, amount: f64, currency: &str) -> String {
    let normalized = if amount == 0.0 { 0.0 } else { amount };
    format!("{currency} {normalized:.2}")
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_date(locale: &LocaleId, date: CalendarDate, style: DateStyle) -> String {
    BuiltinI18nBackend.format_date(locale, date, style)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_date(_locale: &LocaleId, date: CalendarDate, _style: DateStyle) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_time(locale: &LocaleId, time: CalendarTime, style: TimeStyle) -> String {
    BuiltinI18nBackend.format_time(locale, time, style)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_time(_locale: &LocaleId, time: CalendarTime, style: TimeStyle) -> String {
    match style {
        TimeStyle::Short => format!("{:02}:{:02}", time.hour, time.minute),
        TimeStyle::Medium => format!("{:02}:{:02}:{:02}", time.hour, time.minute, time.second),
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_relative_time(
    locale: &LocaleId,
    value: i64,
    unit: RelativeUnit,
) -> String {
    BuiltinI18nBackend.format_relative_time(locale, value, unit)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_relative_time(
    _locale: &LocaleId,
    value: i64,
    unit: RelativeUnit,
) -> String {
    let abs = value.unsigned_abs();
    let unit_str = unit.as_intl_str();
    if value < 0 {
        format!("{abs} {unit_str} ago")
    } else {
        format!("in {abs} {unit_str}")
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn first_day_of_week(locale: &LocaleId) -> Weekday {
    BuiltinI18nBackend.first_day_of_week(locale)
}

#[cfg(not(feature = "builtin-fallback"))]
#[inline]
pub(super) fn first_day_of_week(locale: &LocaleId) -> Weekday {
    locale
        .first_day_of_week_override()
        .unwrap_or(Weekday::Monday)
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn locale_metadata(locale: &LocaleId) -> LocaleMetadata {
    BuiltinI18nBackend.locale_metadata(locale)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn locale_metadata(_locale: &LocaleId) -> LocaleMetadata {
    LocaleMetadata {
        decimal_separator: ".".to_owned(),
        grouping_separator: ",".to_owned(),
        currency_symbol: None,
        currency_code: None,
        measurement_system: MeasurementSystem::Metric,
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_currency_minor(
    locale: &LocaleId,
    amount_minor: i64,
    currency: &str,
) -> String {
    BuiltinI18nBackend.format_currency_minor(locale, amount_minor, currency)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_currency_minor(
    _locale: &LocaleId,
    amount_minor: i64,
    currency: &str,
) -> String {
    let minor = currency_minor_units(currency);
    let neg = if amount_minor < 0 { "-" } else { "" };
    let abs = amount_minor.unsigned_abs();
    if minor == 0 {
        format!("{neg}{currency} {abs}")
    } else {
        let scale = 10_u64.pow(minor);
        let whole = abs / scale;
        let frac = abs % scale;
        let w = minor as usize;
        format!("{neg}{currency} {whole}.{frac:0w$}")
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_zoned_date_time(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    date_style: Option<DateStyle>,
    time_style: Option<TimeStyle>,
    show_time_zone: bool,
) -> String {
    BuiltinI18nBackend.format_zoned_date_time(locale, zdt, date_style, time_style, show_time_zone)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_zoned_date_time(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    date_style: Option<DateStyle>,
    time_style: Option<TimeStyle>,
    show_time_zone: bool,
) -> String {
    let mut out = String::new();
    if let Some(ds) = date_style {
        out.push_str(&format_date(locale, zdt.date(), ds));
    }
    if let Some(ts) = time_style {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&format_time(locale, zdt.time(), ts));
    }
    if show_time_zone {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(zdt.abbreviation());
    }
    out
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_date_range(
    locale: &LocaleId,
    start: CalendarDate,
    end: CalendarDate,
    style: DateStyle,
) -> String {
    BuiltinI18nBackend.format_date_range(locale, start, end, style)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_date_range(
    locale: &LocaleId,
    start: CalendarDate,
    end: CalendarDate,
    style: DateStyle,
) -> String {
    if start == end {
        format_date(locale, start, style)
    } else {
        format!(
            "{} – {}",
            format_date(locale, start, style),
            format_date(locale, end, style)
        )
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_time_range(
    locale: &LocaleId,
    start: CalendarTime,
    end: CalendarTime,
    style: TimeStyle,
) -> String {
    BuiltinI18nBackend.format_time_range(locale, start, end, style)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_time_range(
    locale: &LocaleId,
    start: CalendarTime,
    end: CalendarTime,
    style: TimeStyle,
) -> String {
    if start == end {
        format_time(locale, start, style)
    } else {
        format!(
            "{} – {}",
            format_time(locale, start, style),
            format_time(locale, end, style)
        )
    }
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_zoned_date_time_range(
    locale: &LocaleId,
    start: &ZonedDateTime,
    end: &ZonedDateTime,
    date_style: DateStyle,
    time_style: TimeStyle,
) -> String {
    BuiltinI18nBackend.format_zoned_date_time_range(locale, start, end, date_style, time_style)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_zoned_date_time_range(
    locale: &LocaleId,
    start: &ZonedDateTime,
    end: &ZonedDateTime,
    date_style: DateStyle,
    time_style: TimeStyle,
) -> String {
    format!(
        "{} – {}",
        format_zoned_date_time(locale, start, Some(date_style), Some(time_style), true),
        format_zoned_date_time(locale, end, Some(date_style), Some(time_style), true)
    )
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_date_time_skeleton(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    skeleton: &str,
) -> String {
    BuiltinI18nBackend.format_date_time_skeleton(locale, zdt, skeleton)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_date_time_skeleton(
    _locale: &LocaleId,
    zdt: &ZonedDateTime,
    _skeleton: &str,
) -> String {
    zdt.to_rfc3339()
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_compact_number(
    locale: &LocaleId,
    value: f64,
    display: CompactDisplay,
) -> String {
    BuiltinI18nBackend.format_compact_number(locale, value, display)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_compact_number(
    _locale: &LocaleId,
    value: f64,
    _display: CompactDisplay,
) -> String {
    format!("{value}")
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_compact_currency(
    locale: &LocaleId,
    amount: f64,
    currency: &str,
    display: CompactDisplay,
) -> String {
    BuiltinI18nBackend.format_compact_currency(locale, amount, currency, display)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_compact_currency(
    _locale: &LocaleId,
    amount: f64,
    currency: &str,
    _display: CompactDisplay,
) -> String {
    format!("{currency} {amount}")
}

#[cfg(feature = "builtin-fallback")]
#[inline]
pub(super) fn format_duration(
    locale: &LocaleId,
    parts: DurationParts,
    style: DurationStyle,
) -> String {
    BuiltinI18nBackend.format_duration(locale, parts, style)
}

#[cfg(not(feature = "builtin-fallback"))]
pub(super) fn format_duration(
    _locale: &LocaleId,
    parts: DurationParts,
    _style: DurationStyle,
) -> String {
    format!("{}:{:02}:{:02}", parts.hours, parts.minutes, parts.seconds)
}

#[inline]
pub(super) fn compare_localized(
    locale: &LocaleId,
    a: &str,
    b: &str,
    opts: CollationOptions,
) -> Ordering {
    crate::collate::builtin_compare_localized(locale, a, b, opts)
}
