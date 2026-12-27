//! Compact number and currency notation (`1.2K`, `54.2M`, `€54.2K`, `1.2 million`,
//! `54,2 Tsd. €`, `5.4万`, etc.) following CLDR compact decimal rules.

#[cfg(feature = "builtin-fallback")]
use crate::format::currencies::currency_info;
#[cfg(feature = "builtin-fallback")]
use crate::format::number::{NumberFormatOptions, assemble_currency, builtin_format_number};
#[cfg(feature = "builtin-fallback")]
use crate::locale::LocaleId;
#[cfg(feature = "builtin-fallback")]
use crate::plural::{PluralCategory, PluralKind, PluralOperands, builtin_plural_category};

/// Display width for compact decimal / currency notation.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CompactDisplay {
    /// Short compact suffixes (`1.2K`, `€54.2K`, `3.4M`, `1.2B`).
    #[default]
    Short = 0,
    /// Long compact words (`1.2 thousand`, `3.4 million`, `1.2 billion`).
    Long = 1,
}

impl CompactDisplay {
    /// Returns the `Intl.NumberFormat` `compactDisplay` string (`"short"` or `"long"`).
    #[inline]
    pub const fn as_intl_str(self) -> &'static str {
        match self {
            Self::Short => "short",
            Self::Long => "long",
        }
    }
}

/// Formats `value` in localized compact notation (`1.2K`, `54.2M`, `1.2 million`, ...).
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_compact_number(
    locale: &LocaleId,
    value: f64,
    display: CompactDisplay,
) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-∞".to_owned()
        } else {
            "∞".to_owned()
        };
    }

    let normalized = if value == 0.0 { 0.0 } else { value };
    let abs = normalized.abs();
    let lang = locale.language();

    // East Asian myriad scale (10^4, 10^8, 10^12) for Japanese, Chinese, Korean.
    if matches!(lang, "ja" | "zh" | "ko") {
        let (divisor, suffix) = if abs >= 1e12 {
            (
                1e12,
                match lang {
                    "ja" => "兆",
                    "zh" => "万亿",
                    _ => "조",
                },
            )
        } else if abs >= 1e8 {
            (
                1e8,
                match lang {
                    "ja" => "億",
                    "zh" => "亿",
                    _ => "억",
                },
            )
        } else if abs >= 1e4 {
            (
                1e4,
                match lang {
                    "ja" => "万",
                    "zh" => "万",
                    _ => "만",
                },
            )
        } else {
            return builtin_format_number(
                locale,
                normalized,
                NumberFormatOptions::default().with_fraction_digits(None, Some(1)),
            );
        };
        let scaled = normalized / divisor;
        let max_frac = if scaled.abs() >= 100.0 { 0 } else { 1 };
        let num = builtin_format_number(
            locale,
            scaled,
            NumberFormatOptions::default()
                .with_grouping(false)
                .with_fraction_digits(None, Some(max_frac)),
        );
        return format!("{num}{suffix}");
    }

    let (divisor, tier) = if abs >= 1e12 {
        (1e12, 3usize)
    } else if abs >= 1e9 {
        (1e9, 2usize)
    } else if abs >= 1e6 {
        (1e6, 1usize)
    } else if abs >= 1e3 {
        (1e3, 0usize)
    } else {
        return builtin_format_number(
            locale,
            normalized,
            NumberFormatOptions::default().with_fraction_digits(None, Some(1)),
        );
    };

    let scaled = normalized / divisor;
    let max_frac = if scaled.abs() >= 100.0 { 0 } else { 1 };
    let num = builtin_format_number(
        locale,
        scaled,
        NumberFormatOptions::default()
            .with_grouping(false)
            .with_fraction_digits(None, Some(max_frac)),
    );
    let op = PluralOperands::from_f64(scaled.abs()).unwrap_or(PluralOperands::from_int(2));
    let cat = builtin_plural_category(locale, PluralKind::Cardinal, op);
    let (sep, suffix) = compact_suffix(lang, tier, display, cat);
    format!("{num}{sep}{suffix}")
}

/// Formats a monetary amount in localized compact notation (`€54.2K`, `$1.2M`, `54,2\u{a0}Tsd.\u{a0}€`).
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_compact_currency(
    locale: &LocaleId,
    amount: f64,
    currency: &str,
    display: CompactDisplay,
) -> String {
    let symbol = currency_info(currency).map_or(currency, |info| match (info.code, locale.region()) {
        ("CAD", Some("CA")) | ("AUD", Some("AU")) => "$",
        _ => info.symbol,
    });
    let normalized = if amount == 0.0 { 0.0 } else { amount };
    let negative = normalized.is_sign_negative();
    let mag = builtin_format_compact_number(locale, normalized.abs(), display);
    assemble_currency(locale, negative, &mag, symbol)
}

#[cfg(feature = "builtin-fallback")]
fn compact_suffix(
    lang: &str,
    tier: usize,
    display: CompactDisplay,
    cat: PluralCategory,
) -> (&'static str, &'static str) {
    match (lang, display) {
        ("de", CompactDisplay::Short) => {
            const S: [&str; 4] = ["Tsd.", "Mio.", "Mrd.", "Bio."];
            ("\u{00A0}", S[tier])
        }
        ("de", CompactDisplay::Long) => {
            const ONE: [&str; 4] = ["Tausend", "Million", "Milliarde", "Billion"];
            const OTHER: [&str; 4] = ["Tausend", "Millionen", "Milliarden", "Billionen"];
            let w = if cat == PluralCategory::One { ONE[tier] } else { OTHER[tier] };
            (" ", w)
        }
        ("fr", CompactDisplay::Short) => {
            const S: [&str; 4] = ["k", "M", "Md", "Bn"];
            ("\u{00A0}", S[tier])
        }
        ("fr", CompactDisplay::Long) => {
            const ONE: [&str; 4] = ["mille", "million", "milliard", "billion"];
            const OTHER: [&str; 4] = ["mille", "millions", "milliards", "billions"];
            let w = if cat == PluralCategory::One { ONE[tier] } else { OTHER[tier] };
            (" ", w)
        }
        ("es", CompactDisplay::Short) => {
            const S: [&str; 4] = ["mil", "M", "mil M", "B"];
            ("\u{00A0}", S[tier])
        }
        ("es", CompactDisplay::Long) => {
            const ONE: [&str; 4] = ["mil", "millón", "mil millones", "billón"];
            const OTHER: [&str; 4] = ["mil", "millones", "mil millones", "billones"];
            let w = if cat == PluralCategory::One { ONE[tier] } else { OTHER[tier] };
            (" ", w)
        }
        ("ar", _) => {
            const S: [&str; 4] = ["ألف", "مليون", "مليار", "تريليون"];
            ("\u{00A0}", S[tier])
        }
        (_, CompactDisplay::Short) => {
            const S: [&str; 4] = ["K", "M", "B", "T"];
            ("", S[tier])
        }
        (_, CompactDisplay::Long) => {
            const S: [&str; 4] = ["thousand", "million", "billion", "trillion"];
            (" ", S[tier])
        }
    }
}
