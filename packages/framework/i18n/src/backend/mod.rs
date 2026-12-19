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

use crate::format::{
    CalendarDate, CalendarTime, DateStyle, LocaleMetadata, NumberFormatOptions, RelativeUnit,
    TimeStyle, Weekday,
};
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};

#[cfg(any(target_os = "android", test))]
pub(crate) mod android_icu;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple_cf;
mod fallback;
#[cfg(any(target_os = "windows", all(test, target_os = "macos")))]
mod icu_capi;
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
}

/// Pure-Rust CLDR backend compiled when the `builtin-fallback` feature is active
/// (enabled by default).
///
/// Ideal for SSR, headless testing, deterministic golden snapshots, Linux, and
/// fallback when a host `Intl` API is unavailable.
#[cfg(feature = "builtin-fallback")]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinI18nBackend;

#[cfg(feature = "builtin-fallback")]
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
}
