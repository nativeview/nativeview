//! Locale-aware number, currency, calendar date/time, first-day-of-week,
//! regional metadata, and relative-time formatting.
//!
//! Top-level helper functions delegate to [`NativeI18nBackend`] (browser
//! `Intl.*` on `wasm32`, `CoreFoundation` on Apple macOS/iOS,
//! [`crate::BuiltinI18nBackend`] on other native targets / fallback).

pub(crate) mod calendar;
#[cfg(feature = "builtin-fallback")]
pub(crate) mod calendar_data;
pub(crate) mod compact;
pub(crate) mod currencies;
#[cfg(feature = "builtin-fallback")]
mod decimal;
pub(crate) mod duration;
pub(crate) mod number;
pub(crate) mod number_types;
pub(crate) mod range;
pub(crate) mod relative;
#[cfg(feature = "builtin-fallback")]
pub(crate) mod skeleton;

use crate::backend::{I18nBackend, NativeI18nBackend};
use crate::locale::LocaleId;
use crate::tz::ZonedDateTime;

pub use calendar::{
    CalendarDate, CalendarTime, DateStyle, NameWidth, TimeStyle, Weekday, days_in_month,
    effective_hour_cycle, ordered_weekdays,
};
#[cfg(feature = "builtin-fallback")]
pub use calendar::{month_name, weekday_name};
pub use compact::CompactDisplay;
pub use currencies::{
    CurrencyInfo, ISO_4217_CURRENCIES, currency_info, currency_minor_units, list_currencies,
};
pub use duration::{DurationParts, DurationStyle};
#[cfg(feature = "builtin-fallback")]
pub use number::format_currency_minor;
pub use number::{
    Currency, LocaleMetadata, MeasurementSystem, NumberFormatOptions, NumberStyle, NumberSymbols,
    RoundingMode,
};
pub use relative::{RelativeTimestampStyle, RelativeUnit};
#[cfg(feature = "builtin-fallback")]
pub use relative::{
    format_natural_relative_timestamp, format_relative_time_auto, format_timestamp_tooltip,
};

/// Formats a signed integer with locale grouping via [`NativeI18nBackend`].
#[inline]
pub fn format_integer(locale: &LocaleId, value: i64) -> String {
    NativeI18nBackend.format_integer(locale, value)
}

/// Formats a decimal number with default locale grouping via [`NativeI18nBackend`].
#[inline]
pub fn format_decimal(locale: &LocaleId, value: f64) -> String {
    NativeI18nBackend.format_number(locale, value, NumberFormatOptions::default())
}

/// Formats a number with explicit [`NumberFormatOptions`] via [`NativeI18nBackend`].
#[inline]
pub fn format_number(locale: &LocaleId, value: f64, opts: NumberFormatOptions) -> String {
    NativeI18nBackend.format_number(locale, value, opts)
}

/// Formats a monetary amount using an ISO-4217 [`Currency`] via [`NativeI18nBackend`].
#[inline]
pub fn format_currency(locale: &LocaleId, amount: f64, currency: Currency) -> String {
    NativeI18nBackend.format_currency(locale, amount, currency.as_code())
}

/// Formats a Gregorian [`CalendarDate`] using `style` via [`NativeI18nBackend`].
#[inline]
pub fn format_date(locale: &LocaleId, date: CalendarDate, style: DateStyle) -> String {
    NativeI18nBackend.format_date(locale, date, style)
}

/// Formats a wall-clock [`CalendarTime`] using `style` via [`NativeI18nBackend`].
#[inline]
pub fn format_time(locale: &LocaleId, time: CalendarTime, style: TimeStyle) -> String {
    NativeI18nBackend.format_time(locale, time, style)
}

/// Returns the locale's conventional first day of the week via [`NativeI18nBackend`].
#[inline]
pub fn first_day_of_week(locale: &LocaleId) -> Weekday {
    NativeI18nBackend.first_day_of_week(locale)
}

/// Returns resolved decimal/grouping separators, currency hints, and measurement system.
#[inline]
pub fn locale_metadata(locale: &LocaleId) -> LocaleMetadata {
    NativeI18nBackend.locale_metadata(locale)
}

/// Formats a relative time offset (negative = past, positive = future) via [`NativeI18nBackend`].
#[inline]
pub fn format_relative_time(locale: &LocaleId, value: i64, unit: RelativeUnit) -> String {
    NativeI18nBackend.format_relative_time(locale, value, unit)
}

/// Formats an exact integer minor-unit monetary amount (e.g. cents, yen, fils) for any
/// 3-letter ISO-4217 currency code via [`NativeI18nBackend`].
#[inline]
pub fn format_currency_minor_code(locale: &LocaleId, amount_minor: i64, currency: &str) -> String {
    NativeI18nBackend.format_currency_minor(locale, amount_minor, currency)
}

/// Formats a [`ZonedDateTime`] in its associated IANA timezone via [`NativeI18nBackend`].
#[inline]
pub fn format_zoned_date_time(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    date_style: Option<DateStyle>,
    time_style: Option<TimeStyle>,
    show_time_zone: bool,
) -> String {
    NativeI18nBackend.format_zoned_date_time(locale, zdt, date_style, time_style, show_time_zone)
}

/// Formats a calendar date range (deduplicating shared month/year) via [`NativeI18nBackend`].
#[inline]
pub fn format_date_range(
    locale: &LocaleId,
    start: CalendarDate,
    end: CalendarDate,
    style: DateStyle,
) -> String {
    NativeI18nBackend.format_date_range(locale, start, end, style)
}

/// Formats a wall-clock time range (deduplicating shared AM/PM) via [`NativeI18nBackend`].
#[inline]
pub fn format_time_range(
    locale: &LocaleId,
    start: CalendarTime,
    end: CalendarTime,
    style: TimeStyle,
) -> String {
    NativeI18nBackend.format_time_range(locale, start, end, style)
}

/// Formats a [`ZonedDateTime`] range via [`NativeI18nBackend`].
#[inline]
pub fn format_zoned_date_time_range(
    locale: &LocaleId,
    start: &ZonedDateTime,
    end: &ZonedDateTime,
    date_style: DateStyle,
    time_style: TimeStyle,
) -> String {
    NativeI18nBackend.format_zoned_date_time_range(locale, start, end, date_style, time_style)
}

/// Formats a [`ZonedDateTime`] using a UTS #35 custom skeleton (e.g. `"yMMMd"`, `"EEE, MMM d"`, `"Hm"`)
/// via [`NativeI18nBackend`].
#[inline]
pub fn format_date_time_skeleton(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    skeleton: &str,
) -> String {
    NativeI18nBackend.format_date_time_skeleton(locale, zdt, skeleton)
}

/// Formats a number in compact notation (`1.2K`, `54.2M`, `1.2 million`) via [`NativeI18nBackend`].
#[inline]
pub fn format_compact_number(locale: &LocaleId, value: f64, display: CompactDisplay) -> String {
    NativeI18nBackend.format_compact_number(locale, value, display)
}

/// Formats a currency amount in compact notation (`€54.2K`, `$1.2M`) via [`NativeI18nBackend`].
#[inline]
pub fn format_compact_currency(
    locale: &LocaleId,
    amount: f64,
    currency: &str,
    display: CompactDisplay,
) -> String {
    NativeI18nBackend.format_compact_currency(locale, amount, currency, display)
}

/// Formats a localized duration (`"2 hours, 15 minutes"`, `"2h 15m"`, `"2:15:00"`) via [`NativeI18nBackend`].
#[inline]
pub fn format_duration(locale: &LocaleId, parts: DurationParts, style: DurationStyle) -> String {
    NativeI18nBackend.format_duration(locale, parts, style)
}
