//! Pure-Rust CLDR backend ([`BuiltinI18nBackend`]), compiled when
//! `feature = "builtin-fallback"` is active (enabled by default).

use std::cmp::Ordering;

use crate::collate::CollationOptions;
use crate::format::{
    CalendarDate, CalendarTime, CompactDisplay, DateStyle, DurationParts, DurationStyle,
    LocaleMetadata, NumberFormatOptions, RelativeUnit, TimeStyle, Weekday,
};
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};
use crate::tz::ZonedDateTime;

use super::I18nBackend;

/// Pure-Rust CLDR backend compiled when the `builtin-fallback` feature is active
/// (enabled by default).
///
/// Ideal for SSR, headless testing, deterministic golden snapshots, Linux, and
/// fallback when a host `Intl` API is unavailable.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinI18nBackend;

impl I18nBackend for BuiltinI18nBackend {
    #[inline]
    fn plural_category(
        &self,
        locale: &LocaleId,
        kind: PluralKind,
        operands: PluralOperands,
    ) -> PluralCategory {
        crate::plural::builtin_plural_category(locale, kind, operands)
    }

    #[inline]
    fn format_number(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
    ) -> String {
        crate::format::number::builtin_format_number(locale, value, opts)
    }

    #[inline]
    fn format_number_into(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
        out: &mut String,
    ) {
        crate::format::number::builtin_format_number_into(locale, value, opts, out);
    }

    #[inline]
    fn format_integer(&self, locale: &LocaleId, value: i64) -> String {
        crate::format::number::builtin_format_integer(locale, value)
    }

    #[inline]
    fn format_integer_into(&self, locale: &LocaleId, value: i64, out: &mut String) {
        crate::format::number::builtin_format_integer_into(locale, value, out);
    }

    #[inline]
    fn format_currency(&self, locale: &LocaleId, amount: f64, currency: &str) -> String {
        crate::format::number::builtin_format_currency_code(locale, amount, currency)
    }

    #[inline]
    fn format_date(&self, locale: &LocaleId, date: CalendarDate, style: DateStyle) -> String {
        crate::format::calendar::builtin_format_date(locale, date, style)
    }

    #[inline]
    fn format_time(&self, locale: &LocaleId, time: CalendarTime, style: TimeStyle) -> String {
        crate::format::calendar::builtin_format_time(locale, time, style)
    }

    #[inline]
    fn format_relative_time(
        &self,
        locale: &LocaleId,
        value: i64,
        unit: RelativeUnit,
    ) -> String {
        crate::format::relative::builtin_format_relative_time(locale, value, unit)
    }

    #[inline]
    fn first_day_of_week(&self, locale: &LocaleId) -> Weekday {
        crate::format::calendar::builtin_first_day_of_week(locale)
    }

    #[inline]
    fn locale_metadata(&self, locale: &LocaleId) -> LocaleMetadata {
        crate::format::number::builtin_locale_metadata(locale)
    }

    #[inline]
    fn format_currency_minor(&self, locale: &LocaleId, amount_minor: i64, currency: &str) -> String {
        crate::format::number::builtin_format_currency_minor_code(locale, amount_minor, currency)
    }

    #[inline]
    fn format_zoned_date_time(
        &self,
        locale: &LocaleId,
        zdt: &ZonedDateTime,
        date_style: Option<DateStyle>,
        time_style: Option<TimeStyle>,
        show_time_zone: bool,
    ) -> String {
        let mut out = String::with_capacity(48);
        if let Some(ds) = date_style {
            out.push_str(&crate::format::calendar::builtin_format_date(
                locale,
                zdt.date(),
                ds,
            ));
        }
        if let Some(ts) = time_style {
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&crate::format::calendar::builtin_format_time(
                locale,
                zdt.time(),
                ts,
            ));
        }
        if show_time_zone {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(zdt.abbreviation());
        }
        out
    }

    #[inline]
    fn format_date_range(
        &self,
        locale: &LocaleId,
        start: CalendarDate,
        end: CalendarDate,
        style: DateStyle,
    ) -> String {
        crate::format::range::builtin_format_date_range(locale, start, end, style)
    }

    #[inline]
    fn format_time_range(
        &self,
        locale: &LocaleId,
        start: CalendarTime,
        end: CalendarTime,
        style: TimeStyle,
    ) -> String {
        crate::format::range::builtin_format_time_range(locale, start, end, style)
    }

    #[inline]
    fn format_zoned_date_time_range(
        &self,
        locale: &LocaleId,
        start: &ZonedDateTime,
        end: &ZonedDateTime,
        date_style: DateStyle,
        time_style: TimeStyle,
    ) -> String {
        crate::format::range::builtin_format_zoned_date_time_range(
            locale, start, end, date_style, time_style,
        )
    }

    #[inline]
    fn format_date_time_skeleton(
        &self,
        locale: &LocaleId,
        zdt: &ZonedDateTime,
        skeleton: &str,
    ) -> String {
        crate::format::skeleton::builtin_format_date_time_skeleton(locale, zdt, skeleton)
    }

    #[inline]
    fn format_compact_number(
        &self,
        locale: &LocaleId,
        value: f64,
        display: CompactDisplay,
    ) -> String {
        crate::format::compact::builtin_format_compact_number(locale, value, display)
    }

    #[inline]
    fn format_compact_currency(
        &self,
        locale: &LocaleId,
        amount: f64,
        currency: &str,
        display: CompactDisplay,
    ) -> String {
        crate::format::compact::builtin_format_compact_currency(locale, amount, currency, display)
    }

    #[inline]
    fn format_duration(
        &self,
        locale: &LocaleId,
        parts: DurationParts,
        style: DurationStyle,
    ) -> String {
        crate::format::duration::builtin_format_duration(locale, parts, style)
    }

    #[inline]
    fn compare_localized(
        &self,
        locale: &LocaleId,
        a: &str,
        b: &str,
        opts: CollationOptions,
    ) -> Ordering {
        crate::collate::builtin_compare_localized(locale, a, b, opts)
    }
}
