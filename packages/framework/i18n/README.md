<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-i18n`

[![crates.io](https://img.shields.io/crates/v/nativeview-i18n.svg)](https://crates.io/crates/nativeview-i18n)
[![docs.rs](https://docs.rs/nativeview-i18n/badge.svg)](https://docs.rs/nativeview-i18n)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/i18n) · [API Reference](https://docs.rs/nativeview-i18n) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/i18n)

Platform-first, `wasm32`-ready CLDR internationalization and localization for Native View Engine.

`nativeview-i18n` delegates number, currency, date, time, relative-time, plural, and calendar
formatting to native OS and browser APIs first — Apple `CoreFoundation` on macOS/iOS, Windows
system `icu.dll` (Windows 10 1903+/11) on Windows, Android NDK `libicu.so` locale discovery on
Android API 31+, and browser `Intl.*` on `wasm32` — while providing a pure-Rust CLDR v45+
fallback ([`BuiltinI18nBackend`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=BuiltinI18nBackend)) for Linux, Android formatting, older Windows builds, SSR, and
deterministic headless tests. Re-exported from the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate as `nativeview::i18n`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/framework-i18n-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/framework-i18n-light.svg">
  <img alt="nativeview-i18n Locales, Plurals, and RTL Direction" src="https://nativeview.org/assets/docs/framework-i18n-light.svg">
</picture>

## Quick Start

Add `nativeview-i18n` directly or enable the default `ui` feature on `nativeview`:

```toml
[dependencies]
nativeview-i18n = "0.1"
```

Parse BCP-47 locales (including `-u-` Unicode extensions), build a validated [`MessageCatalog`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=MessageCatalog),
and format ICU MessageFormat templates with CLDR plural rules through [`Translator`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=Translator):

```rust
use nativeview_i18n::{
    BuiltinI18nBackend, CalendarDate, Currency, DateStyle, LocaleId, MessageArgs,
    MessageCatalog, Translator,
};

let en = LocaleId::parse("en-US")?;
let de = LocaleId::parse("de-DE")?;

let mut catalog = MessageCatalog::new(en.clone());
catalog.insert(
    en.clone(),
    "items",
    "{count, plural, =0 {No items} one {# item} other {# items}}",
)?;
catalog.insert(
    de.clone(),
    "items",
    "{count, plural, =0 {Keine Artikel} one {# Artikel} other {# Artikel}}",
)?;

let tr = Translator::with_backend(catalog, de, BuiltinI18nBackend);
let args = MessageArgs::new().with("count", 3);
assert_eq!(tr.t_args("items", &args), "3 Artikel");
assert_eq!(tr.format_currency(1299.5, Currency::Eur.as_code()), "1.299,50\u{a0}€");

let date = CalendarDate::new(2026, 3, 15)?;
assert_eq!(tr.format_date(date, DateStyle::Short), "15.03.2026");
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `builtin-fallback` | yes | Pure-Rust CLDR v45+ plural rules and number/currency/calendar/relative-time formatting tables. Disable on `wasm32` (`default-features = false`) to rely solely on browser `Intl.*` with zero bundled CLDR tables. |

## Architecture & Key Types

- **Platform-first [`I18nBackend`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=I18nBackend)**: [`Translator<B = NativeI18nBackend>`] uses static generic
  dispatch (zero vtable by default). On `wasm32`, [`NativeI18nBackend`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=NativeI18nBackend) calls browser `Intl.*`
  APIs directly; on Apple targets it calls `CoreFoundation.framework` (`CFLocale`,
  `CFNumberFormatter`, `CFDateFormatter`, `CFCalendar`); on Windows it dynamically loads system
  `icu.dll` (`unum_*`, `udat_*`, `ucal_*`, `uplrules_*`, `ureldatefmt_*`, `uloc_*`, `ulocdata_*`)
  with bounded thread-local caching; elsewhere it uses the built-in CLDR backend.
- **BCP-47 Locales & RTL** ([`locale`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=locale)): zero-alloc inline [`LocaleId`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=LocaleId) parsing with `-u-ca-*`,
  `-u-fw-*`, `-u-hc-*`, and `-u-nu-*` [`UnicodeExtensions`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=UnicodeExtensions), [`LocaleDirection`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=LocaleDirection), and selective
  [`IconMirrorPolicy`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=IconMirrorPolicy) mirroring.
- **ICU MessageFormat & Catalogs** ([`message`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=message), [`catalog`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=catalog)): bounded-recursion parser
  ([`parse_message`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=parse_message), [`format_message`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=format_message)), [`MessageCatalog`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=MessageCatalog) fallback chains, and structured
  [`MissingKeyDiagnostic`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=MissingKeyDiagnostic) reporting.
- **CLDR Formatting & Plurals** ([`mod@format`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=format), [`plural`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=plural)): cardinal/ordinal [`plural_category`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=plural_category)
  with exact [`PluralOperands`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=PluralOperands), plus [`format_number`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=format_number), [`format_currency`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=format_currency), [`format_date`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=format_date),
  [`format_time`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=format_time), and [`format_relative_time`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=format_relative_time).
- **Pseudo-localization QA** ([`pseudo`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=pseudo)): [`pseudo_localize`](https://docs.rs/nativeview-i18n/latest/nativeview_i18n/?search=pseudo_localize) expands copy and accents ASCII
  while preserving ICU `{placeholders}` intact to catch layout truncation in CI.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
