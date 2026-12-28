//! Platform-first, `wasm32`-ready CLDR internationalization and localization for Native View Engine.
//!
//! `nativeview-i18n` delegates number, currency, date, time, relative-time, plural, and calendar
//! formatting to native OS and browser APIs first — Apple `CoreFoundation` on macOS/iOS, Windows
//! system `icu.dll` (Windows 10 1903+/11) on Windows, Android NDK `libicu.so` locale discovery on
//! Android API 31+, and browser `Intl.*` on `wasm32` — while providing a pure-Rust CLDR v45+
//! fallback ([`BuiltinI18nBackend`]) for Linux, Android formatting, older Windows builds, SSR, and
//! deterministic headless tests. Re-exported from the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate as `nativeview::i18n`.
//!
//! ![nativeview-i18n Locales, Plurals, and RTL Direction](https://nativeview.org/assets/docs/framework-i18n.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview-i18n` directly or enable the default `ui` feature on `nativeview`:
//!
//! ```toml
//! [dependencies]
//! nativeview-i18n = "0.1"
//! ```
//!
//! Parse BCP-47 locales (including `-u-` Unicode extensions), build a validated [`MessageCatalog`],
//! and format ICU MessageFormat templates with CLDR plural rules through [`Translator`]:
//!
//! ```rust
//! use nativeview_i18n::{
//!     BuiltinI18nBackend, CalendarDate, Currency, DateStyle, LocaleId, MessageArgs,
//!     MessageCatalog, Translator,
//! };
//!
//! # fn main() -> Result<(), nativeview_i18n::I18nError> {
//! let en = LocaleId::parse("en-US")?;
//! let de = LocaleId::parse("de-DE")?;
//!
//! let mut catalog = MessageCatalog::new(en.clone());
//! catalog.insert(
//!     en.clone(),
//!     "items",
//!     "{count, plural, =0 {No items} one {# item} other {# items}}",
//! )?;
//! catalog.insert(
//!     de.clone(),
//!     "items",
//!     "{count, plural, =0 {Keine Artikel} one {# Artikel} other {# Artikel}}",
//! )?;
//!
//! let tr = Translator::with_backend(catalog, de, BuiltinI18nBackend);
//! let args = MessageArgs::new().with("count", 3);
//! assert_eq!(tr.t_args("items", &args), "3 Artikel");
//! assert_eq!(tr.format_currency(1299.5, Currency::Eur.as_code()), "1.299,50\u{a0}€");
//!
//! let date = CalendarDate::new(2026, 3, 15)?;
//! assert_eq!(tr.format_date(date, DateStyle::Short), "15.03.2026");
//! # Ok(())
//! # }
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `builtin-fallback` | yes | Pure-Rust CLDR v45+ plural rules and number/currency/calendar/relative-time formatting tables. Disable on `wasm32` (`default-features = false`) to rely solely on browser `Intl.*` with zero bundled CLDR tables. |
//!
//! ## Architecture & Key Types
//!
//! - **Platform-first [`I18nBackend`]**: [`Translator<B = NativeI18nBackend>`] uses static generic
//!   dispatch (zero vtable by default). On `wasm32`, [`NativeI18nBackend`] calls browser `Intl.*`
//!   APIs directly; on Apple targets it calls `CoreFoundation.framework` (`CFLocale`,
//!   `CFNumberFormatter`, `CFDateFormatter`, `CFCalendar`); on Windows it dynamically loads system
//!   `icu.dll` (`unum_*`, `udat_*`, `ucal_*`, `uplrules_*`, `ureldatefmt_*`, `uloc_*`, `ulocdata_*`)
//!   with bounded thread-local caching; elsewhere it uses the built-in CLDR backend.
//! - **BCP-47 Locales & RTL** ([`locale`]): zero-alloc inline [`LocaleId`] parsing with `-u-ca-*`,
//!   `-u-fw-*`, `-u-hc-*`, and `-u-nu-*` [`UnicodeExtensions`], [`LocaleDirection`], and selective
//!   [`IconMirrorPolicy`] mirroring.
//! - **ICU MessageFormat & Catalogs** ([`message`], [`catalog`]): bounded-recursion parser
//!   ([`parse_message`], [`format_message`]), [`MessageCatalog`] fallback chains, and structured
//!   [`MissingKeyDiagnostic`] reporting.
//! - **CLDR Formatting & Plurals** ([`mod@format`], [`plural`]): cardinal/ordinal [`plural_category`]
//!   with exact [`PluralOperands`], plus [`format_number`], [`format_currency`], [`format_date`],
//!   [`format_time`], and [`format_relative_time`].
//! - **Pseudo-localization QA** ([`pseudo`]): [`pseudo_localize`] expands copy and accents ASCII
//!   while preserving ICU `{placeholders}` intact to catch layout truncation in CI.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod backend;
pub mod catalog;
pub mod collate;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod direct;
pub mod error;
pub mod format;
pub mod locale;
pub mod message;
pub mod parse;
pub mod plural;
pub mod plural_labels;
pub mod pseudo;
pub mod runtime_service;
pub mod tz;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

pub use direct::DirectI18nEngine;
pub use runtime_service::{
    I18nRuntimeServiceHandle, I18nRuntimeServiceOps, i18n_runtime_service,
    register_i18n_direct_service, unregister_i18n_direct_service, wire_to_direct_i18n_service,
};

#[cfg(feature = "builtin-fallback")]
pub use backend::BuiltinI18nBackend;
#[cfg(target_os = "android")]
pub use backend::android_icu::{
    ANDROID_ICU_EXT_OPS_ABI_VERSION, ANDROID_ICU_OPS_ABI_VERSION, AndroidIcuExtOps, AndroidIcuOps,
    register_android_icu_ext_ops, register_android_icu_ops,
};
pub use backend::{I18nBackend, NativeI18nBackend, system_locale};
pub use catalog::{MessageCatalog, Translator};
#[cfg(feature = "devtools")]
pub use devtools::{i18n_devtools_plugin, i18n_devtools_plugin_with_callback};
pub use error::{I18nError, MissingKeyDiagnostic};
#[cfg(feature = "builtin-fallback")]
pub use format::{
    format_currency_minor, format_natural_relative_timestamp, format_relative_time_auto,
    format_timestamp_tooltip, month_name, weekday_name,
};
pub use collate::{
    CaseFirst, CollationOptions, CollationSensitivity, compare_localized, sort_key, sort_localized,
};
pub use format::{
    CalendarDate, CalendarTime, CompactDisplay, Currency, CurrencyInfo, DateStyle, DurationParts,
    DurationStyle, ISO_4217_CURRENCIES, LocaleMetadata, MeasurementSystem, NameWidth,
    NumberFormatOptions, NumberStyle, NumberSymbols, RelativeTimestampStyle, RelativeUnit,
    RoundingMode, TimeStyle, Weekday, currency_info, currency_minor_units, days_in_month,
    effective_hour_cycle, first_day_of_week, format_compact_currency, format_compact_number,
    format_currency, format_currency_minor_code, format_date, format_date_range,
    format_date_time_skeleton, format_decimal, format_duration, format_integer, format_number,
    format_relative_time, format_time, format_time_range, format_zoned_date_time,
    format_zoned_date_time_range, list_currencies, locale_metadata, ordered_weekdays,
};
pub use locale::{
    AcceptLanguageRange, IconMirrorPolicy, LocaleDirection, LocaleId, UnicodeExtensions,
    UnicodeHourCycle, negotiate_accept_language, parse_accept_language, should_mirror_icon,
};
pub use message::{
    ArgLookup, MAX_NESTING_DEPTH, MessageArgs, MessagePattern, MessageValue, format_message,
    format_message_into, format_message_into_with_backend, format_message_with_backend,
    parse_message,
};
pub use parse::{ParsedCurrency, parse_currency, parse_date, parse_number};
pub use plural::{
    PluralCategory, PluralKind, PluralOperands, plural_category, plural_category_for_int,
};
pub use plural_labels::{PluralForms, format_plural, format_plural_f64, format_plural_with_backend};
pub use pseudo::{
    PseudoLocaleOptions, PseudoLocalizer, pseudo_localize, pseudo_localize_with_options,
};
pub use tz::{
    Disambiguation, TimeZoneId, TimeZoneOffset, ZonedDateTime, list_time_zones, system_time_zone,
};

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}
