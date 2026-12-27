//! Platform-first [`I18nBackend`] abstraction with zero-vtable static dispatch.
//!
//! - On `wasm32`, [`NativeI18nBackend`] delegates directly to the browser's
//!   built-in `Intl.PluralRules`, `Intl.NumberFormat`, `Intl.DateTimeFormat`,
//!   `Intl.RelativeTimeFormat`, and cached `Intl.Locale.weekInfo` APIs (zero
//!   bytes of CLDR tables when `default-features = false`).
//! - On Apple targets (`macos` / `ios`), [`NativeI18nBackend`] delegates
//!   directly to zero-dependency `CoreFoundation.framework` (`CFLocale`,
//!   `CFNumberFormatter`, `CFDateFormatter`, `CFCalendar`) with thread-local
//!   bounded formatter caching, falling back to [`BuiltinI18nBackend`] strictly
//!   for capabilities `CoreFoundation` does not expose in its public C API
//!   (`plural_category` and `format_relative_time`).
//! - On other native targets (Linux, Windows, Android, SSR), [`NativeI18nBackend`]
//!   falls back cleanly to [`BuiltinI18nBackend`] (when `builtin-fallback` is
//!   enabled) or a minimal invariant fallback.

use std::cmp::Ordering;

use crate::collate::CollationOptions;
use crate::format::{
    CalendarDate, CalendarTime, CompactDisplay, DateStyle, DurationParts, DurationStyle,
    LocaleMetadata, NumberFormatOptions, RelativeUnit, TimeStyle, Weekday,
};
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};
use crate::tz::ZonedDateTime;

#[cfg(any(target_os = "android", test))]
pub(crate) mod android_icu;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod apple_cf;
#[cfg(feature = "builtin-fallback")]
mod builtin;
mod fallback;
#[cfg(any(target_os = "windows", all(test, target_os = "macos")))]
pub(crate) mod icu_capi;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    test
))]
mod icu_common;
mod native;
#[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
mod wasm_intl;
#[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
pub(crate) mod wasm_intl_ext;

#[cfg(feature = "builtin-fallback")]
pub use builtin::BuiltinI18nBackend;
pub use native::NativeI18nBackend;

/// Queries the active OS user locale when supported by the native platform
/// (`CFLocaleCopyCurrent` on macOS/iOS, `uloc_getDefault` via `icu.dll` on
/// Windows 10 1903+/11, and `uloc_getDefault` via NDK `libicu.so` on Android
/// API 31+), returning `None` on platforms without a native query implementation.
pub fn system_locale() -> Option<LocaleId> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        apple_cf::system_locale()
    }
    #[cfg(target_os = "windows")]
    {
        icu_capi::system_locale()
    }
    #[cfg(target_os = "android")]
    {
        android_icu::system_locale().or_else(icu_common::android_system_locale)
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android"
    )))]
    {
        None
    }
}

/// Typed platform backend for CLDR pluralization, number/currency/date/time/relative
/// formatting, and locale calendar/regional metadata.
///
/// Designed for direct generic dispatch (`Translator<B = NativeI18nBackend>`)
/// with zero dynamic dispatch overhead by default.
pub trait I18nBackend {
    /// Evaluates the CLDR plural category for `locale`, `kind`, and `operands`.
    fn plural_category(
        &self,
        locale: &LocaleId,
        kind: PluralKind,
        operands: PluralOperands,
    ) -> PluralCategory;

    /// Formats a floating-point number with locale-specific grouping and decimal rules.
    fn format_number(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
    ) -> String;

    /// Formats a floating-point number directly into `out`.
    fn format_number_into(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
        out: &mut String,
    ) {
        out.push_str(&self.format_number(locale, value, opts));
    }

    /// Formats a 64-bit signed integer with locale-specific grouping.
    ///
    /// Backends may override this to preserve full 64-bit precision beyond
    /// `f64`'s 53-bit significand (`i64::MIN` / `i64::MAX`).
    fn format_integer(&self, locale: &LocaleId, value: i64) -> String {
        self.format_number(
            locale,
            value as f64,
            NumberFormatOptions {
                min_fraction_digits: Some(0),
                max_fraction_digits: Some(0),
                ..NumberFormatOptions::default()
            },
        )
    }

    /// Formats a 64-bit signed integer directly into `out`.
    fn format_integer_into(&self, locale: &LocaleId, value: i64, out: &mut String) {
        out.push_str(&self.format_integer(locale, value));
    }

    /// Formats a monetary amount using an ISO-4217 currency code (e.g. `"USD"`, `"EUR"`, `"JPY"`).
    fn format_currency(&self, locale: &LocaleId, amount: f64, currency: &str) -> String;

    /// Formats a monetary amount directly into `out`.
    fn format_currency_into(
        &self,
        locale: &LocaleId,
        amount: f64,
        currency: &str,
        out: &mut String,
    ) {
        out.push_str(&self.format_currency(locale, amount, currency));
    }

    /// Formats a Gregorian [`CalendarDate`] using `style` (`Short`, `Medium`, `Long`).
    fn format_date(&self, locale: &LocaleId, date: CalendarDate, style: DateStyle) -> String;

    /// Formats a Gregorian [`CalendarDate`] directly into `out`.
    fn format_date_into(
        &self,
        locale: &LocaleId,
        date: CalendarDate,
        style: DateStyle,
        out: &mut String,
    ) {
        out.push_str(&self.format_date(locale, date, style));
    }

    /// Formats a wall-clock [`CalendarTime`] using `style` (`Short`, `Medium`),
    /// honoring `-u-hc-*` hour-cycle overrides.
    fn format_time(&self, locale: &LocaleId, time: CalendarTime, style: TimeStyle) -> String {
        fallback::format_time(locale, time, style)
    }

    /// Formats a wall-clock [`CalendarTime`] directly into `out`.
    fn format_time_into(
        &self,
        locale: &LocaleId,
        time: CalendarTime,
        style: TimeStyle,
        out: &mut String,
    ) {
        out.push_str(&self.format_time(locale, time, style));
    }

    /// Formats a relative time offset (negative = past, positive = future).
    fn format_relative_time(
        &self,
        locale: &LocaleId,
        value: i64,
        unit: RelativeUnit,
    ) -> String;

    /// Returns the locale's conventional first day of the week (`Sunday`, `Monday`, `Saturday`, ...).
    fn first_day_of_week(&self, locale: &LocaleId) -> Weekday;

    /// Returns resolved decimal/grouping separators, currency hints, and measurement system.
    fn locale_metadata(&self, locale: &LocaleId) -> LocaleMetadata {
        fallback::locale_metadata(locale)
    }

    /// Formats an exact integer monetary amount in minor units (cents, yen, fils) for any
    /// 3-letter ISO-4217 currency code with zero floating-point drift.
    fn format_currency_minor(&self, locale: &LocaleId, amount_minor: i64, currency: &str) -> String {
        fallback::format_currency_minor(locale, amount_minor, currency)
    }

    /// Formats a [`ZonedDateTime`] in its associated timezone.
    fn format_zoned_date_time(
        &self,
        locale: &LocaleId,
        zdt: &ZonedDateTime,
        date_style: Option<DateStyle>,
        time_style: Option<TimeStyle>,
        show_time_zone: bool,
    ) -> String {
        fallback::format_zoned_date_time(locale, zdt, date_style, time_style, show_time_zone)
    }

    /// Formats a range between two calendar dates, deduplicating shared month/year fields.
    fn format_date_range(
        &self,
        locale: &LocaleId,
        start: CalendarDate,
        end: CalendarDate,
        style: DateStyle,
    ) -> String {
        fallback::format_date_range(locale, start, end, style)
    }

    /// Formats a range between two wall-clock times, deduplicating shared AM/PM markers.
    fn format_time_range(
        &self,
        locale: &LocaleId,
        start: CalendarTime,
        end: CalendarTime,
        style: TimeStyle,
    ) -> String {
        fallback::format_time_range(locale, start, end, style)
    }

    /// Formats a range between two [`ZonedDateTime`] instants.
    fn format_zoned_date_time_range(
        &self,
        locale: &LocaleId,
        start: &ZonedDateTime,
        end: &ZonedDateTime,
        date_style: DateStyle,
        time_style: TimeStyle,
    ) -> String {
        fallback::format_zoned_date_time_range(locale, start, end, date_style, time_style)
    }

    /// Formats a [`ZonedDateTime`] using a UTS #35 custom skeleton (e.g. `"yMMMd"`, `"Hm"`).
    fn format_date_time_skeleton(
        &self,
        locale: &LocaleId,
        zdt: &ZonedDateTime,
        skeleton: &str,
    ) -> String {
        fallback::format_date_time_skeleton(locale, zdt, skeleton)
    }

    /// Formats a number in compact notation (`1.2K`, `54.2M`, `1.2 million`).
    fn format_compact_number(
        &self,
        locale: &LocaleId,
        value: f64,
        display: CompactDisplay,
    ) -> String {
        fallback::format_compact_number(locale, value, display)
    }

    /// Formats a currency amount in compact notation (`€54.2K`, `$1.2M`).
    fn format_compact_currency(
        &self,
        locale: &LocaleId,
        amount: f64,
        currency: &str,
        display: CompactDisplay,
    ) -> String {
        fallback::format_compact_currency(locale, amount, currency, display)
    }

    /// Formats a localized duration (`"2 hours, 15 minutes"`, `"2h 15m"`, `"2:15:00"`).
    fn format_duration(
        &self,
        locale: &LocaleId,
        parts: DurationParts,
        style: DurationStyle,
    ) -> String {
        fallback::format_duration(locale, parts, style)
    }

    /// Compares two strings according to locale collation rules (`Intl.Collator` semantics).
    fn compare_localized(
        &self,
        locale: &LocaleId,
        a: &str,
        b: &str,
        opts: CollationOptions,
    ) -> Ordering {
        fallback::compare_localized(locale, a, b, opts)
    }
}

impl<B: I18nBackend + ?Sized> I18nBackend for &B {
    #[inline]
    fn plural_category(
        &self,
        locale: &LocaleId,
        kind: PluralKind,
        operands: PluralOperands,
    ) -> PluralCategory {
        (**self).plural_category(locale, kind, operands)
    }

    #[inline]
    fn format_number(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
    ) -> String {
        (**self).format_number(locale, value, opts)
    }

    #[inline]
    fn format_number_into(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
        out: &mut String,
    ) {
        (**self).format_number_into(locale, value, opts, out);
    }

    #[inline]
    fn format_integer(&self, locale: &LocaleId, value: i64) -> String {
        (**self).format_integer(locale, value)
    }

    #[inline]
    fn format_integer_into(&self, locale: &LocaleId, value: i64, out: &mut String) {
        (**self).format_integer_into(locale, value, out);
    }

    #[inline]
    fn format_currency(&self, locale: &LocaleId, amount: f64, currency: &str) -> String {
        (**self).format_currency(locale, amount, currency)
    }

    #[inline]
    fn format_currency_into(
        &self,
        locale: &LocaleId,
        amount: f64,
        currency: &str,
        out: &mut String,
    ) {
        (**self).format_currency_into(locale, amount, currency, out);
    }

    #[inline]
    fn format_date(&self, locale: &LocaleId, date: CalendarDate, style: DateStyle) -> String {
        (**self).format_date(locale, date, style)
    }

    #[inline]
    fn format_date_into(
        &self,
        locale: &LocaleId,
        date: CalendarDate,
        style: DateStyle,
        out: &mut String,
    ) {
        (**self).format_date_into(locale, date, style, out);
    }

    #[inline]
    fn format_time(&self, locale: &LocaleId, time: CalendarTime, style: TimeStyle) -> String {
        (**self).format_time(locale, time, style)
    }

    #[inline]
    fn format_time_into(
        &self,
        locale: &LocaleId,
        time: CalendarTime,
        style: TimeStyle,
        out: &mut String,
    ) {
        (**self).format_time_into(locale, time, style, out);
    }

    #[inline]
    fn format_relative_time(
        &self,
        locale: &LocaleId,
        value: i64,
        unit: RelativeUnit,
    ) -> String {
        (**self).format_relative_time(locale, value, unit)
    }

    #[inline]
    fn first_day_of_week(&self, locale: &LocaleId) -> Weekday {
        (**self).first_day_of_week(locale)
    }

    #[inline]
    fn locale_metadata(&self, locale: &LocaleId) -> LocaleMetadata {
        (**self).locale_metadata(locale)
    }

    #[inline]
    fn format_currency_minor(&self, locale: &LocaleId, amount_minor: i64, currency: &str) -> String {
        (**self).format_currency_minor(locale, amount_minor, currency)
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
        (**self).format_zoned_date_time(locale, zdt, date_style, time_style, show_time_zone)
    }

    #[inline]
    fn format_date_range(
        &self,
        locale: &LocaleId,
        start: CalendarDate,
        end: CalendarDate,
        style: DateStyle,
    ) -> String {
        (**self).format_date_range(locale, start, end, style)
    }

    #[inline]
    fn format_time_range(
        &self,
        locale: &LocaleId,
        start: CalendarTime,
        end: CalendarTime,
        style: TimeStyle,
    ) -> String {
        (**self).format_time_range(locale, start, end, style)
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
        (**self).format_zoned_date_time_range(locale, start, end, date_style, time_style)
    }

    #[inline]
    fn format_date_time_skeleton(
        &self,
        locale: &LocaleId,
        zdt: &ZonedDateTime,
        skeleton: &str,
    ) -> String {
        (**self).format_date_time_skeleton(locale, zdt, skeleton)
    }

    #[inline]
    fn format_compact_number(
        &self,
        locale: &LocaleId,
        value: f64,
        display: CompactDisplay,
    ) -> String {
        (**self).format_compact_number(locale, value, display)
    }

    #[inline]
    fn format_compact_currency(
        &self,
        locale: &LocaleId,
        amount: f64,
        currency: &str,
        display: CompactDisplay,
    ) -> String {
        (**self).format_compact_currency(locale, amount, currency, display)
    }

    #[inline]
    fn format_duration(
        &self,
        locale: &LocaleId,
        parts: DurationParts,
        style: DurationStyle,
    ) -> String {
        (**self).format_duration(locale, parts, style)
    }

    #[inline]
    fn compare_localized(
        &self,
        locale: &LocaleId,
        a: &str,
        b: &str,
        opts: CollationOptions,
    ) -> Ordering {
        (**self).compare_localized(locale, a, b, opts)
    }
}
