//! Platform-first [`NativeI18nBackend`] dispatch across Web (`Intl.*`), Apple
//! (`CoreFoundation`), Windows (`icu.dll`), Android (`android.icu` bridge), and
//! built-in CLDR fallback.

use crate::format::{
    CalendarDate, CalendarTime, DateStyle, LocaleMetadata, NumberFormatOptions, RelativeUnit,
    TimeStyle, Weekday,
};
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};

#[cfg(target_os = "android")]
use super::android_icu;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use super::apple_cf;
use super::fallback;
#[cfg(target_os = "windows")]
use super::icu_capi;
#[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
use super::wasm_intl;
use super::I18nBackend;

/// Platform-first default backend.
///
/// - On `wasm32`: delegates to browser `Intl.*` APIs via `wasm-bindgen`,
///   falling back automatically to [`super::BuiltinI18nBackend`] (if enabled) or an
///   invariant fallback on unsupported APIs or runtime errors.
/// - On Apple (`macos` / `ios`): delegates directly to zero-dependency
///   `CoreFoundation.framework` (`CFLocale`, `CFNumberFormatter`,
///   `CFDateFormatter`, `CFCalendar`) with bounded thread-local caching;
///   `plural_category` and `format_relative_time` fall back cleanly to
///   [`super::BuiltinI18nBackend`] because `CoreFoundation` does not expose
///   `CFPluralRules` or `CFRelativeDateTimeFormatter` in its public C API.
/// - On Windows: delegates to dynamically loaded system `icu.dll`.
/// - On Android: delegates to the registered `android.icu` JNI bridge
///   (`packages/framework/i18n/android`) when initialized, falling back cleanly
///   to [`super::BuiltinI18nBackend`].
/// - On other native targets: delegates to [`super::BuiltinI18nBackend`] (if enabled)
///   or an invariant fallback.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NativeI18nBackend;

impl I18nBackend for NativeI18nBackend {
    fn plural_category(
        &self,
        locale: &LocaleId,
        kind: PluralKind,
        operands: PluralOperands,
    ) -> PluralCategory {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(cat) = wasm_intl::plural_category(locale, kind, operands) {
            return cat;
        }
        #[cfg(target_os = "windows")]
        if let Some(cat) = icu_capi::plural_category(locale, kind, operands) {
            return cat;
        }
        #[cfg(target_os = "android")]
        if let Some(cat) = android_icu::plural_category(locale, kind, operands) {
            return cat;
        }
        // CoreFoundation does not expose `CFPluralRules`; use pure-Rust CLDR v45+ rules.
        fallback::plural_category(locale, kind, operands)
    }

    fn format_number(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
    ) -> String {
        let mut out = String::with_capacity(28);
        self.format_number_into(locale, value, opts, &mut out);
        out
    }

    fn format_number_into(
        &self,
        locale: &LocaleId,
        value: f64,
        opts: NumberFormatOptions,
        out: &mut String,
    ) {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(formatted) = wasm_intl::format_number(locale, value, opts) {
            out.push_str(&formatted);
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if apple_cf::format_number_into(locale, value, opts, out) {
            return;
        }
        #[cfg(target_os = "windows")]
        if icu_capi::format_number_into(locale, value, opts, out) {
            return;
        }
        #[cfg(target_os = "android")]
        if android_icu::format_number_into(locale, value, opts, out) {
            return;
        }
        fallback::format_number_into(locale, value, opts, out);
    }

    fn format_integer(&self, locale: &LocaleId, value: i64) -> String {
        let mut out = String::with_capacity(28);
        self.format_integer_into(locale, value, &mut out);
        out
    }

    fn format_integer_into(&self, locale: &LocaleId, value: i64, out: &mut String) {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(formatted) = wasm_intl::format_integer(locale, value) {
            out.push_str(&formatted);
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if apple_cf::format_integer_into(locale, value, out) {
            return;
        }
        #[cfg(target_os = "windows")]
        if icu_capi::format_integer_into(locale, value, out) {
            return;
        }
        #[cfg(target_os = "android")]
        if android_icu::format_integer_into(locale, value, out) {
            return;
        }
        fallback::format_integer_into(locale, value, out);
    }

    fn format_currency(&self, locale: &LocaleId, amount: f64, currency: &str) -> String {
        let mut out = String::with_capacity(32);
        self.format_currency_into(locale, amount, currency, &mut out);
        out
    }

    fn format_currency_into(
        &self,
        locale: &LocaleId,
        amount: f64,
        currency: &str,
        out: &mut String,
    ) {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(formatted) = wasm_intl::format_currency(locale, amount, currency) {
            out.push_str(&formatted);
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if apple_cf::format_currency_into(locale, amount, currency, out) {
            return;
        }
        #[cfg(target_os = "windows")]
        if icu_capi::format_currency_into(locale, amount, currency, out) {
            return;
        }
        #[cfg(target_os = "android")]
        if android_icu::format_currency_into(locale, amount, currency, out) {
            return;
        }
        out.push_str(&fallback::format_currency(locale, amount, currency));
    }

    fn format_date(&self, locale: &LocaleId, date: CalendarDate, style: DateStyle) -> String {
        let mut out = String::with_capacity(32);
        self.format_date_into(locale, date, style, &mut out);
        out
    }

    fn format_date_into(
        &self,
        locale: &LocaleId,
        date: CalendarDate,
        style: DateStyle,
        out: &mut String,
    ) {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(formatted) = wasm_intl::format_date(locale, date, style) {
            out.push_str(&formatted);
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if apple_cf::format_date_into(locale, date, style, out) {
            return;
        }
        #[cfg(target_os = "windows")]
        if icu_capi::format_date_into(locale, date, style, out) {
            return;
        }
        #[cfg(target_os = "android")]
        if android_icu::format_date_into(locale, date, style, out) {
            return;
        }
        out.push_str(&fallback::format_date(locale, date, style));
    }

    fn format_time(&self, locale: &LocaleId, time: CalendarTime, style: TimeStyle) -> String {
        let mut out = String::with_capacity(16);
        self.format_time_into(locale, time, style, &mut out);
        out
    }

    fn format_time_into(
        &self,
        locale: &LocaleId,
        time: CalendarTime,
        style: TimeStyle,
        out: &mut String,
    ) {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(formatted) = wasm_intl::format_time(locale, time, style) {
            out.push_str(&formatted);
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if apple_cf::format_time_into(locale, time, style, out) {
            return;
        }
        #[cfg(target_os = "windows")]
        if icu_capi::format_time_into(locale, time, style, out) {
            return;
        }
        #[cfg(target_os = "android")]
        if android_icu::format_time_into(locale, time, style, out) {
            return;
        }
        out.push_str(&fallback::format_time(locale, time, style));
    }

    fn format_relative_time(
        &self,
        locale: &LocaleId,
        value: i64,
        unit: RelativeUnit,
    ) -> String {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(formatted) = wasm_intl::format_relative_time(locale, value, unit) {
            return formatted;
        }
        #[cfg(target_os = "windows")]
        {
            let mut out = String::with_capacity(28);
            if icu_capi::format_relative_time_into(locale, value, unit, &mut out) {
                return out;
            }
        }
        #[cfg(target_os = "android")]
        {
            let mut out = String::with_capacity(28);
            if android_icu::format_relative_time_into(locale, value, unit, &mut out) {
                return out;
            }
        }
        // CoreFoundation does not expose `CFRelativeDateTimeFormatter`; fall back cleanly.
        fallback::format_relative_time(locale, value, unit)
    }

    fn first_day_of_week(&self, locale: &LocaleId) -> Weekday {
        if let Some(fw) = locale.first_day_of_week_override() {
            return fw;
        }
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(day) = wasm_intl::first_day_of_week(locale) {
            return day;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Some(day) = apple_cf::first_day_of_week(locale) {
            return day;
        }
        #[cfg(target_os = "windows")]
        if let Some(day) = icu_capi::first_day_of_week(locale) {
            return day;
        }
        #[cfg(target_os = "android")]
        if let Some(day) = android_icu::first_day_of_week(locale) {
            return day;
        }
        fallback::first_day_of_week(locale)
    }

    fn locale_metadata(&self, locale: &LocaleId) -> LocaleMetadata {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom", not(feature = "cdylib")))]
        if let Some(meta) = wasm_intl::locale_metadata(locale) {
            return meta;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Some(meta) = apple_cf::locale_metadata(locale) {
            return meta;
        }
        #[cfg(target_os = "windows")]
        if let Some(meta) = icu_capi::locale_metadata(locale) {
            return meta;
        }
        #[cfg(target_os = "android")]
        if let Some(meta) = android_icu::locale_metadata(locale) {
            return meta;
        }
        fallback::locale_metadata(locale)
    }
}
