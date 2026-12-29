//! Locale-aware decimal, integer, percentage, scientific, and currency formatting.

#[cfg(feature = "builtin-fallback")]
use std::fmt::Write as _;

#[cfg(feature = "builtin-fallback")]
use super::decimal::{
    StackAsciiBuf, ascii_str, format_scientific_into, round_decimal_digits,
    write_decimal_parts_into,
};
#[cfg(feature = "builtin-fallback")]
use crate::format::number_types::{numbering_system_digits, push_digits_mapped};
pub use crate::format::number_types::{
    Currency, LocaleMetadata, MeasurementSystem, NumberFormatOptions, NumberStyle, RoundingMode,
};
use crate::locale::LocaleId;

/// Locale-specific decimal and grouping symbols (available across all feature sets for
/// both formatting and localized parsing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberSymbols {
    /// Decimal separator (e.g. `"."` or `","`).
    pub decimal_sep: &'static str,
    /// Thousands/lakh grouping separator (e.g. `","`, `"."`, `"\u{202F}"`).
    pub group_sep: &'static str,
    /// Number of digits in the rightmost integer group (usually `3`).
    pub primary_group: usize,
    /// Number of digits in subsequent integer groups (e.g. `2` for Indian numbering, `3` otherwise).
    pub secondary_group: usize,
}

impl NumberSymbols {
    /// Resolves CLDR decimal and grouping conventions for `locale` (honoring `-u-nu-*`).
    pub fn for_locale(locale: &LocaleId) -> Self {
        if matches!(locale.numbering_system(), Some("arab" | "arabext")) {
            return Self {
                decimal_sep: "\u{066B}",
                group_sep: "\u{066C}",
                primary_group: 3,
                secondary_group: 3,
            };
        }

        let lang = locale.language();
        let region = locale.region();

        // Indian numbering system (`1,23,456.78`): primary 3, secondary 2
        if region == Some("IN") && matches!(lang, "en" | "hi" | "bn" | "ta" | "te" | "mr" | "gu")
            || matches!(lang, "hi" | "bn")
        {
            return Self {
                decimal_sep: ".",
                group_sep: ",",
                primary_group: 3,
                secondary_group: 2,
            };
        }

        // Swiss locales (`1'234.56`)
        if region == Some("CH") && matches!(lang, "de" | "fr" | "it") {
            return Self {
                decimal_sep: ".",
                group_sep: "'",
                primary_group: 3,
                secondary_group: 3,
            };
        }

        // French (`1\u{202F}234,56` per CLDR 45 NNBSP)
        if lang == "fr" {
            return Self {
                decimal_sep: ",",
                group_sep: "\u{202F}",
                primary_group: 3,
                secondary_group: 3,
            };
        }

        // Space-grouped comma-decimal locales (Slavic, Nordic, Baltic)
        if matches!(
            lang,
            "pl" | "ru" | "uk" | "cs" | "sk" | "sv" | "fi" | "nb" | "nn" | "no" | "et"
        ) {
            return Self {
                decimal_sep: ",",
                group_sep: "\u{00A0}",
                primary_group: 3,
                secondary_group: 3,
            };
        }

        // Dot-grouped comma-decimal locales (Germanic/Romance/Turkish/Vietnamese/Greek)
        if matches!(
            lang,
            "de" | "nl" | "es" | "it" | "pt" | "tr" | "vi" | "el" | "da" | "id"
        ) {
            return Self {
                decimal_sep: ",",
                group_sep: ".",
                primary_group: 3,
                secondary_group: 3,
            };
        }

        // Default Anglo / East Asian / Arabic Western digits (`1,234.56`)
        Self {
            decimal_sep: ".",
            group_sep: ",",
            primary_group: 3,
            secondary_group: 3,
        }
    }
}

/// Resolves builtin regional metadata (`decimal_separator`, `grouping_separator`,
/// currency hints, and `MeasurementSystem`).
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_locale_metadata(locale: &LocaleId) -> LocaleMetadata {
    let syms = NumberSymbols::for_locale(locale);
    let measurement_system = super::number_types::measurement_system_for_region(locale.region());
    let currency_code = super::number_types::currency_code_for_region(locale.region());
    let currency_symbol = currency_code
        .and_then(Currency::from_code)
        .map(|c| c.symbol().to_owned());

    LocaleMetadata {
        decimal_separator: syms.decimal_sep.to_owned(),
        grouping_separator: syms.group_sep.to_owned(),
        currency_symbol,
        currency_code: currency_code.map(str::to_owned),
        measurement_system,
    }
}

/// Formats `value` directly into `out` with zero heap allocations (when `out` has capacity).
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_integer_into(locale: &LocaleId, value: i64, out: &mut String) {
    let syms = NumberSymbols::for_locale(locale);
    let digits_map = numbering_system_digits(locale.numbering_system());
    if value < 0 {
        out.push('-');
    }
    let mut buf = [0u8; 20];
    let digits = write_u64_ascii(value.unsigned_abs(), &mut buf);
    write_grouped_digits_into(digits, syms, digits_map, out);
}

#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_integer(locale: &LocaleId, value: i64) -> String {
    let mut out = String::with_capacity(28);
    builtin_format_integer_into(locale, value, &mut out);
    out
}

#[cfg(feature = "builtin-fallback")]
#[inline]
fn push_percent_suffix(locale: &LocaleId, out: &mut String) {
    if matches!(locale.language(), "de" | "fr" | "sv" | "fi" | "cs" | "sk") {
        out.push('\u{00A0}');
    }
    out.push('%');
}

#[cfg(feature = "builtin-fallback")]
#[inline]
fn normalize_fraction_bounds(opts: NumberFormatOptions) -> (usize, Option<usize>) {
    let min_f = opts.min_fraction_digits.unwrap_or(0).min(20);
    let eff_max = opts
        .max_fraction_digits
        .map(|max_f| max_f.max(min_f).min(20) as usize);
    (min_f as usize, eff_max)
}

#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_number_into(
    locale: &LocaleId,
    value: f64,
    opts: NumberFormatOptions,
    out: &mut String,
) {
    if value.is_nan() {
        out.push_str("NaN");
        return;
    }
    if value.is_infinite() {
        if value.is_sign_negative() {
            out.push_str("-∞");
        } else {
            out.push('∞');
        }
        if opts.style == NumberStyle::Percent {
            push_percent_suffix(locale, out);
        }
        return;
    }

    let syms = NumberSymbols::for_locale(locale);
    let digits_map = numbering_system_digits(locale.numbering_system());
    let normalized = if value == 0.0 { 0.0 } else { value };

    match opts.style {
        NumberStyle::Scientific => {
            let (min_f, eff_max) = normalize_fraction_bounds(opts);
            format_scientific_into(
                normalized,
                syms,
                digits_map,
                min_f,
                eff_max,
                opts.rounding_mode,
                out,
            );
            return;
        }
        NumberStyle::Percent => {
            let scaled = normalized * 100.0;
            if scaled.is_infinite() {
                if scaled.is_sign_negative() {
                    out.push_str("-∞");
                } else {
                    out.push('∞');
                }
                push_percent_suffix(locale, out);
                return;
            }
            let min_f = opts.min_fraction_digits.unwrap_or(0);
            let eff_max = opts.max_fraction_digits.unwrap_or(min_f).max(min_f);
            let eff_opts = NumberFormatOptions {
                style: NumberStyle::Decimal,
                max_fraction_digits: Some(eff_max),
                ..opts
            };
            format_decimal_into(scaled, syms, digits_map, eff_opts, out);
            push_percent_suffix(locale, out);
            return;
        }
        NumberStyle::Decimal => {}
    }

    format_decimal_into(normalized, syms, digits_map, opts, out);
}

#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_number(
    locale: &LocaleId,
    value: f64,
    opts: NumberFormatOptions,
) -> String {
    let mut out = String::with_capacity(28);
    builtin_format_number_into(locale, value, opts, &mut out);
    out
}

#[cfg(feature = "builtin-fallback")]
fn format_decimal_into(
    normalized: f64,
    syms: NumberSymbols,
    digits_map: Option<[char; 10]>,
    opts: NumberFormatOptions,
    out: &mut String,
) {
    let negative = normalized.is_sign_negative();
    let abs = normalized.abs();
    debug_assert!(
        abs.is_finite(),
        "non-finite f64 must be handled before decimal formatting"
    );
    let (min_f, eff_max) = normalize_fraction_bounds(opts);

    let mut stack = StackAsciiBuf::<96>::new();
    let mut heap = String::new();
    let raw: &str = match eff_max {
        Some(prec) => {
            let work_prec = prec + 4;
            if write!(&mut stack, "{abs:.work_prec$}").is_ok() {
                stack.as_str()
            } else {
                let _ = write!(&mut heap, "{abs:.work_prec$}");
                heap.as_str()
            }
        }
        None => {
            if write!(&mut stack, "{abs}").is_ok() {
                stack.as_str()
            } else {
                let _ = write!(&mut heap, "{abs}");
                heap.as_str()
            }
        }
    };
    let (int_str, frac_str) = raw.split_once('.').unwrap_or((raw, ""));

    match eff_max {
        Some(prec) => {
            let digits = round_decimal_digits(int_str, frac_str, negative, prec, opts.rounding_mode);
            let bytes = digits.as_bytes();
            let split_at = bytes.len().saturating_sub(prec);
            write_decimal_parts_into(
                &bytes[..split_at],
                &bytes[split_at..],
                min_f,
                negative,
                opts.use_grouping,
                syms,
                digits_map,
                out,
            );
        }
        None => {
            write_decimal_parts_into(
                int_str.as_bytes(),
                frac_str.as_bytes(),
                min_f,
                negative,
                opts.use_grouping,
                syms,
                digits_map,
                out,
            );
        }
    }
}

#[cfg(feature = "builtin-fallback")]
pub(super) fn write_u64_ascii(mut v: u64, buf: &mut [u8; 20]) -> &str {
    if v == 0 {
        buf[19] = b'0';
        return std::str::from_utf8(&buf[19..]).unwrap_or("0");
    }
    let mut pos = 20usize;
    while v > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    std::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

#[cfg(feature = "builtin-fallback")]
pub(super) fn write_grouped_digits_into(
    digits: &str,
    syms: NumberSymbols,
    digits_map: Option<[char; 10]>,
    out: &mut String,
) {
    let len = digits.len();
    if len <= syms.primary_group || syms.group_sep.is_empty() {
        push_digits_mapped(digits, digits_map, out);
        return;
    }

    let step = syms.secondary_group.max(1);
    let prefix_len = len - syms.primary_group;
    let first_group = {
        let r = prefix_len % step;
        if r == 0 { step } else { r }
    };

    push_digits_mapped(&digits[..first_group], digits_map, out);
    let mut pos = first_group;
    while pos < prefix_len {
        out.push_str(syms.group_sep);
        push_digits_mapped(&digits[pos..pos + step], digits_map, out);
        pos += step;
    }
    out.push_str(syms.group_sep);
    push_digits_mapped(&digits[prefix_len..], digits_map, out);
}

#[cfg(feature = "builtin-fallback")]
#[derive(Debug, Clone, Copy)]
enum CurrencyPlacement {
    PrefixAdjacent,
    PrefixWithSpace,
    SuffixWithSpace,
}

#[cfg(feature = "builtin-fallback")]
fn currency_placement(locale: &LocaleId, symbol: &str) -> CurrencyPlacement {
    let lang = locale.language();
    let region = locale.region();
    let is_alpha_code = symbol.bytes().all(|b| b.is_ascii_alphabetic());

    if region == Some("CH") && matches!(lang, "de" | "fr" | "it") {
        return CurrencyPlacement::PrefixWithSpace;
    }
    if matches!(
        lang,
        "de" | "fr" | "es" | "it" | "pl" | "ru" | "uk" | "cs" | "sk" | "sv" | "fi" | "vi"
    ) {
        return CurrencyPlacement::SuffixWithSpace;
    }
    if matches!(lang, "nl" | "pt") || is_alpha_code {
        return CurrencyPlacement::PrefixWithSpace;
    }
    CurrencyPlacement::PrefixAdjacent
}

#[cfg(feature = "builtin-fallback")]
fn resolve_currency_symbol<'a>(locale: &LocaleId, currency_code: &'a str) -> (&'a str, u32) {
    if let Some(info) = super::currencies::currency_info(currency_code) {
        let sym = match (info.code, locale.region()) {
            ("CAD", Some("CA")) | ("AUD", Some("AU")) => "$",
            _ => info.symbol,
        };
        (sym, u32::from(info.minor_units))
    } else {
        (currency_code, 2)
    }
}

#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_currency_code(
    locale: &LocaleId,
    amount: f64,
    currency_code: &str,
) -> String {
    let (symbol, minor_units) = resolve_currency_symbol(locale, currency_code);
    let normalized = if amount == 0.0 { 0.0 } else { amount };
    let negative = normalized.is_sign_negative();
    let opts = NumberFormatOptions {
        use_grouping: true,
        min_fraction_digits: Some(minor_units),
        max_fraction_digits: Some(minor_units),
        ..NumberFormatOptions::default()
    };
    let mag_str = builtin_format_number(locale, normalized.abs(), opts);
    assemble_currency(locale, negative, &mag_str, symbol)
}

/// Formats an exact integer amount in currency minor units (e.g. cents for USD,
/// yen for JPY, fils for KWD) with zero floating-point drift for any ISO-4217 currency code.
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_currency_minor_code(
    locale: &LocaleId,
    minor_amount: i64,
    currency_code: &str,
) -> String {
    let syms = NumberSymbols::for_locale(locale);
    let digits_map = numbering_system_digits(locale.numbering_system());
    let (symbol, minor_units) = resolve_currency_symbol(locale, currency_code);
    let negative = minor_amount < 0;
    let abs = minor_amount.unsigned_abs();

    let mut out = String::with_capacity(32);
    let placement = currency_placement(locale, symbol);
    if negative {
        out.push('-');
    }
    match placement {
        CurrencyPlacement::PrefixAdjacent => out.push_str(symbol),
        CurrencyPlacement::PrefixWithSpace => {
            out.push_str(symbol);
            out.push('\u{00A0}');
        }
        CurrencyPlacement::SuffixWithSpace => {}
    }
    let mut buf = [0u8; 20];
    if minor_units == 0 {
        let d = write_u64_ascii(abs, &mut buf);
        write_grouped_digits_into(d, syms, digits_map, &mut out);
    } else {
        let scale = 10_u64.pow(minor_units);
        let whole = abs / scale;
        let frac = abs % scale;
        let d = write_u64_ascii(whole, &mut buf);
        write_grouped_digits_into(d, syms, digits_map, &mut out);
        out.push_str(syms.decimal_sep);
        let width = (minor_units as usize).min(20);
        let mut frac_buf = [b'0'; 20];
        let mut rem = frac;
        for slot in frac_buf[20 - width..].iter_mut().rev() {
            *slot = b'0' + (rem % 10) as u8;
            rem /= 10;
        }
        push_digits_mapped(ascii_str(&frac_buf[20 - width..]), digits_map, &mut out);
    }
    if matches!(placement, CurrencyPlacement::SuffixWithSpace) {
        out.push('\u{00A0}');
        out.push_str(symbol);
    }
    out
}

/// Formats an exact integer amount in currency minor units (e.g. cents for USD,
/// yen for JPY, fils for KWD) with zero floating-point drift.
#[cfg(feature = "builtin-fallback")]
pub fn format_currency_minor(locale: &LocaleId, minor_amount: i64, currency: Currency) -> String {
    builtin_format_currency_minor_code(locale, minor_amount, currency.as_code())
}

#[cfg(feature = "builtin-fallback")]
pub(crate) fn assemble_currency(
    locale: &LocaleId,
    negative: bool,
    magnitude: &str,
    symbol: &str,
) -> String {
    let sign = if negative { "-" } else { "" };
    match currency_placement(locale, symbol) {
        CurrencyPlacement::PrefixAdjacent => format!("{sign}{symbol}{magnitude}"),
        CurrencyPlacement::PrefixWithSpace => format!("{sign}{symbol}\u{00A0}{magnitude}"),
        CurrencyPlacement::SuffixWithSpace => format!("{sign}{magnitude}\u{00A0}{symbol}"),
    }
}
