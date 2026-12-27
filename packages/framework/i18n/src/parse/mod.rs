//! Localized parsing for numbers ([`parse_number`]), monetary amounts
//! ([`parse_currency`]), and calendar dates ([`parse_date`]).

mod date;

pub use date::parse_date;

use std::borrow::Cow;

use crate::error::I18nError;
use crate::format::currencies::{ISO_4217_CURRENCIES, currency_info, currency_minor_units};
use crate::format::number::NumberSymbols;
use crate::locale::LocaleId;

/// Result of parsing a localized currency string via [`parse_currency`].
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCurrency {
    /// Parsed major-unit monetary value (signed).
    pub amount: f64,
    /// Resolved 3-letter ISO-4217 currency code when a symbol or ISO code was present.
    pub currency_code: Option<String>,
    /// Exact integer minor-unit amount (cents/yen/fils) parsed via integer arithmetic
    /// (zero `f64` drift; `None` if input exceeds `i64` range or has non-zero sub-minor digits).
    pub minor_units: Option<i64>,
}

#[inline]
fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Zero-allocation fast path when `s` has no bidi control characters; allocates only if present.
#[inline]
pub(super) fn strip_bidi_and_trim(s: &str) -> Cow<'_, str> {
    if !s.chars().any(is_bidi_control) {
        return Cow::Borrowed(s.trim());
    }
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if !is_bidi_control(ch) {
            out.push(ch);
        }
    }
    Cow::Owned(out.trim().to_owned())
}

/// Maps non-Latin CLDR decimal digits (`arab`, `arabext`, `deva`, `beng`, `thai`, `fullwide`)
/// to ASCII `'0'..='9'`.
#[inline]
pub(crate) fn normalize_unicode_digit(ch: char) -> Option<char> {
    if ch.is_ascii_digit() {
        return Some(ch);
    }
    let cp = ch as u32;
    const RANGES: [u32; 6] = [
        '\u{0660}' as u32, // Arabic-Indic
        '\u{06F0}' as u32, // Extended Arabic-Indic (Persian/Urdu)
        '\u{0966}' as u32, // Devanagari
        '\u{09E6}' as u32, // Bengali
        '\u{0E50}' as u32, // Thai
        '\u{FF10}' as u32, // Fullwidth
    ];
    for base in RANGES {
        if cp >= base && cp <= base + 9 {
            return Some((b'0' + (cp - base) as u8) as char);
        }
    }
    None
}

#[inline]
fn is_space_group_sep(s: &str) -> bool {
    matches!(s, " " | "\u{00A0}" | "\u{202F}" | "\u{2009}")
}

/// Stack-resident ASCII accumulator avoiding heap allocations on all inputs `<= 64` ASCII bytes.
struct AsciiAccum {
    stack: [u8; 64],
    len: usize,
    heap: Option<String>,
}

impl AsciiAccum {
    #[inline]
    const fn new() -> Self {
        Self {
            stack: [0u8; 64],
            len: 0,
            heap: None,
        }
    }

    #[inline]
    fn push(&mut self, b: u8) {
        if let Some(h) = &mut self.heap {
            h.push(b as char);
            return;
        }
        if self.len < self.stack.len() {
            self.stack[self.len] = b;
            self.len += 1;
        } else {
            let mut h = String::with_capacity(128);
            if let Ok(s) = std::str::from_utf8(&self.stack[..self.len]) {
                h.push_str(s);
            }
            h.push(b as char);
            self.heap = Some(h);
        }
    }

    #[inline]
    fn as_str(&self) -> &str {
        if let Some(h) = &self.heap {
            h.as_str()
        } else {
            std::str::from_utf8(&self.stack[..self.len]).unwrap_or("")
        }
    }
}

/// Parses `raw` into a canonical ASCII numeric representation while strictly validating
/// locale grouping boundaries (`primary_group` / `secondary_group`).
fn normalize_number_ascii(
    locale: &LocaleId,
    raw: &str,
    allow_sign: bool,
) -> Result<AsciiAccum, I18nError> {
    let cleaned = strip_bidi_and_trim(raw);
    if cleaned.is_empty() {
        return Err(I18nError::InvalidNumber {
            input: raw.to_owned(),
        });
    }

    let (mut negative, inner) = if allow_sign
        && let Some(mid) = cleaned.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
    {
        (true, mid.trim())
    } else {
        (false, cleaned.as_ref())
    };

    let inner = if let Some(rest) = inner
        .strip_prefix('-')
        .or_else(|| inner.strip_prefix('\u{2212}'))
    {
        if !allow_sign || negative {
            return Err(I18nError::InvalidNumber {
                input: raw.to_owned(),
            });
        }
        negative = true;
        rest.trim()
    } else if let Some(rest) = inner.strip_prefix('+') {
        if !allow_sign || negative {
            return Err(I18nError::InvalidNumber {
                input: raw.to_owned(),
            });
        }
        rest.trim()
    } else if let Some(rest) = inner
        .strip_suffix('-')
        .or_else(|| inner.strip_suffix('\u{2212}'))
    {
        if !allow_sign || negative {
            return Err(I18nError::InvalidNumber {
                input: raw.to_owned(),
            });
        }
        negative = true;
        rest.trim()
    } else {
        inner
    };

    if inner.is_empty() {
        return Err(I18nError::InvalidNumber {
            input: raw.to_owned(),
        });
    }

    let syms = NumberSymbols::for_locale(locale);
    let dec_char = syms.decimal_sep.chars().next().unwrap_or('.');
    let grp_char = syms.group_sep.chars().next();
    let grp_is_space = is_space_group_sep(syms.group_sep);

    let mut ascii = AsciiAccum::new();
    if negative {
        ascii.push(b'-');
    }

    let mut seen_decimal = false;
    let mut seen_exp = false;
    let mut seen_digit = false;
    let mut prev_was_group = false;
    let mut group_count = 0usize;
    let mut first_group_digits = 0usize;
    let mut cur_group_digits = 0usize;
    let mut chars = inner.chars().peekable();

    let validate_end_of_int = |group_count: usize, first_digits: usize, cur_digits: usize| -> bool {
        if group_count == 0 {
            true
        } else {
            first_digits <= syms.secondary_group && cur_digits == syms.primary_group
        }
    };

    while let Some(ch) = chars.next() {
        if let Some(d) = normalize_unicode_digit(ch) {
            ascii.push(d as u8);
            seen_digit = true;
            prev_was_group = false;
            if !seen_decimal && !seen_exp {
                cur_group_digits += 1;
            }
            continue;
        }
        if !seen_exp && (ch == 'e' || ch == 'E') {
            if !seen_digit
                || prev_was_group
                || (!seen_decimal
                    && !validate_end_of_int(group_count, first_group_digits, cur_group_digits))
            {
                return Err(I18nError::InvalidNumber {
                    input: raw.to_owned(),
                });
            }
            seen_exp = true;
            ascii.push(b'e');
            if let Some(&sign_ch) = chars.peek()
                && (sign_ch == '+' || sign_ch == '-' || sign_ch == '\u{2212}')
            {
                chars.next();
                ascii.push(if sign_ch == '+' { b'+' } else { b'-' });
            }
            seen_digit = false;
            continue;
        }
        if !seen_exp && !seen_decimal && (ch == dec_char || ch == '\u{066B}') {
            if prev_was_group
                || !validate_end_of_int(group_count, first_group_digits, cur_group_digits)
            {
                return Err(I18nError::InvalidNumber {
                    input: raw.to_owned(),
                });
            }
            seen_decimal = true;
            ascii.push(b'.');
            continue;
        }
        let is_group = if grp_is_space {
            matches!(ch, ' ' | '\u{00A0}' | '\u{202F}' | '\u{2009}')
        } else {
            Some(ch) == grp_char || ch == '\u{066C}' || (grp_char == Some('\'') && ch == '\u{2019}')
        };
        if is_group && !seen_decimal && !seen_exp {
            if !seen_digit || prev_was_group {
                return Err(I18nError::InvalidNumber {
                    input: raw.to_owned(),
                });
            }
            if group_count == 0 {
                if cur_group_digits == 0
                    || cur_group_digits > syms.primary_group.max(syms.secondary_group)
                {
                    return Err(I18nError::InvalidNumber {
                        input: raw.to_owned(),
                    });
                }
                first_group_digits = cur_group_digits;
            } else if cur_group_digits != syms.secondary_group {
                return Err(I18nError::InvalidNumber {
                    input: raw.to_owned(),
                });
            }
            group_count += 1;
            cur_group_digits = 0;
            prev_was_group = true;
            continue;
        }
        return Err(I18nError::InvalidNumber {
            input: raw.to_owned(),
        });
    }

    if !seen_digit
        || prev_was_group
        || (!seen_decimal
            && !seen_exp
            && !validate_end_of_int(group_count, first_group_digits, cur_group_digits))
    {
        return Err(I18nError::InvalidNumber {
            input: raw.to_owned(),
        });
    }

    Ok(ascii)
}

/// Parses a locale-formatted number string with zero heap allocation on standard ASCII inputs
/// (`<= 64` bytes), validating locale decimal & grouping separators, negative/accounting forms,
/// RTL bidi marks, scientific notation, and non-Latin digits.
pub fn parse_number(locale: &LocaleId, input: &str) -> Result<f64, I18nError> {
    let ascii = normalize_number_ascii(locale, input, true)?;
    let val = ascii
        .as_str()
        .parse::<f64>()
        .map_err(|_| I18nError::InvalidNumber {
            input: input.to_owned(),
        })?;
    if !val.is_finite() {
        return Err(I18nError::InvalidNumber {
            input: input.to_owned(),
        });
    }
    Ok(if val == 0.0 { 0.0 } else { val })
}

/// Computes exact signed integer minor units directly from normalized ASCII decimal digits
/// (zero `f64` rounding/precision loss up to `i64::MIN..=i64::MAX`).
fn parse_exact_minor_units(ascii: &str, outer_negative: bool, minor_exp: u32) -> Option<i64> {
    if ascii.contains('e') || ascii.contains('E') {
        return None;
    }
    let (inner_neg, unsigned) = match ascii.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, ascii),
    };
    let negative = outer_negative || inner_neg;
    let (int_str, frac_str) = match unsigned.split_once('.') {
        Some((i, f)) => (i, f),
        None => (unsigned, ""),
    };
    let minor_len = minor_exp as usize;
    // Reject non-zero digits past the currency's minor-unit precision.
    if frac_str.len() > minor_len && frac_str.as_bytes()[minor_len..].iter().any(|&b| b != b'0') {
        return None;
    }

    let mut mag: u128 = 0;
    for &b in int_str.as_bytes() {
        mag = mag.checked_mul(10)?.checked_add(u128::from(b - b'0'))?;
    }
    for i in 0..minor_len {
        let d = frac_str.as_bytes().get(i).copied().unwrap_or(b'0') - b'0';
        mag = mag.checked_mul(10)?.checked_add(u128::from(d))?;
    }

    if negative {
        if mag == 0 {
            Some(0)
        } else if mag == (i64::MAX as u128) + 1 {
            Some(i64::MIN)
        } else if mag <= i64::MAX as u128 {
            Some(-(mag as i64))
        } else {
            None
        }
    } else if mag <= i64::MAX as u128 {
        Some(mag as i64)
    } else {
        None
    }
}

/// Parses a locale-formatted currency string, extracting the signed amount, optional ISO-4217
/// currency code, and exact integer minor units (`i64` via integer arithmetic, zero float drift).
pub fn parse_currency(locale: &LocaleId, input: &str) -> Result<ParsedCurrency, I18nError> {
    let cleaned = strip_bidi_and_trim(input);
    if cleaned.is_empty() {
        return Err(I18nError::InvalidCurrencyInput {
            input: input.to_owned(),
        });
    }

    let (mut negative, mut had_sign, mut body) = if let Some(mid) =
        cleaned.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
    {
        (true, true, mid.trim())
    } else {
        (false, false, cleaned.as_ref())
    };

    if let Some(rest) = body
        .strip_prefix('-')
        .or_else(|| body.strip_prefix('\u{2212}'))
    {
        if had_sign {
            return Err(I18nError::InvalidCurrencyInput {
                input: input.to_owned(),
            });
        }
        negative = true;
        had_sign = true;
        body = rest.trim();
    } else if let Some(rest) = body.strip_prefix('+') {
        if had_sign {
            return Err(I18nError::InvalidCurrencyInput {
                input: input.to_owned(),
            });
        }
        had_sign = true;
        body = rest.trim();
    }

    let (code_opt, num_part) = extract_currency_token(locale, body);
    let mut num_trimmed = num_part.trim();

    if let Some(rest) = num_trimmed
        .strip_prefix('-')
        .or_else(|| num_trimmed.strip_prefix('\u{2212}'))
    {
        if had_sign {
            return Err(I18nError::InvalidCurrencyInput {
                input: input.to_owned(),
            });
        }
        negative = true;
        had_sign = true;
        num_trimmed = rest.trim();
    } else if let Some(rest) = num_trimmed.strip_prefix('+') {
        if had_sign {
            return Err(I18nError::InvalidCurrencyInput {
                input: input.to_owned(),
            });
        }
        had_sign = true;
        num_trimmed = rest.trim();
    }

    let ascii = normalize_number_ascii(locale, num_trimmed, !had_sign).map_err(|_| {
        I18nError::InvalidCurrencyInput {
            input: input.to_owned(),
        }
    })?;
    let mut amount = ascii
        .as_str()
        .parse::<f64>()
        .map_err(|_| I18nError::InvalidCurrencyInput {
            input: input.to_owned(),
        })?;
    if !amount.is_finite() {
        return Err(I18nError::InvalidCurrencyInput {
            input: input.to_owned(),
        });
    }
    if negative && amount > 0.0 {
        amount = -amount;
    }
    if amount == 0.0 {
        amount = 0.0;
    }

    let resolved_code = code_opt.map(str::to_owned);
    let minor_exp = resolved_code.as_deref().map_or(2, currency_minor_units);
    let minor_units = parse_exact_minor_units(ascii.as_str(), negative, minor_exp);
    // For explicitly identified currencies, reject sub-minor fractional digits (e.g. `JPY 1.5`)
    // and integer minor-unit overflow (`>= i64::MAX + 1`) rather than silently dropping precision.
    if resolved_code.is_some() && minor_units.is_none() {
        return Err(I18nError::InvalidCurrencyInput {
            input: input.to_owned(),
        });
    }

    Ok(ParsedCurrency {
        amount,
        currency_code: resolved_code,
        minor_units,
    })
}

/// Resolves ambiguous shared currency symbols (`$`, `¥`, `£`, `₩`, `kr`) according to `locale`.
fn resolve_ambiguous_symbol(sym: &str, locale: &LocaleId) -> Option<&'static str> {
    let lang = locale.language();
    let region = locale.region();
    match sym {
        "$" => Some(match region {
            Some("CA") => "CAD",
            Some("AU") => "AUD",
            Some("NZ") => "NZD",
            Some("SG") => "SGD",
            Some("HK") => "HKD",
            Some("MX") => "MXN",
            Some("TW") => "TWD",
            _ => "USD",
        }),
        "¥" => Some(if region == Some("CN") || (lang == "zh" && region != Some("JP")) {
            "CNY"
        } else {
            "JPY"
        }),
        "£" => Some("GBP"),
        "₩" => Some(if region == Some("KP") { "KPW" } else { "KRW" }),
        "kr" => Some(match (lang, region) {
            (_, Some("NO")) | ("nb" | "nn" | "no", _) => "NOK",
            (_, Some("DK")) | ("da", _) => "DKK",
            (_, Some("IS")) | ("is", _) => "ISK",
            _ => "SEK",
        }),
        _ => None,
    }
}

fn extract_currency_token<'a>(locale: &LocaleId, body: &'a str) -> (Option<&'static str>, &'a str) {
    // 1. Check 3-letter ISO-4217 code at prefix or suffix (bounded by non-letter).
    if body.len() >= 3 && body.is_char_boundary(3) {
        let head = &body[..3];
        let rest = &body[3..];
        let boundary_ok = rest.is_empty()
            || !rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        if boundary_ok && let Some(info) = currency_info(head) {
            return (Some(info.code), rest);
        }
    }
    if body.len() >= 3 && body.is_char_boundary(body.len() - 3) {
        let split = body.len() - 3;
        let tail = &body[split..];
        let head = &body[..split];
        let boundary_ok = head.is_empty()
            || !head.chars().next_back().is_some_and(|c| c.is_ascii_alphabetic());
        if boundary_ok && let Some(info) = currency_info(tail) {
            return (Some(info.code), head);
        }
    }

    // 2. Match longest currency symbol (preferring distinct multi-char symbols like `CA$`, `A$`,
    //    `R$`, `zł`, `Kč` over single-char symbols, and disambiguating `$`/`¥`/`£`/`₩`/`kr`).
    let mut best: Option<(&'static str, &'a str, usize)> = None;
    for info in ISO_4217_CURRENCIES {
        let sym = info.symbol;
        if sym == info.code || sym.is_empty() {
            continue;
        }
        if sym.len() == 1 && sym.as_bytes()[0].is_ascii_alphabetic() {
            continue;
        }
        let resolved = resolve_ambiguous_symbol(sym, locale).unwrap_or(info.code);
        if let Some(rest) = body.strip_prefix(sym) {
            let score = sym.len();
            if best.is_none_or(|(_, _, b)| score > b) {
                best = Some((resolved, rest, score));
            }
        } else if let Some(head) = body.strip_suffix(sym) {
            let score = sym.len();
            if best.is_none_or(|(_, _, b)| score > b) {
                best = Some((resolved, head, score));
            }
        }
    }
    if let Some((code, rest, _)) = best {
        return (Some(code), rest);
    }

    (None, body)
}
